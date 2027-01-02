//! Walks a drive or folder and adds up what each part really takes up. Read only.

pub use crate::disk::*;
use crate::index::{Index, List};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{self, Scope};

/// Files smaller than this are added to their folder and not kept by name.
pub const KEEP_FILE: u64 = 1 << 20;

/// Nothing real is nested this deep. The limit stops a folder made to be
/// endless from using up the stack.
pub const DEEPEST: usize = 400;

#[derive(Default, Debug)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub is_file: bool,
    /// Deleted since. It keeps its place, because others are found by theirs,
    /// and its size, because it is still shown. It counts for nothing.
    pub gone: bool,
    /// How much of what was in here is gone and still shown.
    pub lost: u64,
    pub kids: Vec<Node>,
}

impl Node {
    /// Brings the tree up to date after a deletion. `path` is where that was,
    /// `was` the size and number of files it had, and `now` what is left.
    /// Returns how much less there is, which every folder around it loses too.
    pub fn cut(&mut self, path: &[String], was: (u64, u64), now: Option<Node>) -> (i64, i64) {
        let old = (self.size, self.files);
        if let Some((name, rest)) = path.split_first() {
            let kid = self.kids.iter_mut().find(|k| !k.gone && k.name.to_lowercase() == *name);
            let lost = match kid {
                Some(kid) => kid.cut(rest, was, now),
                // Too small to be here by name, so it is in the total only.
                None => {
                    let named = self.kids.iter().filter(|k| !k.gone).fold((0, 0), |n, k| (n.0 + k.size, n.1 + k.files));
                    let now = now.map_or((0, 0), |n| (n.size, n.files));
                    (was.0.saturating_sub(now.0).min(self.size - named.0) as i64,
                     was.1.saturating_sub(now.1).min(self.files - named.1) as i64)
                }
            };
            self.size = self.size.wrapping_add_signed(-lost.0);
            self.files = self.files.wrapping_add_signed(-lost.1);
            self.add_lost();
            return lost;
        }
        let Some(now) = now else {
            (self.kids, self.gone) = (vec![], true);
            return (old.0 as i64, old.1 as i64);
        };
        let kids = std::mem::replace(&mut self.kids, now.kids);
        (self.size, self.files) = (now.size, now.files);
        self.keep_gone(kids);
        (old.0 as i64 - self.size as i64, old.1 as i64 - self.files as i64)
    }

    /// Of what was in here, whatever isn't there any more stays as gone.
    fn keep_gone(&mut self, was: Vec<Node>) {
        let there: HashMap<String, usize> = self.kids.iter().enumerate().map(|(i, k)| (k.name.to_lowercase(), i)).collect();
        for old in was {
            match there.get(&old.name.to_lowercase()) {
                Some(i) if !old.gone && !self.kids[*i].is_file => self.kids[*i].keep_gone(old.kids),
                Some(_) => {}
                None => self.kids.push(Node { gone: true, kids: vec![], ..old }),
            }
        }
        self.add_lost();
    }

    fn add_lost(&mut self) {
        self.lost = self.kids.iter().map(|k| k.lost + if k.gone { k.size } else { 0 }).sum();
    }

    /// How large it is shown: with what is gone from it.
    pub fn room(&self) -> u64 {
        self.size + self.lost
    }
}

#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    /// Folders that couldn't be opened.
    pub denied: AtomicU64,
    pub stop: AtomicBool,
    /// Everything that was seen. The scan's result is worked out from this.
    pub index: Mutex<Index>,
}

/// Fills `p.index`. `root` is a drive, such as `C:`, or the full path of a
/// folder. On a Mac the drive it starts from has no name: `` is all of it, and
/// `/Users` a folder on it.
pub fn scan(root: &str, p: &Progress) {
    *p.index.lock().unwrap() = Index::new(root, numbered(root));
    walk_into(vec![(long(root), 0)], p);
    let mut index = std::mem::take(&mut *p.index.lock().unwrap());
    index.settle(1, &p.stop);
    p.bytes.store(index.size(0), Relaxed);
    *p.index.lock().unwrap() = index;
}

/// Adds what is in folders to an index that already has the folders themselves,
/// each with its number there.
pub fn walk_into(folders: Vec<(PathBuf, u32)>, p: &Progress) {
    let all = Walk { p, most: at_once(), to_do: Default::default(), news: Condvar::new() };
    let first = folders.into_iter().map(|(path, number)| ((0, number), Folder { path, number, depth: 0 }));
    all.to_do.lock().unwrap().folders.extend(first);
    thread::scope(|scope| all.work(scope));
}

