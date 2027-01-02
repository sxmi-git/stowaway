//! Finds files with exactly the same contents. Read only.
//!
//! Files of the same length are compared in steps: first a little from the
//! start, then from the middle and the end, then everything, byte by byte.
//! Nothing is judged by name. If more than a few hundred agree in the first
//! steps, the rest of those is left out.
//!
//! Drives without moving parts are read in many places at once. One with moving
//! parts reads one pair after the other, a lot of each at a time, and doesn't
//! hold up the others. What was the same the last time, and wasn't changed since,
//! isn't read again.

use crate::scan::{Progress, SECTOR, at_once, drive_of, identity, in_turn, is_here, is_quick, long, open_whole, read_at};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread;
use std::time::SystemTime;

/// Smaller files are not worth anybody's time.
pub const SMALLEST: u64 = 1 << 20;
const TASTE: usize = 16 << 10;
/// How much of a file is read at a time. With moving parts, going from one file
/// to the next takes longer than reading a few MB.
const STEP: usize = 4 << 20;
const SLOW_STEP: usize = 8 << 20;
/// Memory for reading one group of files side by side.
const AT_ONCE: usize = 16 << 20;
/// Each of them is held open and read at the same time as the others.
const MOST_COPIES: usize = 500;
/// Large files are split into parts of this size, to read several at once.
const PART: u64 = 256 << 20;
/// How many things are read at once on drives without moving parts. More of them
/// only get in each other's way.
const AT_A_TIME: usize = 4;

#[derive(serde::Serialize, Clone, Debug)]
pub struct Same {
    pub size: u64,
    pub paths: Vec<String>,
}

/// Files that could all be the same.
struct Alike {
    size: u64,
    paths: Vec<String>,
}

impl Alike {
    /// How much there is to read.
    fn bytes(&self) -> u64 {
        self.size * self.paths.len() as u64
    }
}

/// Files that were the same, by their paths: how long they were, when they were
/// last changed, and which group they were in.
#[derive(Default)]
pub struct Seen {
    files: HashMap<String, (u64, SystemTime, usize)>,
    groups: usize,
}

impl Seen {
    fn has(&self, group: &Alike, times: &HashMap<String, SystemTime>) -> bool {
        let of = |path: &String| self.files.get(path).filter(|(size, time, _)| *size == group.size && times.get(path) == Some(time)).map(|(.., n)| *n);
        let first = of(&group.paths[0]);
        first.is_some() && group.paths.iter().all(|path| of(path) == first)
    }

    fn add(&mut self, same: &Same, times: &HashMap<String, SystemTime>) {
        self.groups += 1;
        for path in &same.paths {
            if let Some(time) = times.get(path) {
                self.files.insert(path.clone(), (same.size, *time, self.groups));
            }
        }
    }
}

/// What there is to tell before all of it is done.
pub enum News<'a> {
    /// How much there is to read.
    Bytes(u64),
    Found(&'a Same),
}

