//! Finds files with exactly the same contents. Read only.
//!
//! Files of the same length are compared in steps: first a little from the
//! start, the middle and the end, then everything, byte by byte. Nothing is
//! judged by name. If more than a few hundred agree in the first step, the rest
//! of those is left out.

use crate::scan::{ONLINE_ONLY, Progress, long, readers};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::os::windows::fs::{FileExt, MetadataExt};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};

/// Smaller files are not worth anybody's time.
pub const SMALLEST: u64 = 1 << 20;
const TASTE: usize = 16 << 10;
/// Memory for reading one group of files side by side.
const AT_ONCE: usize = 16 << 20;
/// Each of them is held open and read at the same time as the others.
const MOST_COPIES: usize = 500;

#[derive(serde::Serialize, Debug)]
pub struct Same {
    pub size: u64,
    pub paths: Vec<String>,
}

/// Groups of identical files, those that waste most first.
pub fn find(paths: Vec<String>, p: &Progress) -> Vec<Same> {
    let mut lengths: HashMap<u64, Vec<String>> = HashMap::new();
    let measured: Vec<_> = paths
        .into_par_iter()
        .filter(|_| !p.stop.load(Relaxed))
        .filter_map(|path| {
            let meta = fs::symlink_metadata(long(&path)).ok()?;
            // Reading an online-only file would download it.
            let here = meta.is_file() && meta.file_attributes() & ONLINE_ONLY == 0;
            (here && meta.len() >= SMALLEST).then_some((meta.len(), path))
        })
        .collect();
    for (length, path) in measured {
        lengths.entry(length).or_default().push(path);
    }
    let mut groups: Vec<_> = lengths.into_iter().filter(|(_, paths)| paths.len() > 1).collect();
    groups.sort_by_key(|(length, paths)| std::cmp::Reverse(length * paths.len() as u64));

    // As many at a time as the slowest drive can take.
    let drives: HashSet<&str> = groups.iter().flat_map(|g| &g.1).filter_map(|path| path.get(..2)).collect();
    let threads = drives.into_iter().map(readers).min().unwrap_or(2);
    let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(threads).build() else { return vec![] };
    let mut found: Vec<Same> = pool.install(|| {
        groups
            .into_par_iter()
            .flat_map_iter(|(size, mut paths)| {
                paths.sort();
                same(paths, size, p).into_iter().map(move |paths| Same { size, paths })
            })
            .collect()
    });
    found.sort_by_key(|s| std::cmp::Reverse(s.size * (s.paths.len() as u64 - 1)));
    found
}

type Copy = (String, File);

fn same(paths: Vec<String>, size: u64, p: &Progress) -> Vec<Vec<String>> {
    // Only to put them in groups: whether they are the same is seen later.
    let mut tastes: HashMap<u64, Vec<String>> = HashMap::new();
    let mut seen = HashSet::new();
    for path in paths {
        if p.stop.load(Relaxed) {
            return vec![];
        }
        let Ok(file) = File::open(long(&path)) else { continue };
        // A second name for the same file takes up no extra space.
        if identity(&file).is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        // Many different files start the same, so this tells most apart
        // without reading all of them.
        let mut taste = vec![0; TASTE * 3];
        let places = [0, size / 2, size.saturating_sub(TASTE as u64)];
        let read = taste.chunks_mut(TASTE).zip(places).all(|(part, at)| fill(&file, part, at).is_ok());
        if read {
            let mut hasher = DefaultHasher::new();
            hasher.write(&taste);
            tastes.entry(hasher.finish()).or_default().push(path);
        }
    }
    tastes.into_values().filter(|alike| alike.len() > 1).flat_map(|alike| compare(alike, size, p)).collect()
}

/// Reads all of these files and gives the groups that are the same.
fn compare(mut paths: Vec<String>, size: u64, p: &Progress) -> Vec<Vec<String>> {
    paths.truncate(MOST_COPIES);
    let open = |path: String| File::open(long(&path)).ok().map(|file| (path, file));
    let mut waiting: Vec<(u64, Vec<Copy>)> = vec![(0, paths.into_iter().filter_map(open).collect())];
    let mut found = vec![];
    // Reads a group side by side and splits it wherever the contents differ.
    while let Some((mut at, mut group)) = waiting.pop() {
        let step = (AT_ONCE / group.len()).clamp(64 << 10, 1 << 20);
        let mut blocks = vec![vec![0u8; step]; group.len()];
        while at < size && group.len() > 1 {
            if p.stop.load(Relaxed) {
                return vec![];
            }
            let step = (step as u64).min(size - at) as usize;
            // Which of the files so far each one is the same as.
            let mut kinds: Vec<Vec<usize>> = vec![];
            for i in 0..group.len() {
                if fill(&group[i].1, &mut blocks[i][..step], at).is_err() {
                    continue;
                }
                match kinds.iter_mut().find(|kind| blocks[kind[0]][..step] == blocks[i][..step]) {
                    Some(kind) => kind.push(i),
                    None => kinds.push(vec![i]),
                }
            }
            p.bytes.fetch_add((step * group.len()) as u64, Relaxed);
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
        // One that has got longer or shorter meanwhile is not a copy any more.
        group.retain(|(_, file)| file.metadata().is_ok_and(|m| m.len() == size));
        if group.len() > 1 {
            p.files.fetch_add(group.len() as u64, Relaxed);
            found.push(group.into_iter().map(|(path, _)| path).collect());
        }
    }
    found
}

/// Fails if the file ends before the block is full.
fn fill(file: &File, mut block: &mut [u8], mut at: u64) -> io::Result<()> {
    while !block.is_empty() {
        let n = file.seek_read(block, at)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        block = &mut block[n..];
        at += n as u64;
    }
    Ok(())
}

fn identity(file: &File) -> Option<(u32, u32, u32)> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    (ok != 0).then_some((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_copies_count() {
        let dir = std::env::temp_dir().join("stowaway-dupes-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut data = vec![7u8; 3 << 20];
        let write = |name: &str, data: &[u8]| {
            fs::write(dir.join(name), data).unwrap();
            dir.join(name).to_str().unwrap().replace('/', "\\")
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
        paths.push(format!("{}\\a again", dir.to_str().unwrap()));
        paths.push(format!("{}\\missing", dir.to_str().unwrap()));

        let found = find(paths, &Progress::default());
        let names: Vec<Vec<&str>> = found
            .iter()
            .map(|s| s.paths.iter().map(|p| p.rsplit('\\').next().unwrap()).collect())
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
            paths.push(path.to_str().unwrap().replace('/', "\\"));
        }
        let last = paths[258..].to_vec();
        let found = find(paths, &Progress::default());
        assert_eq!(found.iter().map(|s| s.paths.clone()).collect::<Vec<_>>(), [last]);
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
            paths.push(path.to_str().unwrap().replace('/', "\\"));
        }
        let found = find(paths, &Progress::default());
        assert_eq!(found.iter().map(|s| s.paths.len()).collect::<Vec<_>>(), [10, 10, 10]);
        for same in &found {
            let kind = |p: &String| p[p.len() - 2..].parse::<usize>().unwrap() % 3;
            assert!(same.paths.iter().all(|p| kind(p) == kind(&same.paths[0])));
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
