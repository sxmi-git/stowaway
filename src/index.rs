//! Every name on a drive, kept in memory so that searching it is instant.
//!
//! Names sit one after another in two long strings, as they are and in lower
//! case. A folder always comes before what is in it.

use crate::scan::{self, Progress};
use crate::watch::Watch;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::sync::{Arc, Mutex};

pub const FOLDER: u8 = 1;
const GONE: u8 = 2;

pub struct New<'a> {
    pub name: &'a str,
    pub size: u64,
    /// Seconds since 1970.
    pub time: u32,
    pub folder: bool,
}

#[derive(Default)]
pub struct Index {
    /// `C:` or a folder. The first entry stands for it.
    pub base: String,
    pub watch: Option<Arc<Watch>>,
    names: String,
    lower: String,
    /// Where each name ends in the two strings.
    name_ends: Vec<usize>,
    lower_ends: Vec<usize>,
    parent: Vec<u32>,
    size: Vec<u64>,
    time: Vec<u32>,
    kind: Vec<u8>,
}

/// Windows counts tenths of a microsecond from 1601.
pub fn seconds(filetime: u64) -> u32 {
    (filetime / 10_000_000).saturating_sub(11_644_473_600).min(u32::MAX as u64) as u32
}

impl Index {
    pub fn new(base: &str) -> Index {
        let mut index = Index { base: base.to_string(), ..Default::default() };
        index.add(0, &[New { name: base, size: 0, time: 0, folder: true }]);
        index
    }

    pub fn len(&self) -> usize {
        self.parent.len()
    }

    /// Adds what is in one folder and returns the number of the first entry.
    pub fn add(&mut self, parent: u32, entries: &[New]) -> u32 {
        let first = self.len() as u32;
        for e in entries {
            self.names.push_str(e.name);
            self.name_ends.push(self.names.len());
            if e.name.is_ascii() {
                self.lower.push_str(e.name);
                let start = self.lower.len() - e.name.len();
                self.lower[start..].make_ascii_lowercase();
            } else {
                self.lower.push_str(&e.name.to_lowercase());
            }
            self.lower_ends.push(self.lower.len());
            self.parent.push(parent);
            self.size.push(e.size);
            self.time.push(e.time);
            self.kind.push(if e.folder { FOLDER } else { 0 });
        }
        first
    }

    /// Adds sizes to the folders around them, from this entry on.
    pub fn add_up(&mut self, from: usize) {
        for i in (from.max(1)..self.len()).rev() {
            self.size[self.parent[i] as usize] += self.size[i];
        }
    }

