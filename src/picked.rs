//! What somebody picked to delete: whether it may be, how much it holds, and
//! what became of it. Each system has its own way of deleting. See `delete`.

use crate::delete::{plain, why};
use crate::explain::Explanation;
use crate::index::Index;
use crate::scan::{self, Node, Progress, SEP, within};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Something that may be deleted.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The path as a scan or search found it.
    pub asked: String,
    /// The real one, with any links on the way to it followed.
    pub path: PathBuf,
    /// Only what is in it: programs expect to find the folder itself.
    pub contents: bool,
    /// What to know before deleting it.
    pub note: String,
    pub how: String,
}

/// Why something was left where it was.
pub enum Why {
    InUse,
    Denied,
    Other,
    /// It is gone, or what is still in it has been counted.
    Nothing,
}

#[derive(Default, Debug)]
pub struct Tally {
    pub in_use: AtomicU64,
    /// Needs an administrator, or belongs to somebody else.
    pub denied: AtomicU64,
    pub other: AtomicU64,
    /// Can't be put in the Recycle Bin: too large, or on a drive without one.
    pub no_bin: AtomicU64,
}

impl Tally {
    pub fn count(&self, which: fn(&Self) -> &AtomicU64) -> u64 {
        which(self).load(Relaxed)
    }

    /// Counts something that was left, by what stopped it.
    pub fn left(&self, problem: &io::Error) {
        let which = match why(problem) {
            Why::InUse => &self.in_use,
            Why::Denied => &self.denied,
            Why::Other => &self.other,
            Why::Nothing => return,
        };
        which.fetch_add(1, Relaxed);
    }
}

/// Checks one after the other and gives those that are left, or the first
/// problem.
pub fn together(paths: &[String], mut check: impl FnMut(&str) -> Result<Target, String>) -> Result<Vec<Target>, String> {
    let mut targets: Vec<Target> = vec![];
    for path in paths {
        let target = check(path).map_err(|problem| match paths.len() {
            1 => problem,
            _ => format!("{}: {problem}", path.rsplit(SEP).next().unwrap_or(path)),
        })?;
        targets.push(target);
    }
    // Something in a folder that goes as well needs no turn of its own.
    targets.sort_by_key(|t| plain(&t.path).to_lowercase());
    let lower = |t: &Target| plain(&t.path).to_lowercase();
    let mut kept: Vec<Target> = vec![];
    for target in targets {
        if !kept.iter().any(|k| within(&lower(&target), &lower(k))) {
            kept.push(target);
        }
    }
    Ok(kept)
}

pub fn named(e: &Explanation, path: &[String]) -> String {
    e.name.replace("{folder}", path.last().map_or("", |name| crate::explain::called(name)))
}

/// How much something holds.
#[derive(Default)]
pub struct Weight {
    pub bytes: u64,
    pub files: u64,
    pub types: Vec<(String, u64, u64)>,
    /// None when it isn't there.
    pub node: Option<Node>,
}

pub fn weigh(path: &Path, p: &Progress) -> Weight {
    let Ok(meta) = fs::symlink_metadata(path) else { return Weight::default() };
    if meta.file_type().is_symlink() {
        return Weight { node: Some(Node { is_file: !meta.is_dir(), ..Default::default() }), ..Default::default() };
    }
    if meta.is_dir() {
        *p.index.lock().unwrap() = Index::new(&plain(path), false);
        scan::walk_into(vec![(path.into(), 0)], p);
        let mut index = std::mem::take(&mut *p.index.lock().unwrap());
        index.settle(1, &p.stop);
        let node = index.tree();
        return Weight { bytes: node.size, files: node.files, types: index.types(), node: Some(node) };
    }
    let bytes = scan::on_disk(path, &meta);
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ending = name.rfind('.').filter(|at| *at > 0).map_or("", |at| &name[at + 1..]).to_string();
    let node = Node { size: bytes, files: 1, is_file: true, ..Default::default() };
    Weight { bytes, files: 1, types: vec![(ending, bytes, 1)], node: Some(node) }
}
