//! What a scan found: every folder, and what those are that are explained.

use crate::app::honest;
use crate::delete::Weight;
use crate::explain::{self, Item, Places};
use crate::page::{Block, type_of};
use crate::scan::{self, Node, SEP};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::HashMap;

pub struct Found {
    /// What was scanned: a drive or a folder.
    pub base: String,
    pub root: Node,
    pub items: Vec<Item>,
    /// What is too small to be an item.
    pub small: u64,
    /// The size and number of files of each type.
    pub types: Vec<(String, u64, u64)>,
}

impl Found {
    pub fn explain(&mut self) {
        let places = Places::of_this_pc(scan::drive_of(&self.base));
        let report = explain::sort(&self.root, &self.base, &places, &explain::load());
        (self.items, self.small) = (report.items, report.small_size);
    }

    /// Where a path is in the tree.
    pub fn node_of(&self, path: &str) -> Option<Vec<usize>> {
        let below = path.get(self.base.len()..)?;
        let mut at = &self.root;
        let mut node = vec![];
        for name in below.split(SEP).filter(|n| !n.is_empty()) {
            // Of two with this name, one deleted earlier, the last one counts.
            let i = at.kids.iter().rposition(|k| !k.gone && k.name == name)?;
            at = &at.kids[i];
            node.push(i);
        }
        Some(node)
    }

    /// The folders and files that an item is about, largest first, and what is
    /// in it when that is a single folder. Nothing for one that is gone.
    pub fn inside(&self, item: usize) -> Option<Value> {
        const MOST: usize = 500;
        let this = self.items.get(item)?;
        let mut parts: Vec<(Vec<usize>, &Node, &String)> = this
            .paths
            .iter()
            .take(MOST)
            .filter_map(|path| {
                let node = self.node_of(path)?;
                Some((node.clone(), follow(&self.root, &node)?, path))
            })
            .collect();
        // They come in the order of what is left of them without the parts that
        // have their own explanation, but all of it is shown here.
        parts.sort_by_key(|(_, k, _)| std::cmp::Reverse(k.size));
        let shown: Vec<Value> = parts
            .iter()
            .map(|(node, k, path)| {
                json!({ "node": node, "path": path, "name": k.name, "size": k.size, "files": k.files,
                        "file": k.is_file, "open": !k.kids.is_empty() })
            })
            .collect();
        let kids = match &parts[..] {
            [(_, only, _)] if this.paths.len() == 1 && !only.is_file => Some(kids(only)),
            _ => None,
        };
        Some(json!({ "item": item, "parts": shown, "more": this.paths.len() - shown.len(), "kids": kids }))
    }

    /// What the page needs to know.
    pub fn told(&self) -> Value {
        let types: Vec<Value> = self
            .types
            .iter()
            .take(60)
            .map(|(name, size, files)| json!({ "name": name, "size": size, "files": files }))
            .collect();
        json!({
            "base": self.base,
            // Asked again: a scan takes a while and the drive is in use.
            "drive": scan::drive(scan::drive_of(&self.base)),
            "whole": scan::whole(&self.base),
            "items": self.items,
            "small": self.small,
            "counted": self.root.size,
            "files": self.root.files,
            "types": types,
        })
    }

    /// Takes out what was deleted. `now` is what is left of it. Returns where
    /// that was in the tree, and the new size and number of files of every
    /// folder on the way there. Gives nothing if it was somewhere else.
    pub fn cut(&mut self, path: &str, was: &Weight, now: Weight) -> Option<Value> {
        let (path, base) = (path.to_lowercase(), self.base.to_lowercase());
        if !scan::within(&path, &base) {
            return None;
        }
        let parts = explain::split(&path[base.len()..]);
        let left = now.node.is_some();
        self.root.cut(&parts, (was.bytes, was.files), now.node);

        for (types, more) in [(&was.types, false), (&now.types, true)] {
            for (name, size, files) in types {
                match self.types.iter_mut().find(|t| t.0 == *name) {
                    Some(t) if more => (t.1, t.2) = (t.1 + size, t.2 + files),
                    Some(t) => (t.1, t.2) = (t.1.saturating_sub(*size), t.2.saturating_sub(*files)),
                    None if more => self.types.push((name.clone(), *size, *files)),
                    None => {}
                }
            }
        }
        self.types.retain(|t| t.2 > 0);
        self.types.sort_by_key(|t| std::cmp::Reverse(t.1));

        let (mut at, mut node, mut trail) = (&self.root, vec![], vec![]);
        trail.push([at.size, at.files]);
        for name in &parts {
            // Of two with this name, one deleted earlier, the last one counts.
            let Some(i) = at.kids.iter().rposition(|k| k.name.to_lowercase() == *name) else { break };
            at = &at.kids[i];
            node.push(i);
            trail.push([at.size, at.files]);
        }
        let how = match (node.len() == parts.len(), left) {
            (true, false) => "gone",
            (true, true) => "new",
            // Too small to be in the tree by name.
            _ => "less",
        };
        Some(json!({ "node": node, "how": how, "trail": trail }))
    }
}