/// Groups of identical files, those that waste most first. When it is stopped,
/// those that were found until then.
pub fn find(paths: Vec<String>, seen: &mut Seen, p: &Progress, tell: impl Fn(News) + Sync) -> Vec<Same> {
    let (groups, times) = by_length(paths, p);
    let groups = by_taste(groups, p, true);
    let mut groups = by_taste(groups, p, false);
    if p.stop.load(Relaxed) {
        return vec![];
    }
    for group in &mut groups {
        group.paths.sort();
        group.paths.truncate(MOST_COPIES);
    }
    let (again, groups): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| seen.has(group, &times));
    tell(News::Bytes(groups.iter().map(Alike::bytes).sum()));
    let again: Vec<Same> = again.into_iter().map(|Alike { size, paths }| Same { size, paths }).collect();
    again.iter().for_each(|same| tell(News::Found(same)));

    // Each of those with moving parts has a thread of its own, and so has
    // everything else together.
    let mut lanes: HashMap<Option<String>, Vec<Alike>> = HashMap::new();
    let mut quick: HashMap<String, bool> = HashMap::new();
    for group in groups {
        let slow = group.paths.iter().map(|path| drive_of(path)).find(|drive| !*quick.entry(drive.to_string()).or_insert_with(|| is_quick(drive)));
        lanes.entry(slow.map(str::to_string)).or_default().push(group);
    }
    let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(AT_A_TIME).build() else { return vec![] };
    let same = |group: Alike, quick: bool| {
        let size = group.size;
        let found = compare(group, quick, p).into_iter().map(move |paths| Same { size, paths });
        found.inspect(|same| tell(News::Found(same)))
    };
    let lane = |(slow, mut groups): (Option<String>, Vec<Alike>)| -> Vec<Same> {
        groups.sort_by_key(|group| std::cmp::Reverse(group.bytes()));
        if slow.is_none() {
            return pool.install(|| groups.into_par_iter().flat_map_iter(|group| same(group, true)).collect());
        }
        groups.into_iter().take_while(|_| !p.stop.load(Relaxed)).flat_map(|group| same(group, false)).collect()
    };
    let mut found: Vec<Same> = thread::scope(|scope| {
        let all: Vec<_> = lanes.into_iter().map(|one| scope.spawn(|| lane(one))).collect();
        all.into_iter().flat_map(|one| one.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    found.iter().for_each(|same| seen.add(same, &times));
    found.extend(again);
    in_order(&mut found);
    found
}

impl Same {
    /// How much would be free with only one of them.
    pub fn extra(&self) -> u64 {
        self.size * (self.paths.len() as u64 - 1)
    }
}

/// Those that waste most first.
pub fn in_order(all: &mut [Same]) {
    all.sort_by(|a, b| b.extra().cmp(&a.extra()).then_with(|| a.paths.cmp(&b.paths)));
}

/// Does something with each of them, many at the same time.
fn each<T: Send>(count: usize, one: impl Fn(usize) -> T + Sync) -> Vec<T> {
    in_turn(at_once(), count, || Ok(()), |_, i| Ok::<T, Infallible>(one(i))).unwrap_or_else(|never| match never {})
}

/// Files of the same length, and when each of them was changed. Most are the only
/// one of their length.
fn by_length(paths: Vec<String>, p: &Progress) -> (Vec<Alike>, HashMap<String, SystemTime>) {
    let lengths = each(paths.len(), |i| {
        if p.stop.load(Relaxed) {
            return None;
        }
        let meta = fs::symlink_metadata(long(&paths[i])).ok()?;
        (meta.is_file() && is_here(&meta) && meta.len() >= SMALLEST).then(|| (meta.len(), meta.modified().ok()))
    });
    let mut groups: HashMap<u64, Vec<(String, Option<SystemTime>)>> = HashMap::new();
    for (length, path) in lengths.into_iter().zip(paths) {
        if let Some((length, time)) = length {
            groups.entry(length).or_default().push((path, time));
        }
    }
    groups.retain(|_, files| files.len() > 1);
    let times = groups.values().flatten().filter_map(|(path, time)| Some((path.clone(), (*time)?))).collect();
    let alike = groups.into_iter().map(|(size, files)| Alike { size, paths: files.into_iter().map(|(path, _)| path).collect() });
    (alike.collect(), times)
}

/// Many different files have the same length, and a little of each tells nearly
/// all of them apart. `first` looks at the start, and otherwise it is the middle
/// and the end.
fn by_taste(groups: Vec<Alike>, p: &Progress, first: bool) -> Vec<Alike> {
    let mut all: Vec<(u64, usize, String)> = groups.into_iter().enumerate().flat_map(|(n, g)| g.paths.into_iter().map(move |path| (g.size, n, path))).collect();
    // Those in the same folder are likely to be near each other.
    all.sort_by(|a, b| a.2.cmp(&b.2));
    let tastes = each(all.len(), |i| {
        if p.stop.load(Relaxed) {
            return None;
        }
        let (size, _, path) = &all[i];
        let file = File::open(long(path)).ok()?;
        let places: &[u64] = if first { &[0] } else { &[size / 2, size.saturating_sub(TASTE as u64)] };
        let mut hasher = DefaultHasher::new();
        for at in places {
            let mut taste = [0; TASTE];
            fill(&file, &mut taste, *at).ok()?;
            hasher.write(&taste);
        }
        // Only to put them in groups: whether they are the same is seen later.
        Some((hasher.finish(), if first { identity(&file) } else { None }))
    });
    let mut seen = HashSet::new();
    let mut alike: HashMap<(usize, u64), Alike> = HashMap::new();
    for ((size, n, path), taste) in all.into_iter().zip(tastes) {
        let Some((taste, name)) = taste else { continue };
        // A second name for the same file takes up no extra space.
        if name.is_none_or(|name| seen.insert(name)) {
            alike.entry((n, taste)).or_insert_with(|| Alike { size, paths: vec![] }).paths.push(path);
        }
    }
    alike.into_values().filter(|g| g.paths.len() > 1).collect()
}

type Copy = (String, File);

/// How far along a group is. However much of it has to be read, in the end it
/// counts as what it was expected to be.
struct Count<'a> {
    p: &'a Progress,
    left: AtomicU64,
}

impl Count<'_> {
    fn add(&self, bytes: u64) {
        let before = self.left.try_update(Relaxed, Relaxed, |left| Some(left.saturating_sub(bytes))).unwrap_or_default();
        self.p.bytes.fetch_add(bytes.min(before), Relaxed);
    }

    fn stopped(&self) -> bool {
        self.p.stop.load(Relaxed)
    }
}

