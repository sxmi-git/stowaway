//! Matches what the scan found against the files in `explanations/`.
//!
//! Every byte ends up in exactly one item: a folder that has its own
//! explanation is taken out of the size of the folder around it.

use crate::scan::{Node, SEP, drive_of};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

include!(concat!(env!("OUT_DIR"), "/explanations.rs"));

/// Anything smaller goes into the "smaller things" total. Small drives and
/// folders get a lower limit, so that there is still something to read.
fn small(total: u64) -> u64 {
    (total / 200).clamp(1 << 20, 100 << 20)
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Safe,
    Yours,
    Keep,
    Unknown,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Explanation {
    /// `{folder}` is replaced by the name of the matching folder.
    pub name: String,
    pub verdict: Verdict,
    pub paths: Vec<String>,
    /// List every matching folder by itself, not as one total.
    #[serde(default)]
    pub each: bool,
    /// With `each`: the name of one item for all of them together, which opens
    /// to show each. Only a scan of the very folder they are in splits it.
    #[serde(default)]
    pub group: String,
    pub what: String,
    pub if_deleted: String,
    #[serde(default)]
    pub how: String,
    /// One of the pictures in `page/icons.rs`.
    pub icon: String,
    /// Which of Stowaway's own tools deals with this.
    #[serde(default)]
    pub tool: Option<Tool>,
    /// Set to true where shrinking the files in place is pointless or unwise.
    #[serde(default)]
    pub no_compress: bool,
    /// Set to true for things of the person's own that can simply be deleted.
    /// What is safe always can.
    #[serde(default)]
    pub delete: bool,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    RecycleBin,
    PageFile,
    Hibernation,
}

pub fn load() -> Vec<Explanation> {
    EXPLANATIONS
        .iter()
        .map(|(file, text)| toml::from_str(text).unwrap_or_else(|e| panic!("{file}: {e}")))
        .collect()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub name: String,
    pub verdict: Verdict,
    pub size: u64,
    pub files: u64,
    /// Largest first.
    pub paths: Vec<String>,
    pub what: String,
    pub if_deleted: String,
    pub how: String,
    /// Filled in for unknown folders: the path with the user's name removed.
    pub pattern: String,
    pub tool: Option<Tool>,
    pub compress: bool,
    pub delete: bool,
    pub icon: String,
    /// It was deleted, and is only still shown.
    #[serde(default)]
    pub gone: bool,
    /// Those of its paths that were deleted.
    #[serde(default)]
    pub lost: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Report {
    pub items: Vec<Item>,
    pub small_size: u64,
    pub counted: u64,
}

/// Where `{home}` and the other placeholders are on this PC.
pub struct Places(Vec<(&'static str, Option<String>)>);

impl Places {
    #[cfg(windows)]
    pub fn of_this_pc(drive: &str) -> Self {
        use windows_sys::Win32::UI::Shell::*;
        // From Windows itself, because anybody can change an environment variable.
        let at = |folder| crate::guard::known(&folder);
        Self(vec![
            ("{local}", at(FOLDERID_LocalAppData)),
            ("{roaming}", at(FOLDERID_RoamingAppData)),
            ("{home}", at(FOLDERID_Profile)),
            ("{programdata}", at(FOLDERID_ProgramData)),
            ("{programs86}", at(FOLDERID_ProgramFilesX86)),
            ("{programs}", at(FOLDERID_ProgramFiles)),
            ("{windows}", Some(crate::system::windows_folder())),
            ("{drive}", Some(drive.to_string())),
        ])
    }

    #[cfg(target_os = "macos")]
    pub fn of_this_pc(drive: &str) -> Self {
        Self::of(&crate::guard::home(), drive)
    }

    #[cfg(target_os = "macos")]
    fn of(home: &str, drive: &str) -> Self {
        Self(vec![
            ("{support}", Some(format!("{home}/Library/Application Support"))),
            ("{caches}", Some(format!("{home}/Library/Caches"))),
            ("{library}", Some(format!("{home}/Library"))),
            ("{home}", Some(home.to_string())),
            ("{drive}", Some(drive.to_string())),
        ])
    }

    #[cfg(all(test, target_os = "macos"))]
    pub fn made_up() -> Self {
        Self::of("/Users/sam", "")
    }

    #[cfg(all(test, windows))]
    pub fn made_up() -> Self {
        Self(vec![
            ("{local}", Some(r"C:\Users\sam\AppData\Local".into())),
            ("{roaming}", Some(r"C:\Users\sam\AppData\Roaming".into())),
            ("{home}", Some(r"C:\Users\sam".into())),
            ("{programdata}", Some(r"C:\ProgramData".into())),
            ("{programs86}", Some(r"C:\Program Files (x86)".into())),
            ("{programs}", Some(r"C:\Program Files".into())),
            ("{windows}", Some(r"C:\Windows".into())),
            ("{drive}", Some("C:".into())),
        ])
    }

    /// The pattern as lowercase path parts below the drive, or None when it
    /// is about a different drive.
    fn resolve(&self, pattern: &str, drive: &str) -> Option<Vec<String>> {
        let mut path = pattern.replace('/', std::path::MAIN_SEPARATOR_STR);
        for (key, value) in &self.0 {
            if path.starts_with(key) {
                path = path.replacen(key, value.as_ref()?, 1);
            }
        }
        if !path.starts_with("**") {
            let start = path.get(..drive.len())?;
            if !start.eq_ignore_ascii_case(drive) {
                return None;
            }
            path = path[drive.len()..].to_string();
        }
        Some(split(&path))
    }

    /// The opposite: a real path with the personal part taken out.
    pub fn generalise(&self, path: &str) -> String {
        for (key, value) in &self.0 {
            let Some(value) = value else { continue };
            let Some(start) = path.get(..value.len()) else { continue };
            let rest = &path[value.len()..];
            if start.eq_ignore_ascii_case(value) && (rest.is_empty() || rest.starts_with(SEP)) {
                return format!("{key}{rest}").replace(SEP, "/");
            }
        }
        path.replace(SEP, "/")
    }
}

/// What the thing in a folder is called: Finder doesn't show how apps end.
pub fn called(name: &str) -> &str {
    name.strip_suffix(".app").unwrap_or(name)
}

/// Every pattern that is about this drive, the most exact first.
fn rules(explanations: &[Explanation], places: &Places, drive: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    for (i, e) in explanations.iter().enumerate() {
        for pattern in &e.paths {
            if let Some(mut parts) = places.resolve(pattern, drive) {
                let anywhere = parts.first().is_some_and(|p| p == "**");
                if anywhere {
                    parts.remove(0);
                }
                rules.push(Rule { parts, anywhere, explanation: i });
            }
        }
    }
    rules.sort_by_key(Rule::vagueness);
    rules
}

/// Looks up single places on a drive.
pub struct Guide {
    explanations: Vec<Explanation>,
    rules: Vec<Rule>,
}

impl Guide {
    pub fn new(drive: &str, places: &Places) -> Self {
        let explanations = load();
        let rules = rules(&explanations, places, drive);
        Self { explanations, rules }
    }

    /// The closest explanation of a path below the drive, in lower case, and
    /// how many of its parts that is about: fewer than all of them when it is
    /// only about a folder around it.
    pub fn about(&self, path: &[String], is_file: bool) -> Option<(&Explanation, usize)> {
        (1..=path.len()).rev().find_map(|n| {
            let rule = self.rules.iter().find(|r| r.matches(&path[..n], is_file && n == path.len()))?;
            Some((&self.explanations[rule.explanation], n))
        })
    }

    /// Something in this folder that is best left alone.
    pub fn best_left(&self, folder: &std::path::Path, path: &[String]) -> Option<&Explanation> {
        self.rules
            .iter()
            .filter(|r| self.explanations[r.explanation].verdict == Verdict::Keep)
            .filter(|r| !r.anywhere && r.parts.len() > path.len())
            .find(|r| r.parts.iter().zip(path).all(|(pattern, name)| glob(pattern, name)) && there(folder, &r.parts[path.len()..]))
            .map(|r| &self.explanations[r.explanation])
    }
}

/// Whether a folder has something in it that fits the pattern.
fn there(folder: &std::path::Path, parts: &[String]) -> bool {
    let Some((first, rest)) = parts.split_first() else { return folder.symlink_metadata().is_ok() };
    if !first.contains('*') {
        return there(&folder.join(first), rest);
    }
    folder.read_dir().is_ok_and(|names| {
        names.flatten().any(|e| {
            glob(first, &e.file_name().to_string_lossy().to_lowercase()) && there(&e.path(), rest)
        })
    })
}

pub fn split(path: &str) -> Vec<String> {
    path.split(SEP).filter(|s| !s.is_empty()).map(str::to_lowercase).collect()
}

/// `*` stands for any run of characters inside one folder name.
fn glob(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((before, after)) => {
            name.starts_with(before)
                && (before.len()..=name.len())
                    .filter(|i| name.is_char_boundary(*i))
                    .any(|i| glob(after, &name[i..]))
        }
    }
}

struct Rule {
    parts: Vec<String>,
    anywhere: bool,
    explanation: usize,
}

impl Rule {
    /// The most exact rule wins when two describe the same folder.
    fn vagueness(&self) -> impl Ord + use<> {
        let stars = self.parts.iter().filter(|p| p.contains('*')).count();
        let letters: usize = self.parts.iter().map(String::len).sum();
        (self.anywhere, stars, std::cmp::Reverse(letters))
    }

    fn matches(&self, path: &[String], is_file: bool) -> bool {
        if self.anywhere {
            !is_file && !path.iter().any(|name| of_a_program(name)) && self.ends(path)
        } else {
            path.len() == self.parts.len() && self.fits(path)
        }
    }

    /// Whether the last folders of the path are what this is about.
    fn ends(&self, path: &[String]) -> bool {
        path.len() >= self.parts.len() && self.fits(&path[path.len() - self.parts.len()..])
    }

    fn fits(&self, path: &[String]) -> bool {
        self.parts.iter().zip(path).all(|(pattern, name)| glob(pattern, name))
    }
}

/// Programs keep folders such as node_modules inside themselves. Those belong
/// to the program, so "**" stays out of there.
fn of_a_program(name: &str) -> bool {
    #[cfg(windows)]
    const PLACES: [&str; 5] = ["windows", "program files", "program files (x86)", "programdata", "appdata"];
    #[cfg(target_os = "macos")]
    const PLACES: [&str; 5] = ["system", "library", "applications", "usr", "private"];
    name.starts_with('.') || name.ends_with(".app") || PLACES.contains(&name)
}

struct Sorter<'a> {
    explanations: &'a [Explanation],
    rules: Vec<Rule>,
    drive: &'a str,
    small: u64,
    total: u64,
    /// How many folders deep the scan started: 0 for a whole drive.
    depth: usize,
    /// The explanation of the place the scan started in, if it has one.
    around: Option<usize>,
    places: &'a Places,
    items: Vec<Item>,
    /// Explanation number to its item, for those shown as one total.
    totals: HashMap<usize, usize>,
    /// Sizes of an item's paths, to put the largest first.
    path_sizes: Vec<Vec<(u64, String)>>,
    containers: Vec<Vec<String>>,
    /// From this many folders deep on, nobody asks what is in the rest.
    deep: usize,
}

/// What is left of a folder once the explained parts are taken out.
struct Rest<'a> {
    node: &'a Node,
    size: u64,
    files: u64,
    kids: Vec<Rest<'a>>,
}

/// `base` is what was scanned: a drive or a folder on it.
pub fn sort(root: &Node, base: &str, places: &Places, explanations: &[Explanation]) -> Report {
    Sorter::new(root, base, places, explanations).report(root, base)
}

/// The drive and the folders below it.
fn parts(base: &str) -> (&str, &str) {
    base.trim_end_matches(SEP).split_at(drive_of(base).len())
}

impl<'a> Sorter<'a> {
    fn new(root: &Node, base: &'a str, places: &'a Places, explanations: &'a [Explanation]) -> Self {
        let (drive, below) = parts(base);
        let path = split(below);
        let rules = rules(explanations, places, drive);

        // Folders that only hold other folders: name what is inside them instead.
        #[cfg(windows)]
        const HOLD_OTHERS: [&str; 10] = ["{drive}", "{drive}/Users", "{home}", "{home}/AppData", "{local}",
            "{home}/AppData/LocalLow", "{roaming}", "{programdata}", "{local}/Microsoft",
            "{programdata}/Microsoft"];
        #[cfg(target_os = "macos")]
        const HOLD_OTHERS: [&str; 13] = ["{drive}", "{drive}/Users", "{drive}/Library", "{drive}/Library/Application Support",
            "{drive}/private", "{drive}/private/var", "{drive}/System/Volumes", "{home}", "{library}", "{support}", "{caches}",
            "{library}/Containers", "{library}/Group Containers"];
        let mut containers: Vec<_> = HOLD_OTHERS
            .iter()
            .filter_map(|p| places.resolve(p, drive))
            .collect();
        containers.push(path.clone());

        let around = (1..=path.len()).rev().find_map(|n| {
            rules.iter().find(|r| r.matches(&path[..n], false)).map(|r| r.explanation)
        });

        let deep = containers.iter().map(Vec::len).max().unwrap_or(0) + 2;
        Self {
            deep,
            explanations,
            rules,
            drive,
            small: small(root.size),
            total: root.size,
            depth: path.len(),
            around,
            places,
            items: vec![],
            totals: HashMap::new(),
            path_sizes: vec![],
            containers,
        }
    }

    fn report(mut self, root: &Node, base: &str) -> Report {
        let below = parts(base).1;
        let mut path = split(below);
        let mut real: Vec<&str> = below.split(SEP).filter(|s| !s.is_empty()).collect();
        // Those that can still fit something in here, going by the start.
        let near: Vec<usize> = (0..self.rules.len())
            .filter(|r| {
                let rule = &self.rules[*r];
                !rule.anywhere && rule.parts.len() > path.len() && rule.fits(&path)
            })
            .collect();
        let closed = path.iter().any(|name| of_a_program(name));
        let rest = self.explain(root, &mut path, &mut real, &near, closed);
        self.name_the_rest(&rest, &mut real);

        let Sorter { mut items, path_sizes, .. } = self;
        for (item, mut paths) in items.iter_mut().zip(path_sizes) {
            paths.sort_by_key(|p| std::cmp::Reverse(p.0));
            item.paths = paths.into_iter().map(|p| p.1).collect();
        }
        let limit = small(root.size);
        items.retain(|i| i.size >= limit);
        items.sort_by_key(|i| std::cmp::Reverse(i.size));
        let shown: u64 = items.iter().map(|i| i.size).sum();
        Report { small_size: root.size - shown, counted: root.size, items }
    }

    /// `near` are the rules that fit the path so far and go on from here.
    /// `closed` means that no rule for just anywhere counts here.
    fn explain<'n>(
        &mut self,
        node: &'n Node,
        path: &mut Vec<String>,
        real: &mut Vec<&'n str>,
        near: &[usize],
        closed: bool,
    ) -> Rest<'n> {
        let mut rest = Rest { node, size: node.size, files: node.files, kids: vec![] };
        let keep = path.len() < self.deep;
        let mut nearer = vec![];
        for kid in node.kids.iter().filter(|k| !k.gone) {
            nearer.clear();
            // Most things are files that no rule can be about.
            let mut left = None;
            if !near.is_empty() || !(closed || kid.is_file) {
                let name = kid.name.to_lowercase();
                let at = path.len();
                nearer.extend(near.iter().copied().filter(|r| {
                    self.rules[*r].parts.get(at).is_some_and(|part| glob(part, &name))
                }));
                let closed = closed || of_a_program(&name);
                if !nearer.is_empty() || !(closed || kid.is_file) || (keep && !kid.is_file) {
                    path.push(name);
                    real.push(&kid.name);
                    left = Some(self.explain(kid, path, real, &nearer, closed));
                    path.pop();
                    real.pop();
                }
            } else if keep && !kid.is_file {
                path.push(kid.name.to_lowercase());
                real.push(&kid.name);
                left = Some(self.explain(kid, path, real, &[], closed));
                path.pop();
                real.pop();
            }
            let left = left.unwrap_or(Rest { node: kid, size: kid.size, files: kid.files, kids: vec![] });
            rest.size -= kid.size - left.size;
            rest.files -= kid.files - left.files;
            if keep {
                rest.kids.push(left);
            }
        }
        // What was scanned is never one item: the point is to see inside it.
        if path.len() == self.depth {
            return rest;
        }
        // They are in order, with those for anywhere last.
        let exact = near.iter().map(|r| &self.rules[*r]).find(|r| r.parts.len() == path.len());
        let anywhere = || self.rules.iter().filter(|r| r.anywhere).find(|r| r.ends(path));
        let found = exact.or_else(|| if closed || node.is_file { None } else { anywhere() });
        if let Some(i) = found.map(|r| r.explanation) {
            self.add(i, node, &rest, real);
            rest.size = 0;
            rest.files = 0;
            rest.kids.clear();
        }
        rest
    }

    fn add(&mut self, i: usize, node: &Node, rest: &Rest, real: &[&str]) {
        let e = &self.explanations[i];
        // Everything that was scanned as one item would say nothing.
        let grouped = !e.group.is_empty() && real.len() > self.depth + 1;
        let at = match self.totals.get(&i) {
            Some(at) if !e.each || grouped => *at,
            _ => {
                let fill = |text: &str| text.replace("{folder}", called(&node.name));
                self.items.push(Item {
                    name: if grouped { e.group.clone() } else { fill(&e.name) },
                    verdict: e.verdict,
                    size: 0,
                    files: 0,
                    paths: vec![],
                    what: fill(&e.what),
                    if_deleted: fill(&e.if_deleted),
                    how: fill(&e.how),
                    pattern: String::new(),
                    tool: e.tool,
                    // Only Windows can do that.
                    compress: cfg!(windows) && !node.is_file && e.verdict == Verdict::Yours && !e.no_compress,
                    delete: e.verdict == Verdict::Safe || e.delete,
                    icon: e.icon.clone(),
                    gone: false,
                    lost: vec![],
                });
                self.path_sizes.push(vec![]);
                self.totals.insert(i, self.items.len() - 1);
                self.items.len() - 1
            }
        };
        self.items[at].size += rest.size;
        self.items[at].files += rest.files;
        let path = self.full(real);
        self.path_sizes[at].push((rest.size, path));
    }

    fn full(&self, real: &[&str]) -> String {
        format!("{}{SEP}{}", self.drive, real.join(std::path::MAIN_SEPARATOR_STR))
    }

    /// "Games, 400 GB" says little, so a folder that takes up much of the scan
    /// is split, as long as the parts account for nearly all of it.
    fn too_large(&self, rest: &Rest) -> bool {
        let parts: Vec<u64> = rest
            .kids
            .iter()
            .filter(|k| !k.node.is_file && k.size >= self.small)
            .map(|k| k.size)
            .collect();
        rest.size > self.total / 10
            && parts.len() > 1
            && parts.iter().sum::<u64>() > rest.size / 5 * 4
    }

    fn name_the_rest<'n>(&mut self, rest: &Rest<'n>, real: &mut Vec<&'n str>) {
        if rest.size < self.small {
            return;
        }
        let lower: Vec<String> = real.iter().map(|s| s.to_lowercase()).collect();
        let holds = |path: &[String]| self.containers.iter().any(|c| c == path);
        let parent = &lower[..lower.len().saturating_sub(1)];
        if holds(&lower) || (holds(parent) && self.too_large(rest)) {
            for kid in &rest.kids {
                real.push(&kid.node.name);
                self.name_the_rest(kid, real);
                real.pop();
            }
            return;
        }
        let path = self.full(real);
        let around = self.around.map(|i| &self.explanations[i]);
        self.items.push(Item {
            name: rest.node.name.clone(),
            verdict: around.map_or(Verdict::Unknown, |e| e.verdict),
            size: rest.size,
            files: rest.files,
            paths: vec![],
            what: around.map_or(String::new(), |e| {
                let name = if e.each { "a program or game" } else { &e.name };
                format!("Part of {name}. {}", e.what)
            }),
            if_deleted: around.map_or(String::new(), |e| e.if_deleted.clone()),
            how: around.map_or(String::new(), |e| e.how.clone()),
            pattern: if around.is_some() { String::new() } else { self.places.generalise(&path) },
            tool: None,
            compress: !rest.node.is_file
                && around.is_none_or(|e| e.verdict == Verdict::Yours && !e.no_compress),
            // A part of a program is no use without the rest.
            delete: around.is_none_or(|e| e.verdict != Verdict::Keep && !e.each),
            icon: around.map_or("folder", |e| &e.icon).to_string(),
            gone: false,
            lost: vec![],
        });
        self.path_sizes.push(vec![(rest.size, path)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const MB: u64 = 1 << 20;
    const DRIVE: &str = here!("C:", "");

    pub fn places() -> Places {
        Places::made_up()
    }

    /// Builds a drive from a list of (path, size in MB).
    pub fn tree(files: &[(&str, u64)]) -> Node {
        let mut root = Node::default();
        for (path, mb) in files {
            let mut node = &mut root;
            node.size += mb * MB;
            node.files += 1;
            for part in path.split('/') {
                let at = node.kids.iter().position(|k| k.name == part).unwrap_or_else(|| {
                    node.kids.push(Node { name: part.into(), ..Default::default() });
                    node.kids.len() - 1
                });
                node = &mut node.kids[at];
                node.size += mb * MB;
                node.files += 1;
            }
            node.is_file = true;
        }
        root
    }

    pub fn report(files: &[(&str, u64)]) -> Report {
        sort(&tree(files), DRIVE, &places(), &load())
    }

    pub fn find<'a>(r: &'a Report, name: &str) -> &'a Item {
        r.items.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("no {name} in {:#?}", r.items))
    }

    /// Windows repairs, updates and removes drivers from where they came from.
    #[test]
    #[cfg(windows)]
    fn no_driver_is_called_safe() {
        let from = ["AMD/Chipset_Software/Packages/IODriver/a.msi", "NVIDIA/DisplayDriver/1/setup.exe", "Intel/iGfx/a.inf"];
        let all: Vec<(&str, u64)> = from
            .into_iter()
            .chain(["Windows/System32/DriverStore/FileRepository/a.sys", "Windows/System32/drivers/a.sys", "Program Files/NVIDIA Corporation/Installer2/a.dll", "Program Files/AMD/CNext/a.exe"])
            .map(|path| (path, 900))
            .collect();
        let found = report(&all);
        assert!(found.items.iter().all(|i| i.verdict != Verdict::Safe), "{:#?}", found.items);
        let installers = find(&found, "Driver installers");
        assert_eq!((installers.verdict, installers.paths.len(), installers.delete), (Verdict::Keep, from.len(), false));
    }

    #[test]
    fn every_explanation_is_complete() {
        let mut names = std::collections::HashSet::new();
        let mut paths = std::collections::HashSet::new();
        for e in load() {
            assert!(!e.what.is_empty() && !e.if_deleted.is_empty(), "{} is missing text", e.name);
            assert!(e.verdict != Verdict::Unknown, "{} needs a verdict", e.name);
            let name = if e.group.is_empty() { &e.name } else { &e.group };
            assert!((e.each && e.group.is_empty()) || names.insert(name.clone()), "{name} is there twice");
            assert!(e.each || e.group.is_empty(), "{name} has a group but no parts");
            assert!(!e.paths.is_empty(), "{} has no paths", e.name);
            assert!(e.icon == "folder" || crate::page::icons::named(&e.icon) != crate::page::icons::FOLDER, "{} has no picture called {}", e.name, e.icon);
            for p in &e.paths {
                assert!(p.starts_with('{') || p.starts_with("**/"), "{}: {p}", e.name);
                assert!(!p.contains('\\'), "{}: use / in {p}", e.name);
                assert!(paths.insert(p.to_lowercase()), "{p} is explained twice");
                assert!(places().resolve(p, DRIVE).is_some(), "{}: unknown place in {p}", e.name);
            }
        }
    }

    /// The plain way: every rule is tried on everything.
    fn by_hand(node: &Node, path: &mut Vec<String>, real: &mut Vec<String>, top: usize, rules: &[Rule], out: &mut Vec<(usize, String, u64)>) -> u64 {
        let mut left = node.size;
        for kid in node.kids.iter().filter(|k| !k.gone) {
            path.push(kid.name.to_lowercase());
            real.push(kid.name.clone());
            left -= kid.size - by_hand(kid, path, real, top, rules, out);
            path.pop();
            real.pop();
        }
        match rules.iter().find(|r| r.matches(path, node.is_file)) {
            Some(rule) if path.len() > top => {
                out.push((rule.explanation, real.join(std::path::MAIN_SEPARATOR_STR), left));
                0
            }
            _ => left,
        }
    }

    fn compare_with_by_hand(root: &Node, base: &str, places: &Places) -> usize {
        let all = load();
        let below = parts(base).1;
        let mut slow = vec![];
        let mut real: Vec<String> = below.split(SEP).filter(|s| !s.is_empty()).map(String::from).collect();
        let rules = rules(&all, places, parts(base).0);
        by_hand(root, &mut split(below), &mut real, split(below).len(), &rules, &mut slow);

        // Everything it finds, before the small things are left out.
        let mut sorter = Sorter::new(root, base, places, &all);
        sorter.small = u64::MAX;
        let mut found = vec![];
        {
            let mut path = split(below);
            let mut names: Vec<&str> = below.split(SEP).filter(|s| !s.is_empty()).collect();
            let near: Vec<usize> = (0..sorter.rules.len())
                .filter(|r| !sorter.rules[*r].anywhere && sorter.rules[*r].parts.len() > path.len() && sorter.rules[*r].fits(&path))
                .collect();
            let closed = path.iter().any(|name| of_a_program(name));
            sorter.explain(root, &mut path, &mut names, &near, closed);
            for (item, paths) in sorter.items.iter().zip(&sorter.path_sizes) {
                found.extend(paths.iter().map(|(size, path)| (item.verdict, path[DRIVE.len() + 1..].to_string(), *size)));
            }
        }
        let mut slow: Vec<_> = slow.into_iter().map(|(e, path, size)| (all[e].verdict, path, size)).collect();
        slow.sort_by(|a, b| a.1.cmp(&b.1));
        found.sort_by(|a, b| a.1.cmp(&b.1));
        assert!(slow == found, "{} by hand, {} found", slow.len(), found.len());

        // Forgetting what is deep down changes nothing either.
        let mut whole = Sorter::new(root, base, places, &all);
        whole.deep = usize::MAX;
        let (whole, short) = (whole.report(root, base), sort(root, base, places, &all));
        assert_eq!(serde_json::to_string(&whole.items).unwrap(), serde_json::to_string(&short.items).unwrap());
        assert_eq!((whole.small_size, whole.counted), (short.small_size, short.counted));
        found.len()
    }

    #[test]
    fn the_quick_way_finds_the_same() {
        // Every place there is a rule for, with things in it, beside it and
        // in the wrong kind of place.
        let mut files = vec![];
        for e in load() {
            for pattern in &e.paths {
                let Some(parts) = places().resolve(pattern, DRIVE) else { continue };
                let path = parts.join("/").replace("**/", "").replace("**", "").replace('*', "x1");
                for around in ["", "Work/", "Work/.hidden/", here!("Windows/", "System/"), here!("Program Files/App/", "Applications/One.app/")] {
                    if around.is_empty() || pattern.starts_with("**") {
                        files.push(format!("{around}{path}/deep/down/file.bin"));
                        files.push(format!("{around}{path}/node_modules/a.js"));
                        files.push(format!("{around}{path} beside/file.bin"));
                    }
                }
            }
        }
        let files: Vec<(&str, u64)> = files.iter().enumerate().map(|(i, f)| (f.as_str(), 1 + i as u64 % 40)).collect();
        let root = tree(&files);
        let found = compare_with_by_hand(&root, DRIVE, &places());
        assert!(found > 100, "{found}");
        let users = root.kids.iter().find(|k| k.name.eq_ignore_ascii_case("users")).unwrap();
        let found = compare_with_by_hand(users, here!(r"C:\Users", "/Users"), &places());
        assert!(found > 50, "{found}");
    }

    /// cargo test --release the_quick_way_on_this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_quick_way_on_this_pc() {
        let p = crate::scan::Progress::default();
        crate::scan::scan(DRIVE, &p);
        let root = p.index.lock().unwrap().tree();
        println!("{} places are the same", compare_with_by_hand(&root, DRIVE, &Places::of_this_pc(DRIVE)));
    }

    #[test]
    fn a_huge_folder_is_split() {
        let r = report(&[("Games/One/a", 5000), ("Games/Two/a", 4000), ("Games/readme", 1)]);
        assert_eq!(find(&r, "One").size, 5000 * MB);
        assert_eq!(find(&r, "Two").size, 4000 * MB);
        assert_eq!(r.small_size, MB);
    }
}