pub fn follow<'a>(root: &'a Node, node: &[usize]) -> Option<&'a Node> {
    node.iter().try_fold(root, |at, i| at.kids.get(*i))
}

/// The contents of one folder, largest first, for the folder tree. Each has its
/// number with it, because those that were deleted are left out.
pub fn kids(node: &Node) -> Value {
    const MOST: usize = 500;
    let mut all: Vec<(usize, &Node)> = node.kids.iter().enumerate().filter(|(_, k)| !k.gone).collect();
    // After a deletion the sizes may be out of order.
    all.sort_by_key(|(_, k)| std::cmp::Reverse(k.size));
    all.truncate(MOST);
    let shown: Vec<Value> = all
        .iter()
        .map(|(at, k)| {
            json!({ "at": at, "name": k.name, "size": k.size, "files": k.files, "file": k.is_file,
                    "open": !k.kids.is_empty() })
        })
        .collect();
    let size: u64 = all.iter().map(|(_, k)| k.size).sum();
    let files: u64 = all.iter().map(|(_, k)| k.files).sum();
    json!({ "shown": shown, "rest": node.size - size, "rest_files": node.files - files })
}

/// The folder as nested blocks. Of what would be too small to see, only the
/// types are there.
pub fn map(node: &Node, smallest: u64) -> Block {
    block(node, 0, smallest.max(1), 0)
}

fn block(node: &Node, at: usize, smallest: u64, depth: usize) -> Block {
    const DEEPEST: usize = 100;
    let there = node.kids.iter().enumerate().filter(|(_, k)| !k.gone);
    let (mut large, small): (Vec<_>, Vec<_>) = there.partition(|(_, k)| k.size >= smallest && depth < DEEPEST);
    // After a deletion the sizes may be out of order.
    large.sort_by_key(|(_, k)| Reverse(k.size));
    let mut types = HashMap::new();
    small.iter().for_each(|(_, k)| add_types(k, &mut types));
    let mut rest: Vec<(String, u64)> = types.into_iter().collect();
    rest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rest.truncate(6);
    let kids = large.into_iter().map(|(i, k)| block(k, i, smallest, depth + 1)).collect();
    Block { at, name: honest(node.name.clone()), size: node.size, files: node.files, file: node.is_file, kids, rest }
}

fn add_types(node: &Node, types: &mut HashMap<String, u64>) {
    if node.is_file && !node.gone {
        *types.entry(type_of(&node.name)).or_default() += node.size;
    }
    node.kids.iter().for_each(|k| add_types(k, types));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_shows_what_is_in_it() {
        let leaf = |name: &str, size: u64| Node { name: name.into(), size, files: 1, is_file: true, ..Default::default() };
        let folder = |name: &str, kids: Vec<Node>| Node {
            name: name.into(),
            size: kids.iter().map(|k| k.size).sum(),
            files: kids.iter().map(|k| k.files).sum(),
            kids,
            ..Default::default()
        };
        const GB: u64 = 1 << 30;
        let games = folder(here!("Xbox Games", "Epic Games"), vec![folder("Farming", vec![leaf("a", GB)]), folder("Racing", vec![leaf("b", 3 * GB)])]);
        let photos = folder("Photos", vec![leaf("one.tif", GB), leaf("two.tif", 2 * GB)]);
        let root = folder("", vec![games, photos]);
        let mut found = Found { base: here!("C:", "").into(), root, items: vec![], small: 0, types: vec![] };
        found.explain();
        let at = |name: &str| found.items.iter().position(|i| i.name == name).unwrap_or_else(|| panic!("no {name}"));

        let told = found.inside(at(here!("Xbox games", "Epic games"))).unwrap();
        let names = |list: &Value| -> Vec<(String, u64)> {
            list.as_array().unwrap().iter().map(|k| (k["name"].as_str().unwrap().to_string(), k["size"].as_u64().unwrap() / GB)).collect()
        };
        assert_eq!(names(&told["parts"]), [("Racing".to_string(), 3), ("Farming".to_string(), 1)]);
        assert_eq!(told["parts"][0]["node"], json!([0, 1]));
        assert!(told["kids"].is_null());

        let told = found.inside(at("Photos")).unwrap();
        assert_eq!(names(&told["kids"]["shown"]), [("two.tif".to_string(), 2), ("one.tif".to_string(), 1)]);
        assert_eq!(told["parts"][0]["node"], json!([1]));
        let games = at(here!("Xbox games", "Epic games"));
        found.items[games].paths.reverse();
        let told = found.inside(games).unwrap();
        assert_eq!(names(&told["parts"]), [("Racing".to_string(), 3), ("Farming".to_string(), 1)], "by the size that is shown");
        assert_eq!((&told["parts"][0]["node"], &told["parts"][0]["path"]), (&json!([0, 1]), &json!(here!(r"C:\Xbox Games\Racing", "/Epic Games/Racing"))));
        assert!(found.inside(99).is_none());
        assert_eq!(found.node_of(here!(r"C:\Photos\three.tif", "/Photos/three.tif")), None);
    }
}