/// Reads all of these files and gives the groups that are the same.
fn compare(group: Alike, quick: bool, p: &Progress) -> Vec<Vec<String>> {
    let count = Count { p, left: AtomicU64::new(group.bytes()) };
    let size = group.size;
    let open = |path: String| open_whole(&long(&path)).ok().map(|file| (path, file));
    let group: Vec<Copy> = group.paths.into_iter().take_while(|_| !count.stopped()).filter_map(open).collect();
    // Nearly always they turn out to be the same.
    let groups = if group.len() < 2 {
        vec![]
    } else if all_same(&group, size, quick, &count) {
        vec![group]
    } else if group.len() == 2 {
        vec![]
    } else {
        split(group, size, &count)
    };
    count.add(u64::MAX);
    let mut found = vec![];
    for mut group in groups {
        // One that has got longer or shorter meanwhile is not a copy any more.
        group.retain(|(_, file)| file.metadata().is_ok_and(|m| m.len() == size));
        if group.len() > 1 {
            p.files.fetch_add(group.len() as u64, Relaxed);
            found.push(group.into_iter().map(|(path, _)| path).collect());
        }
    }
    if p.stop.load(Relaxed) { vec![] } else { found }
}

/// Whether all of them are the same as the first, from start to end.
fn all_same(group: &[Copy], size: u64, quick: bool, count: &Count) -> bool {
    let step = if quick { STEP } else { SLOW_STEP };
    let part = |from: u64, to: u64| {
        let (mut one, mut other) = (Block::new(step), Block::new(step));
        let mut at = from;
        while at < to {
            let n = (step as u64).min(to - at) as usize;
            if count.stopped() || one.read(&group[0].1, n, at).is_err() {
                return false;
            }
            for (_, file) in &group[1..] {
                if other.read(file, n, at).is_err() || one.has(n) != other.has(n) {
                    return false;
                }
            }
            count.add((n * group.len()) as u64);
            at += n as u64;
        }
        true
    };
    if !quick || size <= PART {
        return part(0, size);
    }
    (0..size.div_ceil(PART)).into_par_iter().all(|n| part(n * PART, ((n + 1) * PART).min(size)))
}