#[cfg(all(test, windows))]
mod tests_on_windows {
    use super::tests::{MB, find, places, report, tree};
    use super::*;

    #[test]
    fn nothing_is_counted_twice() {
        let r = report(&[
            ("Windows/System32/big.dll", 900),
            ("Windows/Installer/a.msi", 300),
            ("Users/sam/Downloads/film.mkv", 700),
            ("Mystery/a.bin", 400),
            ("Mystery/sub/b.bin", 30),
        ]);
        assert_eq!(r.items.iter().map(|i| i.size).sum::<u64>() + r.small_size, r.counted);
        assert_eq!(r.counted, 2330 * MB);
        assert_eq!(find(&r, "Windows").size, 900 * MB);
        assert_eq!(find(&r, "Mystery").verdict, Verdict::Unknown);
    }

    #[test]
    fn games_are_listed_one_by_one() {
        let r = report(&[
            ("Program Files (x86)/Steam/steamapps/common/Portal/a", 200),
            ("Games/steamapps/common/Hades/a", 300),
        ]);
        assert_eq!(find(&r, "Portal").size, 200 * MB);
        assert_eq!(find(&r, "Hades").size, 300 * MB);
    }

    #[test]
    fn a_launchers_games_are_one_item_with_each_inside() {
        let r = report(&[
            ("Games/Xbox Games/Racing/Content/a", 300),
            ("Games/Xbox Games/Farming/a", 500),
            ("XboxGames/Chess/a", 200),
            ("Games/GOG Galaxy/GalaxyClient.exe", 150),
            ("Games/GOG Galaxy/Castle/a", 400),
            ("Games/GOG Galaxy/Games/Wizards/a", 250),
        ]);
        let xbox = find(&r, "Xbox games");
        assert_eq!(xbox.size, 1000 * MB);
        assert_eq!(xbox.paths, [r"C:\Games\Xbox Games\Farming", r"C:\Games\Xbox Games\Racing", r"C:\XboxGames\Chess"]);
        assert_eq!(find(&r, "GOG Galaxy").size, 550 * MB);
        assert_eq!(find(&r, "GOG games").paths, [r"C:\Games\GOG Galaxy\Games\Wizards"]);

        let r = sort(&tree(&[("Racing/a", 300), ("Farming/a", 500)]), r"C:\Games\Xbox Games", &places(), &load());
        assert_eq!((find(&r, "Racing").size, find(&r, "Farming").size), (300 * MB, 500 * MB));
    }