    fn part<'a>(text: &'a str, ends: &[usize], i: usize) -> &'a str {
        &text[if i == 0 { 0 } else { ends[i - 1] }..ends[i]]
    }
    pub fn name(&self, i: usize) -> &str {
        Self::part(&self.names, &self.name_ends, i)
    }
    pub fn lower(&self, i: usize) -> &str {
        Self::part(&self.lower, &self.lower_ends, i)
    }
    pub fn size(&self, i: usize) -> u64 {
        self.size[i]
    }
    pub fn time(&self, i: usize) -> u32 {
        self.time[i]
    }
    pub fn folder(&self, i: usize) -> bool {
        self.kind[i] & FOLDER != 0
    }
    pub fn gone(&self, i: usize) -> bool {
        self.kind[i] & GONE != 0
    }

    fn joined<'a>(&'a self, i: usize, name: impl Fn(usize) -> &'a str) -> String {
        let mut parts = vec![];
        let mut at = i;
        while at != 0 {
            parts.push(name(at));
            at = self.parent[at] as usize;
        }
        parts.push(name(0));
        parts.reverse();
        parts.join("\\")
    }
    pub fn path(&self, i: usize) -> String {
        self.joined(i, |i| self.name(i))
    }
    pub fn lower_path(&self, i: usize) -> String {
        self.joined(i, |i| self.lower(i))
    }
    /// The folder something is in.
    pub fn place(&self, i: usize) -> String {
        self.path(self.parent[i] as usize)
    }

    fn resize(&mut self, i: usize, size: u64) {
        let old = std::mem::replace(&mut self.size[i], size);
        let mut at = i;
        while at != 0 {
            at = self.parent[at] as usize;
            self.size[at] = (self.size[at] + size).saturating_sub(old);
        }
    }

    /// Looks up many paths at once, in one pass over everything.
    fn numbers(&self, wanted: &HashSet<String>) -> HashMap<String, usize> {
        let mut steps: HashSet<&str> = HashSet::new();
        for path in wanted {
            steps.insert(path);
            steps.extend(path.match_indices('\\').map(|(at, _)| &path[..at]));
        }
        let base = self.lower(0).to_string();
        let mut open: HashMap<u32, String> = HashMap::from([(0, base.clone())]);
        let mut found = HashMap::from([(base, 0)]);
        for i in 1..self.len() {
            if self.gone(i) {
                continue;
            }
            let Some(around) = open.get(&self.parent[i]) else { continue };
            let path = format!("{around}\\{}", self.lower(i));
            if steps.contains(path.as_str()) {
                if self.folder(i) {
                    open.insert(i as u32, path.clone());
                }
                found.insert(path, i);
            }
        }
        found
    }

    /// Brings the index up to date with what Windows said has changed since.
    /// Returns false if it missed some of that.
    pub fn catch_up(&mut self) -> bool {
        let Some(watch) = self.watch.clone() else { return true };
        let mut paths: Vec<String> = watch.take().into_iter().collect();
        if !paths.is_empty() {
            paths.sort_unstable();
            self.refresh(&paths);
        }
        !watch.missed()
    }

    /// Looks at these paths again. They must be sorted.
    fn refresh(&mut self, paths: &[String]) {
        let mut known = self.numbers(&paths.iter().map(|p| p.to_lowercase()).collect());
        let mut fresh: Option<String> = None;
        let mut lost = false;
        for path in paths {
            let lower = path.to_lowercase();
            // Already read along with the new folder it is in.
            if fresh.as_ref().is_some_and(|f| lower.starts_with(f.as_str())) {
                continue;
            }
            let mut number = known.get(&lower).copied().filter(|i| !self.gone(*i));
            let real = scan::long(path);
            let meta = match fs::symlink_metadata(&real) {
                Ok(meta) if !meta.file_type().is_symlink() => Some(meta),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => continue,
                _ => None,
            };
            if let Some(i) = number
                && i != 0
                && meta.as_ref().is_none_or(|m| m.is_dir() != self.folder(i))
            {
                self.resize(i, 0);
                self.kind[i] |= GONE;
                lost |= self.folder(i);
                let within = format!("{lower}\\");
                known.retain(|path, _| *path != lower && !path.starts_with(&within));
                number = None;
            }
            let Some(meta) = meta else { continue };
            let time = seconds(meta.last_write_time());
            let size = if meta.is_dir() {
                0
            } else {
                scan::on_disk(&real, meta.file_size(), meta.file_attributes())
            };
            if let Some(i) = number {
                self.time[i] = time;
                if !meta.is_dir() {
                    self.resize(i, size);
                }
                continue;
            }
            let Some((around, _)) = lower.rsplit_once('\\') else { continue };
            let Some(parent) = known.get(around).copied() else { continue };
            let name = path.rsplit('\\').next().unwrap_or_default();
            let i = self.add(parent as u32, &[New { name, size: 0, time, folder: meta.is_dir() }]);
            let i = i as usize;
            known.insert(lower.clone(), i);
            let size = if meta.is_dir() {
                let p = Progress { index: Mutex::new(std::mem::take(self)), ..Default::default() };
                scan::walk_into(&real, i as u32, &p);
                *self = p.index.into_inner().unwrap();
                self.add_up(i + 1);
                fresh = Some(lower + "\\");
                std::mem::take(&mut self.size[i])
            } else {
                size
            };
            self.resize(i, size);
        }
        if lost {
            for i in 1..self.len() {
                if self.gone(self.parent[i] as usize) {
                    self.kind[i] |= GONE;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(index: &Index) -> Vec<String> {
        let mut all: Vec<_> = (1..index.len())
            .filter(|i| !index.gone(*i))
            .map(|i| format!("{} {}", index.path(i)[index.base.len() + 1..].replace('\\', "/"), index.size(i)))
            .collect();
        all.sort();
        all
    }

    #[test]
    fn follows_changes() {
        let dir = std::env::temp_dir().join("stowaway-index-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Old/deep")).unwrap();
        fs::write(dir.join("Old/deep/a.txt"), "12345").unwrap();
        fs::write(dir.join("É.txt"), "1").unwrap();
        let base = dir.to_str().unwrap().replace('/', "\\");
        let p = Progress::default();
        scan::scan(&base, &p);
        let mut index = p.index.into_inner().unwrap();
        assert_eq!(names(&index), ["Old 5", "Old/deep 5", "Old/deep/a.txt 5", "É.txt 1"]);

        fs::remove_dir_all(dir.join("Old")).unwrap();
        fs::create_dir_all(dir.join("New/in")).unwrap();
        fs::write(dir.join("New/in/b.txt"), "123").unwrap();
        fs::write(dir.join("É.txt"), "1234").unwrap();
        let mut changed: Vec<String> =
            ["Old", "Old\\deep\\a.txt", "New", "New\\in", "New\\in\\b.txt", "É.txt"]
                .iter()
                .map(|p| format!("{base}\\{p}"))
                .collect();
        changed.sort();
        index.refresh(&changed);
        assert_eq!(names(&index), ["New 3", "New/in 3", "New/in/b.txt 3", "É.txt 4"]);
        assert_eq!(index.size(0), 7);
        // Being told twice changes nothing.
        index.refresh(&changed);
        assert_eq!(names(&index), ["New 3", "New/in 3", "New/in/b.txt 3", "É.txt 4"]);
        assert_eq!(index.size(0), 7);
        fs::remove_dir_all(&dir).unwrap();
    }
}