/// Reads a group side by side and splits it wherever the contents differ.
fn split(group: Vec<Copy>, size: u64, count: &Count) -> Vec<Vec<Copy>> {
    let mut waiting: Vec<(u64, Vec<Copy>)> = vec![(0, group)];
    let mut found = vec![];
    while let Some((mut at, mut group)) = waiting.pop() {
        let step = (AT_ONCE / group.len()).clamp(64 << 10, 1 << 20).next_multiple_of(SECTOR);
        let mut blocks: Vec<Block> = group.iter().map(|_| Block::new(step)).collect();
        while at < size && group.len() > 1 {
            if count.stopped() {
                return vec![];
            }
            let step = (step as u64).min(size - at) as usize;
            // Which of the files so far each one is the same as.
            let mut kinds: Vec<Vec<usize>> = vec![];
            for i in 0..group.len() {
                if blocks[i].read(&group[i].1, step, at).is_err() {
                    continue;
                }
                match kinds.iter_mut().find(|kind| blocks[kind[0]].has(step) == blocks[i].has(step)) {
                    Some(kind) => kind.push(i),
                    None => kinds.push(vec![i]),
                }
            }
            count.add((step * group.len()) as u64);
            at += step as u64;
            if kinds.len() != 1 || kinds[0].len() != group.len() {
                let mut old: Vec<Option<Copy>> = group.into_iter().map(Some).collect();
                let mut parts = kinds
                    .into_iter()
                    .filter(|kind| kind.len() > 1)
                    .map(|kind| kind.into_iter().filter_map(|i| old[i].take()).collect::<Vec<_>>());
                group = parts.next().unwrap_or_default();
                waiting.extend(parts.map(|part| (at, part)));
            }
        }
        if group.len() > 1 {
            found.push(group);
        }
    }
    found
}

/// Part of a file, in memory that `open_whole` can read into.
struct Block {
    room: Vec<u8>,
    from: usize,
}

impl Block {
    fn new(size: usize) -> Block {
        let room = vec![0u8; size.next_multiple_of(SECTOR) + SECTOR];
        let from = room.as_ptr().align_offset(SECTOR);
        Block { room, from }
    }