    #[test]
    fn a_programs_own_node_modules_are_left_to_the_program() {
        let r = report(&[
            ("Users/sam/AppData/Local/Programs/Editor/node_modules/x", 500),
            ("Users/sam/code/site/node_modules/x", 200),
        ]);
        assert_eq!(find(&r, "Editor").size, 500 * MB);
        assert_eq!(find(&r, "Project packages (node_modules)").size, 200 * MB);
    }

    #[test]
    fn a_folder_can_be_scanned_by_itself() {
        let files = tree(&[("Holiday/a.mp4", 300), ("setup.exe", 200)]);
        let r = sort(&files, r"C:\Users\sam\Downloads", &places(), &load());
        assert_eq!(r.items.len(), 2);
        assert_eq!(find(&r, "Holiday").verdict, Verdict::Yours);
        assert_eq!(find(&r, "Holiday").paths, [r"C:\Users\sam\Downloads\Holiday"]);

        let r = sort(&files, r"C:\Windows\System32", &places(), &load());
        assert_eq!(find(&r, "Holiday").verdict, Verdict::Keep);
        assert!(!find(&r, "Holiday").compress);
    }

    #[test]
    fn places_can_be_looked_up() {
        let guide = Guide::new("C:", &places());
        let about = |path: &str, is_file| guide.about(&split(path), is_file).map(|(e, n)| (e.name.as_str(), n));
        let chrome = r"Users\sam\AppData\Local\Google\Chrome\User Data";
        assert_eq!(about(&format!(r"{chrome}\Default\Cache\f_01"), true), Some(("Chrome's saved web pages", 9)));
        assert_eq!(about(&format!(r"{chrome}\Default\Bookmarks"), true), Some(("Chrome profile", 7)));
        assert_eq!(about(r"Windows\Temp\setup.log", true), Some(("Windows temporary files", 2)));
        assert_eq!(about(r"Windows\explorer.exe", true), Some(("Windows", 1)));
        assert_eq!(about(r"Films\a.mkv", true), None);
        assert_eq!(about(r"code\site\node_modules", false), Some(("Project packages (node_modules)", 3)));
        // A file that happens to have the name of such a folder.
        assert_eq!(about(r"code\site\node_modules", true), None);
    }