/// Files that are read past the memory for recent files want whole sectors, into
/// memory at an address that is a whole one too.
pub const SECTOR: usize = 4096;

/// Does the parts of a job in order, several at the same time, and gives what
/// came of them. Each thread has something of its own to work with. Ends at the
/// first part that fails.
pub fn in_turn<S, T: Send, E: Send>(
    threads: usize,
    count: usize,
    own: impl Fn() -> Result<S, E> + Sync,
    part: impl Fn(&mut S, usize) -> Result<T, E> + Sync,
) -> Result<Vec<T>, E> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::with_capacity(count)));
    let work = || {
        let mut own = own()?;
        loop {
            let i = next.fetch_add(1, Relaxed);
            if i >= count {
                return Ok(());
            }
            let one = part(&mut own, i).inspect_err(|_| next.store(count, Relaxed))?;
            done.lock().unwrap().push((i, one));
        }
    };
    thread::scope(|scope| {
        let all: Vec<_> = (0..threads.min(count)).map(|_| scope.spawn(work)).collect();
        all.into_iter().try_for_each(|one| one.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    })?;
    let mut done = done.into_inner().unwrap();
    done.sort_unstable_by_key(|(i, _)| *i);
    Ok(done.into_iter().map(|(_, one)| one).collect())
}

struct Folder {
    path: PathBuf,
    /// Which one it is in the index.
    number: u32,
    depth: usize,
}

/// The folders that haven't been listed yet, in the order the drive numbered
/// them, which is about the order they are in on it.
#[derive(Default)]
struct ToDo {
    folders: BTreeMap<(u64, u32), Folder>,
    /// The one taken last.
    at: (u64, u32),
    threads: usize,
    /// How many threads have nothing to do, and how many are listing a folder.
    idle: usize,
    busy: usize,
}

impl ToDo {
    /// The next ones further on, and from the start again after the last. So a
    /// disk with moving parts goes across once and not back and forth.
    /// Gives several if there are plenty, or everybody would stand in line here.
    fn next(&mut self, some: &mut Vec<Folder>) {
        for _ in 0..(self.folders.len() / (4 * self.threads + 4)).clamp(1, 16) {
            let next = self.folders.range(self.at..).next().or_else(|| self.folders.iter().next());
            let Some((at, _)) = next else { return };
            self.at = *at;
            some.extend(self.folders.remove(&self.at));
        }
    }
}

/// Lists a folder and everything in it, many at a time: nearly all of the time
/// goes by waiting for the drive, which is quicker when it can choose.
struct Walk<'a> {
    p: &'a Progress,
    /// How many threads there may be.
    most: usize,
    to_do: Mutex<ToDo>,
    news: Condvar,
}