    /// Fails if the file ends before there is so much.
    fn read(&mut self, file: &File, size: usize, at: u64) -> io::Result<()> {
        let room = &mut self.room[self.from..][..size.next_multiple_of(SECTOR)];
        let mut got = 0;
        while got < size {
            let n = read_at(file, &mut room[got..], at + got as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            got += n;
        }
        Ok(())
    }

    fn has(&self, size: usize) -> &[u8] {
        &self.room[self.from..][..size]
    }
}

/// Fails if the file ends before the block is full.
fn fill(file: &File, mut block: &mut [u8], mut at: u64) -> io::Result<()> {
    while !block.is_empty() {
        let n = read_at(file, block, at)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        block = &mut block[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::MAIN_SEPARATOR_STR;
    use crate::scan::SEP;

    #[test]
    fn only_exact_copies_count() {
        let dir = std::env::temp_dir().join("stowaway-dupes-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut data = vec![7u8; 3 << 20];
        let write = |name: &str, data: &[u8]| {
            fs::write(dir.join(name), data).unwrap();
            dir.join(name).to_str().unwrap().replace('/', MAIN_SEPARATOR_STR)
        };
        let mut paths = vec![write("a", &data), write("b", &data)];
        // The same start, a different end.
        *data.last_mut().unwrap() = 8;
        paths.extend([write("c", &data), write("d", &data)]);
        data[1 << 20] = 1;
        paths.push(write("e", &data));
        paths.push(write("small1", b"x"));
        paths.push(write("small2", b"x"));
        fs::hard_link(dir.join("a"), dir.join("a again")).unwrap();
        paths.push(format!("{}{SEP}a again", dir.to_str().unwrap()));
        paths.push(format!("{}{SEP}missing", dir.to_str().unwrap()));

        let found = find(paths, &mut Seen::default(), &Progress::default(), |_| ());
        let names: Vec<Vec<&str>> = found
            .iter()
            .map(|s| s.paths.iter().map(|p| p.rsplit(SEP).next().unwrap()).collect())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&vec!["a", "b"]) && names.contains(&vec!["c", "d"]), "{names:?}");
        assert_eq!(found[0].size, 3 << 20);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Two that are the same among many of that length, and last by name.
    #[test]
    fn copies_among_many_others_are_found() {
        let dir = std::env::temp_dir().join("stowaway-among-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut data = vec![5u8; SMALLEST as usize];
        let mut paths = vec![];
        for i in 0..260u32 {
            data[..4].copy_from_slice(&i.min(258).to_le_bytes());
            let path = dir.join(format!("{i:03}"));
            fs::write(&path, &data).unwrap();
            paths.push(path.to_str().unwrap().replace('/', MAIN_SEPARATOR_STR));
        }
        let last = paths[258..].to_vec();
        let found = find(paths, &mut Seen::default(), &Progress::default(), |_| ());
        assert_eq!(found.iter().map(|s| s.paths.clone()).collect::<Vec<_>>(), [last]);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Large ones are read in several parts, and not again until they change.
    #[test]
    fn what_was_the_same_is_read_once() {
        let dir = std::env::temp_dir().join("stowaway-again-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let size = PART + (1 << 20) + 5;
        let name = |name: &str| dir.join(name).to_str().unwrap().replace('/', MAIN_SEPARATOR_STR);
        for name in ["a", "b", "c"] {
            File::create(dir.join(name)).unwrap().set_len(size).unwrap();
        }
        let write = |name: &str, at: u64| {
            use std::io::{Seek, Write};
            let mut file = File::options().write(true).open(dir.join(name)).unwrap();
            file.seek(io::SeekFrom::Start(at)).unwrap();
            file.write_all(b"!").unwrap();
        };
        // Where no taste is taken, and in the last part.
        write("c", PART + 9);
        let mut seen = Seen::default();
        let mut look = || {
            let (p, goal, told) = (Progress::default(), AtomicU64::new(0), AtomicU64::new(0));
            let found = find(["a", "b", "c"].map(name).to_vec(), &mut seen, &p, |news| match news {
                News::Bytes(bytes) => goal.store(bytes, Relaxed),
                News::Found(_) => _ = told.fetch_add(1, Relaxed),
            });
            let goal = goal.into_inner();
            assert_eq!((p.bytes.load(Relaxed), told.into_inner()), (goal, found.len() as u64));
            (found.into_iter().map(|same| same.paths).collect::<Vec<_>>(), goal / size)
        };
        let both = vec![vec![name("a"), name("b")]];
        assert_eq!(look(), (both.clone(), 3));
        // All three could still be the same for all it knows.
        assert_eq!(look(), (both, 3));
        fs::remove_file(dir.join("c")).unwrap();
        assert_eq!(look().1, 0);
        write("b", 100 << 20);
        assert_eq!(look(), (vec![], 2));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Stopped after the first of them, that one is still known.
    #[test]
    fn what_was_found_stays_when_it_is_stopped() {
        let dir = std::env::temp_dir().join("stowaway-stop-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut paths = vec![];
        for i in 0..40u32 {
            let path = dir.join(format!("{i:02}"));
            fs::write(&path, vec![(i / 2) as u8; SMALLEST as usize + 4096 * (i / 2) as usize]).unwrap();
            paths.push(path.to_str().unwrap().replace('/', MAIN_SEPARATOR_STR));
        }
        let (mut seen, p) = (Seen::default(), Progress::default());
        let found = find(paths.clone(), &mut seen, &p, |news| {
            if let News::Found(_) = news {
                p.stop.store(true, Relaxed);
            }
        });
        assert!((1..20).contains(&found.len()), "{}", found.len());
        let (goal, p) = (AtomicU64::new(0), Progress::default());
        let all = find(paths, &mut seen, &p, |news| if let News::Bytes(bytes) = news { goal.store(bytes, Relaxed) });
        // Only the others are read.
        let left: u64 = all.iter().filter(|a| found.iter().all(|f| f.paths != a.paths)).map(|a| a.size * 2).sum();
        assert_eq!((all.len(), goal.into_inner()), (20, left));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn many_copies_split_in_the_middle() {
        let dir = std::env::temp_dir().join("stowaway-copies-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut data = vec![3u8; (2 << 20) + 77];
        let mut paths = vec![];
        // Three kinds, which differ only where no taste is taken.
        for i in 0..30usize {
            data[(1 << 19) + 5] = (i % 3) as u8;
            let path = dir.join(format!("{i:02}"));
            fs::write(&path, &data).unwrap();
            paths.push(path.to_str().unwrap().replace('/', MAIN_SEPARATOR_STR));
        }
        let found = find(paths, &mut Seen::default(), &Progress::default(), |_| ());
        assert_eq!(found.iter().map(|s| s.paths.len()).collect::<Vec<_>>(), [10, 10, 10]);
        for same in &found {
            let kind = |p: &String| p[p.len() - 2..].parse::<usize>().unwrap() % 3;
            assert!(same.paths.iter().all(|p| kind(p) == kind(&same.paths[0])));
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
