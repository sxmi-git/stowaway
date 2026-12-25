//! Finds files with exactly the same contents. Read only.
//!
//! Files of the same length are compared in steps: first a little from the
//! start, then everything, byte by byte. Nothing is judged by name.

use crate::scan::{ONLINE_ONLY, Progress, long};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};

/// Smaller files are not worth anybody's time.
pub const SMALLEST: u64 = 1 << 20;
const START: usize = 64 << 10;
/// Windows allows about 8000 open files; more copies than this are cut off.
const MOST_COPIES: usize = 200;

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

    // A few at a time: more would only make a disk with moving parts slower.
    let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(4).build() else { return vec![] };
    let mut found: Vec<Same> = pool.install(|| {
        groups
            .into_par_iter()
            .flat_map_iter(|(size, mut paths)| {
                paths.sort();
                paths.truncate(MOST_COPIES);
                same(paths, p).into_iter().map(move |paths| Same { size, paths })
            })
            .collect()
    });
    found.sort_by_key(|s| std::cmp::Reverse(s.size * (s.paths.len() as u64 - 1)));
    found
}

fn same(paths: Vec<String>, p: &Progress) -> Vec<Vec<String>> {
    let mut starts: HashMap<Vec<u8>, Vec<(String, File)>> = HashMap::new();
    let mut seen = HashSet::new();
    for path in paths {
        if p.stop.load(Relaxed) {
            return vec![];
        }
        let Ok(mut file) = File::open(long(&path)) else { continue };
        // A second name for the same file takes up no extra space.
        if identity(&file).is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let mut start = Vec::with_capacity(START);
        if file.by_ref().take(START as u64).read_to_end(&mut start).is_ok() {
            starts.entry(start).or_default().push((path, file));
        }
    }
    let mut waiting: Vec<_> = starts.into_values().filter(|g| g.len() > 1).collect();
    let mut found = vec![];
    // Reads a group side by side and splits it wherever the contents differ.
    while let Some(mut group) = waiting.pop() {
        loop {
            if p.stop.load(Relaxed) {
                return vec![];
            }
            let mut blocks: HashMap<Vec<u8>, Vec<(String, File)>> = HashMap::new();
            let mut read = 0;
            for (path, mut file) in group {
                let mut block = Vec::new();
                if file.by_ref().take(1 << 20).read_to_end(&mut block).is_err() {
                    continue;
                }
                read += block.len() as u64;
                blocks.entry(block).or_default().push((path, file));
            }
            p.bytes.fetch_add(read, Relaxed);
            if read == 0 {
                found.extend(blocks.into_values().filter(|g| g.len() > 1).map(|g| {
                    p.files.fetch_add(g.len() as u64, Relaxed);
                    g.into_iter().map(|(path, _)| path).collect()
                }));
                break;
            }
            let mut parts = blocks.into_values().filter(|g| g.len() > 1);
            let Some(next) = parts.next() else { break };
            waiting.extend(parts);
            group = next;
        }
    }
    found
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
}