impl Walk<'_> {
    fn work<'s>(&'s self, scope: &'s Scope<'s, '_>) {
        /// Nobody waits for a thread that fell over.
        struct Busy<'a, 'b>(&'a Walk<'b>);
        impl Drop for Busy<'_, '_> {
            fn drop(&mut self) {
                if thread::panicking() {
                    self.0.p.stop.store(true, Relaxed);
                }
                let mut to_do = self.0.to_do();
                to_do.busy -= 1;
                if to_do.busy == 0 {
                    self.0.news.notify_all();
                }
            }
        }
        let (mut listing, mut list, mut some, mut inside) = (vec![], List::default(), vec![], vec![]);
        let mut to_do = self.to_do();
        loop {
            if self.p.stop.load(Relaxed) {
                to_do.folders.clear();
            }
            to_do.next(&mut some);
            if !some.is_empty() {
                to_do.busy += 1;
                drop(to_do);
                let busy = Busy(self);
                for folder in some.drain(..) {
                    self.list(folder, &mut listing, &mut list, &mut inside);
                }
                if !inside.is_empty() {
                    let mut to_do = self.to_do();
                    // This one takes one of them.
                    for _ in 1..inside.len().min(to_do.idle + 1) {
                        self.news.notify_one();
                    }
                    to_do.folders.extend(inside.drain(..));
                    while to_do.threads + 1 < self.most && to_do.folders.len() > to_do.idle {
                        // They are idle until they get here.
                        (to_do.threads, to_do.idle) = (to_do.threads + 1, to_do.idle + 1);
                        scope.spawn(|| {
                            self.to_do().idle -= 1;
                            self.work(scope);
                        });
                    }
                }
                drop(busy);
                to_do = self.to_do();
            } else if to_do.busy == 0 {
                return;
            } else {
                to_do.idle += 1;
                to_do = self.news.wait(to_do).unwrap_or_else(|e| e.into_inner());
                to_do.idle -= 1;
            }
        }
    }

    fn to_do(&self) -> MutexGuard<'_, ToDo> {
        self.to_do.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds what is in a folder to the index, and the folders among that to
    /// `inside`.
    fn list(&self, folder: Folder, listing: &mut Vec<u64>, list: &mut List, inside: &mut Vec<((u64, u32), Folder)>) {
        let (p, Folder { path, number, depth }) = (self.p, folder);
        if p.stop.load(Relaxed) {
            return;
        }
        list.clear();
        let before = inside.len();
        let (mut bytes, mut files) = (0, 0);
        let mut each = |e: Listed| {
            let Some(entry) = e.entry() else { return };
            if entry.folder {
                let number = list.len() as u32;
                inside.push(((place_of(entry.id), 0), Folder { path: path.join(e.whole_name()), number, depth: depth + 1 }));
            } else {
                bytes += entry.size;
                files += 1;
            }
            list.push(e.letters(), entry);
        };
        let read = if depth < DEEPEST { look(&path, listing, &mut each) } else { Err(io::Error::other("too deep")) };
        if read.is_err() {
            p.denied.fetch_add(1, Relaxed);
        }
        p.bytes.fetch_add(bytes, Relaxed);
        p.files.fetch_add(files, Relaxed);
        let first = if list.len() > 0 { p.index.lock().unwrap().add(number, list) } else { 0 };
        for (at, folder) in &mut inside[before..] {
            folder.number += first;
            at.1 = folder.number;
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Drive {
    /// `C:`. On a Mac nothing for the drive it starts from, and otherwise where
    /// it is: `/Volumes/Name`.
    pub letter: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
    /// Built in, not one that gets pulled out.
    pub fixed: bool,
}

impl Drive {
    /// The way people know it.
    pub fn name(&self) -> String {
        match (cfg!(windows), self.label.as_str()) {
            (true, "") => format!("Drive {}", self.letter),
            (true, label) => format!("{label} ({})", self.letter),
            (false, label) => label.to_string(),
        }
    }
}

/// Whether a path is a folder or drive, or something in it. Both in lower case.
pub fn within(inner: &str, outer: &str) -> bool {
    let next = inner.as_bytes().get(outer.len());
    is_place(outer) && drive_of(inner) == drive_of(outer) && inner.starts_with(outer) && next.is_none_or(|c| *c == SEP as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deletion_reaches_every_folder_around_it() {
        let node = |name: &str, size, files, kids| Node { name: name.into(), size, files, is_file: files == 1, kids, ..Default::default() };
        let mut root = node("", 100, 20, vec![
            node("Films", 70, 5, vec![node("a.mkv", 40, 1, vec![]), node("B.mkv", 25, 1, vec![])]),
            node("Other", 20, 10, vec![]),
        ]);
        let path = |p: &str| p.split('/').map(String::from).collect::<Vec<_>>();
        assert_eq!(root.cut(&path("films/b.mkv"), (25, 1), None), (25, 1));
        assert_eq!((root.size, root.files, root.kids[0].size, root.kids[0].files), (75, 19, 45, 4));
        assert!(root.kids[0].kids[1].gone && root.kids[0].kids[0].size == 40);
        // It is still shown as large as it was.
        assert_eq!((root.kids[0].kids[1].size, root.kids[0].lost, root.lost, root.room()), (25, 25, 25, 100));
        // Too small to be listed, and never more than there was.
        assert_eq!(root.cut(&path("films/tiny.txt"), (3, 1), None), (3, 1));
        assert_eq!(root.cut(&path("films/large.txt"), (99, 1), None), (2, 1));
        // Part of it is left, and more than there was at the scan.
        assert_eq!(root.cut(&path("other"), (20, 10), Some(node("", 24, 11, vec![]))), (-4, -1));
        assert_eq!((root.size, root.files, root.kids[1].size), (74, 18, 24));
        assert_eq!(root.kids[1].name, "Other");
        assert_eq!(root.cut(&path("films"), (40, 2), None), (40, 2));
        assert_eq!((root.size, root.files), (34, 16));
        assert_eq!((root.kids[0].room(), root.lost), (65, 65));
        // The same name again, once the first is gone.
        assert_eq!(root.cut(&path("films"), (0, 0), None), (0, 0));
    }

    #[test]
    fn what_is_gone_from_a_folder_that_stays_is_known() {
        let node = |name: &str, size, kids| Node { name: name.into(), size, files: 1, is_file: name.contains('.'), kids, ..Default::default() };
        let temp = vec![node("old", 60, vec![node("a.log", 40, vec![]), node("b.log", 20, vec![])]), node("c.tmp", 30, vec![])];
        let mut root = node("", 90, vec![node("Temp", 90, temp)]);
        // One file was in use, so the folder it is in stayed too.
        let left = node("", 20, vec![node("Old", 20, vec![node("b.log", 20, vec![])])]);
        assert_eq!(root.cut(&["temp".into()], (90, 3), Some(left)).0, 70);
        let temp = &root.kids[0];
        let names = |node: &Node| node.kids.iter().map(|k| (k.name.clone(), k.size, k.gone)).collect::<Vec<_>>();
        assert_eq!(names(temp), [("Old".into(), 20, false), ("c.tmp".into(), 30, true)]);
        assert_eq!(names(&temp.kids[0]), [("b.log".into(), 20, false), ("a.log".into(), 40, true)]);
        assert_eq!((temp.size, temp.room(), root.room()), (20, 90, 90));
        // Once more, and now all of it goes.
        assert_eq!(root.cut(&["temp".into()], (20, 1), Some(node("", 0, vec![]))).0, 20);
        assert_eq!((root.size, root.room(), root.kids[0].kids.iter().all(|k| k.gone)), (0, 90, true));
    }

    #[test]
    fn parts_of_a_job_stay_in_order() {
        let done = in_turn(7, 500, || Ok::<_, usize>(0), |mine, i| {
            *mine += 1;
            if i % 50 == 0 {
                thread::sleep(std::time::Duration::from_millis(3));
            }
            Ok((i, *mine > 0))
        });
        assert!(done.unwrap().into_iter().enumerate().all(|(n, (i, counted))| n == i && counted));
        assert_eq!(in_turn(3, 100, || Ok(()), |_, i| if i == 40 { Err(i) } else { Ok(i) }), Err(40));
        assert_eq!(in_turn(3, 100, || Err::<(), _>("no"), |_, i| Ok(i)), Err("no"));
        assert_eq!(in_turn(3, 0, || Ok::<_, ()>(()), |_, i| Ok(i)), Ok(vec![]));
    }

    #[test]
    fn many_folders_are_all_found() {
        let dir = std::env::temp_dir().join("stowaway-walk-test");
        let _ = std::fs::remove_dir_all(&dir);
        // Whole blocks, as a Mac counts those and Windows what is in them.
        let long = |n: usize| n % 5 * 4096;
        for a in 0..12 {
            for b in 0..12 {
                let inner = dir.join(format!("{a}/{b}/deep/deeper"));
                std::fs::create_dir_all(&inner).unwrap();
                std::fs::write(inner.join("file"), vec![1; long(a * 12 + b)]).unwrap();
            }
        }
        for _ in 0..8 {
            let p = Progress::default();
            scan(dir.to_str().unwrap(), &p);
            let index = p.index.lock().unwrap();
            assert_eq!((index.len(), index.size(0)), (1 + 12 + 144 * 4, (0..144).map(|n| long(n) as u64).sum()));
            // Each is in the folder that it is in.
            let whole = |i: usize| index.folder(i) || std::fs::metadata(index.path(i)).unwrap().len() == index.size(i);
            assert!((1..index.len()).all(whole));
        }
        let p = Progress { stop: true.into(), ..Default::default() };
        scan(dir.to_str().unwrap(), &p);
        assert_eq!(p.index.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// How long a real drive takes: cargo test --release how_fast -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_fast() {
        let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();
        for d in drives() {
            for _ in 0..2 {
                let p = Progress::default();
                let start = std::time::Instant::now();
                scan(&d.letter, &p);
                let all = start.elapsed();
                let index = p.index.lock().unwrap();
                let node = index.tree();
                let types = index.types().len();
                println!(
                    "{} {} files, {} MB of {} used, in {all:?}, and {:?} for the tree and {types} types",
                    d.letter, node.files, node.size >> 20, (d.total - d.free) >> 20, start.elapsed() - all
                );
                for k in node.kids.iter().take(9) {
                    println!("   {} {} files {} MB", k.name, k.files, k.size >> 20);
                }
                for text in ["", "e", "readme", "*.dll", "video:", "path:steam", "size:>1gb", "zqzq"] {
                    let start = std::time::Instant::now();
                    let mut hits: Vec<_> = crate::query::Query::read(text, 0).unwrap().find(&index).into_iter().map(|i| (0, i)).collect();
                    let (all, found) = (hits.len(), start.elapsed());
                    crate::query::first(&[&index], &mut hits, crate::query::Order::Name, false, 400);
                    println!("   {text:12} {all:8} in {found:?}, {:?} with sorting", start.elapsed());
                }
            }
        }
    }
}