    #[test]
    fn what_a_folder_holds_is_noticed() {
        let guide = Guide::new("C:", &places());
        let home = std::env::temp_dir().join(format!("stowaway-holds-{}", std::process::id()));
        std::fs::create_dir_all(home.join(r"Chrome\User Data")).unwrap();
        let path = split(r"Users\sam\AppData\Local\Google");
        assert_eq!(guide.best_left(&home, &path).unwrap().name, "Chrome profile");
        std::fs::remove_dir(home.join(r"Chrome\User Data")).unwrap();
        assert!(guide.best_left(&home, &path).is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn user_name_is_removed_from_patterns() {
        assert_eq!(places().generalise(r"C:\Users\sam\AppData\Local\Foo"), "{local}/Foo");
        assert_eq!(places().generalise(r"C:\Users\sam\Foo"), "{home}/Foo");
        assert_eq!(places().generalise(r"C:\Users\samuel\Foo"), "{drive}/Users/samuel/Foo");
    }

    #[test]
    fn stars_match_inside_a_name() {
        assert!(glob("canonical*", "canonicalgrouplimited.ubuntu"));
        assert!(glob("*", "é"));
        assert!(!glob("a*c", "ab"));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests_on_a_mac {
    use super::tests::{MB, find, places, report, tree};
    use super::*;

    #[test]
    fn nothing_is_counted_twice() {
        let r = report(&[
            ("System/Library/Frameworks/big.dylib", 900),
            ("System/Library/AssetsV2/voice.bin", 300),
            ("System/Volumes/VM/swapfile0", 200),
            ("Users/sam/Downloads/film.mkv", 700),
            ("Users/sam/Library/Caches/Homebrew/a.tar.gz", 100),
            ("Users/sam/Library/Caches/com.some.app/b", 250),
            ("Mystery/a.bin", 400),
            ("Mystery/sub/b.bin", 30),
        ]);
        assert_eq!(r.items.iter().map(|i| i.size).sum::<u64>() + r.small_size, r.counted);
        assert_eq!(r.counted, 2880 * MB);
        let size = |name: &str| find(&r, name).size / MB;
        assert_eq!((size("macOS"), size("Extras macOS downloads"), size("Memory on the drive")), (900, 300, 200));
        assert_eq!((size("App caches"), size("Homebrew's downloads")), (250, 100));
        assert_eq!(find(&r, "Mystery").verdict, Verdict::Unknown);
    }

    #[test]
    fn apps_and_games_are_listed_one_by_one() {
        let r = report(&[
            ("Applications/Blender.app/Contents/a", 200),
            ("Applications/Xcode.app/Contents/a", 900),
            ("Users/sam/Library/Application Support/Steam/steamapps/common/Portal/a", 300),
            ("Users/Shared/Epic Games/Racing/a", 300),
            ("Users/Shared/Epic Games/Farming/a", 500),
            ("Applications/Editor.app/node_modules/x", 150),
            ("Users/sam/code/site/node_modules/x", 200),
        ]);
        assert_eq!(find(&r, "Blender").paths, ["/Applications/Blender.app"]);
        assert_eq!((find(&r, "Xcode").size, find(&r, "Portal").size), (900 * MB, 300 * MB));
        assert_eq!(find(&r, "Epic games").paths, ["/Users/Shared/Epic Games/Farming", "/Users/Shared/Epic Games/Racing"]);
        // What is in an app belongs to it.
        assert_eq!(find(&r, "Editor").size, 150 * MB);
        assert_eq!(find(&r, "Project packages (node_modules)").size, 200 * MB);
        assert!(r.items.iter().all(|i| !i.compress));
    }

    #[test]
    fn a_folder_can_be_scanned_by_itself() {
        let files = tree(&[("Holiday/a.mp4", 300), ("setup.dmg", 200)]);
        let r = sort(&files, "/Users/sam/Downloads", &places(), &load());
        assert_eq!(r.items.len(), 2);
        assert_eq!(find(&r, "Holiday").verdict, Verdict::Yours);
        assert_eq!(find(&r, "Holiday").paths, ["/Users/sam/Downloads/Holiday"]);
        let r = sort(&files, "/System/Library", &places(), &load());
        assert_eq!(find(&r, "Holiday").verdict, Verdict::Keep);
    }

    #[test]
    fn places_can_be_looked_up() {
        let guide = Guide::new("", &places());
        let about = |path: &str, file: bool| guide.about(&split(path), file).map(|(e, n)| (e.name.clone(), n));
        let is = |path: &str, name: &str, parts: usize| assert_eq!(about(path, false), Some((name.into(), parts)), "{path}");
        is("Users/sam/Library/Caches/Google/Chrome/Default/Cache", "Chrome's saved web pages", 6);
        is("Users/sam/Library/Application Support/Google/Chrome/Default", "Chrome profile", 6);
        is("private/var/folders/zz/T", "Temporary files", 3);
        is("Applications/Install macOS Tahoe.app", "macOS installer", 2);
        is("code/site/node_modules", "Project packages (node_modules)", 3);
        assert_eq!(about("code/site/node_modules", true), None);
        assert_eq!(about("Films/a.mkv", true), None);
        // Another drive has none of what is on the first.
        let other = Guide::new("/Volumes/Archive", &places());
        assert!(other.about(&split("Users/sam/Downloads"), false).is_none());
        assert!(other.about(&split("Games/steamapps/common/Portal"), false).is_some());
    }

    #[test]
    fn a_path_says_nothing_about_who_it_belongs_to() {
        let places = places();
        assert_eq!(places.generalise("/Users/sam/Library/Application Support/Thing"), "{support}/Thing");
        assert_eq!(places.generalise("/Users/sam/Music/a"), "{home}/Music/a");
        assert_eq!(places.generalise("/Users/samantha/a"), "{drive}/Users/samantha/a");
    }
}
