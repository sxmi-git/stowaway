//! Remembers how big folders were, to show what has grown since.
//!
//! Kept on this computer only, in the program's own folder: the names and sizes of
//! folders of 10 MB and up, once a day at most.

use crate::scan::{Node, SEP, is_private};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const SMALLEST: u64 = 10 << 20;
/// Changes below this are the PC going about its business.
const WORTH_SAYING: i64 = 50 << 20;
const DEEPEST: usize = 12;
const KEPT: usize = 12;
const BETWEEN: u64 = 12 * 3600;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    time: u64,
    folders: BTreeMap<String, u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub was: u64,
    pub now: u64,
}

fn note(node: &Node, path: &str, depth: usize, out: &mut BTreeMap<String, u64>) {
    out.insert(path.to_string(), node.size);
    if is_private(path) {
        return;
    }
    for kid in &node.kids {
        // Largest first, so the rest are smaller still.
        if kid.size < SMALLEST {
            break;
        }
        if depth < DEEPEST {
            note(kid, &format!("{path}{SEP}{}", kid.name), depth + 1, out);
        }
    }
}

/// `what` names the kind of scan, because one made as administrator sees more
/// and must not be compared with one that wasn't.
fn files(folder: &Path, what: &str) -> Vec<(u64, std::path::PathBuf)> {
    let mut all: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let time = name.strip_prefix(what)?.strip_prefix(' ')?.strip_suffix(".json")?;
            Some((time.parse().ok()?, f.path()))
        })
        .collect();
    all.sort();
    all
}

/// Deletes what was kept of one kind of scan.
#[cfg(windows)]
pub fn forget(folder: &Path, kind: &str) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") && name.get(1..).is_some_and(|rest| rest.starts_with(kind)) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Compares a finished scan with the last one kept, then keeps this one.
/// Gives the time of the earlier scan and what changed.
pub fn compare(folder: &Path, what: &str, base: &str, root: &Node, now: u64) -> Option<(u64, Vec<Change>)> {
    let mut folders = BTreeMap::new();
    note(root, base, 0, &mut folders);
    let kept = files(folder, what);
    let before: Option<Snapshot> = kept
        .last()
        .and_then(|(_, path)| crate::guard::read(path, 64 << 20).ok())
        .and_then(|text| serde_json::from_slice(&text).ok());
    let result = before.as_ref().map(|b| (b.time, changes(base, &b.folders, &folders)));

    let last = before.map_or(0, |b| b.time);
    if now.saturating_sub(last) >= BETWEEN && fs::create_dir_all(folder).is_ok() {
        let text = serde_json::to_vec(&Snapshot { time: now, folders }).unwrap_or_default();
        if fs::write(folder.join(format!("{what} {now}.json")), text).is_ok() {
            let many = (kept.len() + 1).saturating_sub(KEPT);
            for (_, path) in kept.iter().take(many) {
                let _ = fs::remove_file(path);
            }
        }
    }
    result
}

fn changes(base: &str, old: &BTreeMap<String, u64>, new: &BTreeMap<String, u64>) -> Vec<Change> {
    let mut inside: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for path in old.keys().chain(new.keys()) {
        if let Some((around, _)) = path.rsplit_once(SEP) {
            inside.entry(around).or_default().insert(path);
        }
    }
    let mut out = vec![];
    look(base, old, new, &inside, &mut out);
    out.sort_by_key(|c| std::cmp::Reverse(c.now.abs_diff(c.was)));
    out.truncate(200);
    out
}

/// Names the deepest folder that accounts for a change, not all those around it.
fn look(
    path: &str,
    old: &BTreeMap<String, u64>,
    new: &BTreeMap<String, u64>,
    inside: &BTreeMap<&str, BTreeSet<&str>>,
    out: &mut Vec<Change>,
) -> i64 {
    let size = |all: &BTreeMap<String, u64>| all.get(path).copied().unwrap_or(0);
    let (was, now) = (size(old), size(new));
    let whole = now as i64 - was as i64;
    let mut told = 0;
    // A folder that is new or gone is one thing, whatever was in it.
    if was != 0 && now != 0 {
        for kid in inside.get(path).into_iter().flatten() {
            told += look(kid, old, new, inside, out);
        }
    }
    if (whole - told).abs() < WORTH_SAYING {
        return told;
    }
    out.push(Change { path: path.to_string(), was, now });
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, own: u64, mut kids: Vec<Node>) -> Node {
        kids.sort_by_key(|k| std::cmp::Reverse(k.size));
        let size = own * (1 << 20) + kids.iter().map(|k| k.size).sum::<u64>();
        Node { name: name.into(), size, files: 1, is_file: false, gone: false, kids }
    }

    #[test]
    fn says_what_grew_and_where() {
        let place = std::env::temp_dir().join("stowaway-history-test");
        let _ = fs::remove_dir_all(&place);
        let before = folder("", 0, vec![
            folder("Users", 5, vec![folder("Videos", 100, vec![]), folder("Old", 700, vec![folder("in", 600, vec![])])]),
            folder("Windows", 900, vec![]),
        ]);
        let after = folder("", 0, vec![
            folder("Users", 5, vec![folder("Videos", 400, vec![]), folder("New", 80, vec![])]),
            folder("Windows", 910, vec![]),
        ]);
        assert!(compare(&place, "C", "C:", &before, 1_000_000).is_none());
        let (time, found) = compare(&place, "C", "C:", &after, 1_000_100).unwrap();
        assert_eq!(time, 1_000_000);
        let short: Vec<_> = found.iter().map(|c| (c.path.as_str(), c.was >> 20, c.now >> 20)).collect();
        let path = |name: &str| format!("C:{SEP}Users{SEP}{name}");
        assert_eq!(short, [(path("Old").as_str(), 1300, 0), (path("Videos").as_str(), 100, 400), (path("New").as_str(), 0, 80)]);
        // Too soon to keep another, and other kinds of scan are apart.
        assert_eq!(files(&place, "C").len(), 1);
        assert!(compare(&place, "C admin", "C:", &after, 1_000_100).is_none());
        for day in 1..20 {
            compare(&place, "C", "C:", &after, 1_000_000 + day * 86_400);
        }
        assert_eq!(files(&place, "C").len(), KEPT);
        assert_eq!(files(&place, "C admin").len(), 1);
        fs::remove_dir_all(&place).unwrap();
    }
}
