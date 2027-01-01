//! Walks a drive or folder and adds up what each part really takes up. Read only.

pub use crate::disk::*;
use crate::index::{Index, List};
use rayon::prelude::*;
use std::cell::Cell;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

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
    /// Deleted since. It keeps its place, because others are found by theirs.
    pub gone: bool,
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
                    let named = self.kids.iter().fold((0, 0), |n, k| (n.0 + k.size, n.1 + k.files));
                    let now = now.map_or((0, 0), |n| (n.size, n.files));
                    (was.0.saturating_sub(now.0).min(self.size - named.0) as i64,
                     was.1.saturating_sub(now.1).min(self.files - named.1) as i64)
                }
            };
            self.size = self.size.wrapping_add_signed(-lost.0);
            self.files = self.files.wrapping_add_signed(-lost.1);
            return lost;
        }
        match now {
            Some(now) => (self.size, self.files, self.kids) = (now.size, now.files, now.kids),
            None => (self.size, self.files, self.kids, self.gone) = (0, 0, vec![], true),
        }
        (old.0 as i64 - self.size as i64, old.1 as i64 - self.files as i64)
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
    walk(&long(root), 0, 0, p);
    let mut index = std::mem::take(&mut *p.index.lock().unwrap());
    index.settle(1, &p.stop);
    p.bytes.store(index.size(0), Relaxed);
    *p.index.lock().unwrap() = index;
}

/// Adds what is in a folder to an index that already has the folder itself.
pub fn walk_into(path: &Path, number: u32, p: &Progress) {
    walk(path, number, 0, p);
}

/// Kept from one folder to the next, so nothing is set aside again each time.
#[derive(Default)]
struct Desk {
    listing: Vec<u64>,
    list: List,
}

thread_local!(static DESK: Cell<Option<Box<Desk>>> = const { Cell::new(None) });

/// `number` is the folder in the index.
fn walk(path: &Path, number: u32, depth: usize, p: &Progress) {
    if p.stop.load(Relaxed) {
        return;
    }
    let mut desk = DESK.take().unwrap_or_default();
    let Desk { listing, list } = &mut *desk;
    list.clear();
    let mut folders: Vec<(OsString, u32)> = Vec::new();
    let (mut bytes, mut files) = (0, 0);
    let mut each = |e: Listed| {
        let Some(entry) = e.entry() else { return };
        if entry.folder {
            folders.push((e.whole_name(), list.len() as u32));
        } else {
            bytes += entry.size;
            files += 1;
        }
        list.push(e.letters(), entry);
    };
    let read = if depth < DEEPEST { look(path, listing, &mut each) } else { Err(io::Error::other("too deep")) };
    if read.is_err() {
        p.denied.fetch_add(1, Relaxed);
    }
    p.bytes.fetch_add(bytes, Relaxed);
    p.files.fetch_add(files, Relaxed);
    let first = if list.len() > 0 { p.index.lock().unwrap().add(number, list) } else { 0 };
    // Put back first: the folders inside want to use it too.
    DESK.set(Some(desk));
    folders
        .into_par_iter()
        .for_each(|(name, i)| walk(&path.join(&name), first + i, depth + 1, p));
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
        let node = |name: &str, size, files, kids| Node { name: name.into(), size, files, is_file: files == 1, gone: false, kids };
        let mut root = node("", 100, 20, vec![
            node("Films", 70, 5, vec![node("a.mkv", 40, 1, vec![]), node("B.mkv", 25, 1, vec![])]),
            node("Other", 20, 10, vec![]),
        ]);
        let path = |p: &str| p.split('/').map(String::from).collect::<Vec<_>>();
        assert_eq!(root.cut(&path("films/b.mkv"), (25, 1), None), (25, 1));
        assert_eq!((root.size, root.files, root.kids[0].size, root.kids[0].files), (75, 19, 45, 4));
        assert!(root.kids[0].kids[1].gone && root.kids[0].kids[0].size == 40);
        // Too small to be listed, and never more than there was.
        assert_eq!(root.cut(&path("films/tiny.txt"), (3, 1), None), (3, 1));
        assert_eq!(root.cut(&path("films/large.txt"), (99, 1), None), (2, 1));
        // Part of it is left, and more than there was at the scan.
        assert_eq!(root.cut(&path("other"), (20, 10), Some(node("", 24, 11, vec![]))), (-4, -1));
        assert_eq!((root.size, root.files, root.kids[1].size), (74, 18, 24));
        assert_eq!(root.kids[1].name, "Other");
        assert_eq!(root.cut(&path("films"), (40, 2), None), (40, 2));
        assert_eq!((root.size, root.files), (34, 16));
        // The same name again, once the first is gone.
        assert_eq!(root.cut(&path("films"), (0, 0), None), (0, 0));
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
