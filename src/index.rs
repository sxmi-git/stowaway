//! Every name on a drive, kept in memory so that searching it is instant.
//!
//! Names sit one after another in two long strings, as they are and in lower
//! case. A folder always comes before what is in it.

use crate::scan::{self, KEEP_FILE, Node, Progress};
use crate::watch::Watch;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// The numbers of files and folders. They are as good as random already, so
/// little has to be done to spread them.
pub type Ids = HashSet<u64, BuildHasherDefault<Spread>>;

#[derive(Default, Clone, Copy)]
pub struct Spread(u64);

impl Hasher for Spread {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(32);
    }
}

const FOLDER: u8 = 1;
const GONE: u8 = 2;
/// Another name for a file that is counted elsewhere.
const AGAIN: u8 = 4;
/// Takes up less than its length. How much less has to be looked up.
const UNSURE: u8 = 8;

/// Everything about something new except its name.
#[derive(Default, Clone, Copy)]
pub struct Entry {
    pub size: u64,
    /// Seconds since 1970.
    pub time: u32,
    pub folder: bool,
    pub unsure: bool,
    /// The same for every name of one file, or 0.
    pub id: u64,
}

#[derive(Default)]
pub struct List {
    names: String,
    lower: String,
    /// Where each name ends in the two strings.
    name_ends: Vec<u32>,
    lower_ends: Vec<u32>,
    size: Vec<u64>,
    time: Vec<u32>,
    kind: Vec<u8>,
    id: Vec<u64>,
}

/// Where something ends, in half the room. There is no drive with 4 GB of names.
fn end(at: usize) -> u32 {
    u32::try_from(at).expect("more names than fit")
}

impl List {
    pub fn len(&self) -> usize {
        self.kind.len()
    }

    pub fn clear(&mut self) {
        self.names.clear();
        self.lower.clear();
        self.name_ends.clear();
        self.lower_ends.clear();
        self.size.clear();
        self.time.clear();
        self.kind.clear();
        self.id.clear();
    }

    fn name(&self, i: usize) -> &str {
        Index::part(&self.names, &self.name_ends, i)
    }

    pub fn push(&mut self, name: impl Iterator<Item = char>, e: Entry) {
        let start = self.names.len();
        self.names.extend(name);
        let name = &self.names[start..];
        if name.is_ascii() {
            let start = self.lower.len();
            self.lower.push_str(name);
            self.lower[start..].make_ascii_lowercase();
        } else {
            self.lower.push_str(&name.to_lowercase());
        }
        self.name_ends.push(end(self.names.len()));
        self.lower_ends.push(end(self.lower.len()));
        self.size.push(e.size);
        self.time.push(e.time);
        self.kind.push(if e.folder { FOLDER } else { 0 } | if e.unsure { UNSURE } else { 0 });
        self.id.push(e.id);
    }
}

#[derive(Default)]
pub struct Index {
    /// `C:` or a folder. The first entry stands for it.
    pub base: String,
    pub watch: Option<Arc<Watch>>,
    list: List,
    parent: Vec<u32>,
    /// Whether the numbers of files are known and mean anything on this drive.
    numbered: bool,
}

/// Windows counts tenths of a microsecond from 1601.
pub fn seconds(filetime: u64) -> u32 {
    (filetime / 10_000_000).saturating_sub(11_644_473_600).min(u32::MAX as u64) as u32
}

impl Index {
    pub fn new(base: &str, numbered: bool) -> Index {
        let mut index = Index { base: base.to_string(), numbered, ..Default::default() };
        let mut list = List::default();
        list.push(base.chars(), Entry { folder: true, ..Default::default() });
        index.add(0, &list);
        index
    }

    pub fn len(&self) -> usize {
        self.parent.len()
    }

    /// Adds what is in one folder and returns the number of the first entry.
    pub fn add(&mut self, parent: u32, new: &List) -> u32 {
        let first = self.len();
        let (names, lower) = (end(self.list.names.len()), end(self.list.lower.len()));
        self.list.names.push_str(&new.names);
        self.list.lower.push_str(&new.lower);
        // If the last one fits, so do all before it.
        let _ = (end(self.list.names.len()), end(self.list.lower.len()));
        self.list.name_ends.extend(new.name_ends.iter().map(|end| end + names));
        self.list.lower_ends.extend(new.lower_ends.iter().map(|end| end + lower));
        self.list.size.extend_from_slice(&new.size);
        self.list.time.extend_from_slice(&new.time);
        self.list.kind.extend_from_slice(&new.kind);
        if self.numbered {
            self.list.id.extend_from_slice(&new.id);
        }
        self.parent.resize(first + new.len(), parent);
        first as u32
    }

    /// Works out sizes once everything has been listed, from this entry on:
    /// files with several names count once, those that were shrunk are looked
    /// up, and folders get the sum of what is in them.
    pub fn settle(&mut self, from: usize, stop: &AtomicBool) {
        let same = if self.numbered { self.same_files(from) } else { vec![] };
        let unsure: Vec<u32> = (from as u32..self.len() as u32)
            .filter(|i| self.list.kind[*i as usize] & (UNSURE | AGAIN) == UNSURE)
            .collect();
        let sizes: Vec<u64> = unsure
            .par_iter()
            .map(|i| {
                let size = self.size(*i as usize);
                if stop.load(Relaxed) {
                    return size;
                }
                scan::shrunk_size(&scan::long(&self.path(*i as usize))).map_or(size, |s| s.min(size))
            })
            .collect();
        for (i, size) in unsure.into_iter().zip(sizes) {
            self.list.size[i as usize] = size;
            self.list.kind[i as usize] &= !UNSURE;
        }
        for (i, counted) in same {
            self.list.size[i as usize] = self.list.size[counted as usize];
            self.list.kind[i as usize] &= !UNSURE;
        }
        for i in (from.max(1)..self.len()).rev() {
            if self.list.kind[i] & AGAIN == 0 {
                self.list.size[self.parent[i] as usize] += self.list.size[i];
            }
        }
    }

    /// Gives back what is only needed while reading, and what was set aside
    /// for more.
    pub fn finish(&mut self) {
        self.list.id = vec![];
        self.numbered = false;
        let List { names, lower, name_ends, lower_ends, size, time, kind, .. } = &mut self.list;
        names.shrink_to_fit();
        lower.shrink_to_fit();
        name_ends.shrink_to_fit();
        lower_ends.shrink_to_fit();
        size.shrink_to_fit();
        time.shrink_to_fit();
        kind.shrink_to_fit();
        self.parent.shrink_to_fit();
    }

    /// Marks all but one of the names of each file, and gives those with the
    /// entry that does count.
    fn same_files(&mut self, from: usize) -> Vec<(u32, u32)> {
        let mut all: Vec<(u64, u32)> = (from..self.len())
            .filter(|i| self.list.id[*i] != 0 && !self.folder(*i))
            .map(|i| (self.list.id[i], i as u32))
            .collect();
        all.par_sort_unstable();
        let groups: Vec<&[(u64, u32)]> = all.chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() > 1).collect();
        let same: Vec<(u32, u32)> = groups
            .into_par_iter()
            .flat_map_iter(|group| {
                // Most of what Windows keeps in WinSxS is in use elsewhere and
                // counts there. Otherwise always the same one, so that two
                // scans can be compared.
                let counted = group.iter().map(|g| g.1).min_by_key(|i| {
                    let path = self.lower_path(*i as usize);
                    (path.contains(r":\windows\winsxs\"), path)
                });
                let counted = counted.unwrap_or_default();
                group.iter().map(|g| g.1).filter(move |i| *i != counted).map(move |i| (i, counted))
            })
            .collect();
        for (i, _) in &same {
            self.list.kind[*i as usize] |= AGAIN;
        }
        same
    }

    pub fn files(&self) -> usize {
        self.list.kind.iter().skip(1).filter(|k| *k & (FOLDER | GONE) == 0).count()
    }

    /// Brings what was remembered up to date. `changed` are the numbers of
    /// files and folders to look at again, and `top` that of the first entry.
    /// Leaves the sizes to `settle`.
    /// `None` if starting from nothing is the better way, or if stopped.
    pub fn renew(&mut self, top: u64, changed: &Ids, p: &Progress) -> Option<()> {
        const NONE: u32 = u32::MAX;
        let n = self.len();
        self.list.id[0] = top;
        // A folder is listed again if it changed itself or something in it
        // did. The log knows only one of the names of a file, so that is every
        // folder it has a name in.
        let mut again: Vec<u32> = (0..n)
            .into_par_iter()
            .filter(|i| changed.contains(&self.list.id[*i]))
            .map(|i| if self.folder(i) { i as u32 } else { self.parent[i] })
            .collect();
        again.par_sort_unstable();
        again.dedup();
        let folders = self.list.kind.iter().filter(|k| *k & FOLDER != 0).count();
        if again.len() > 1000 && again.len() > folders / 3 {
            return None;
        }

        let lists: Vec<Option<(List, u32)>> = again
            .par_iter()
            .map(|i| {
                if p.stop.load(Relaxed) {
                    return None;
                }
                // By its path, as the first time. If that leads somewhere else
                // by now, the folder around it changed too, and is seen to.
                list_folder(&scan::long(&self.path(*i as usize)))
            })
            .collect();
        if p.stop.load(Relaxed) {
            return None;
        }

        let mut place = vec![NONE; n];
        for (at, i) in again.iter().enumerate() {
            place[*i as usize] = at as u32;
        }
        let mut inside: Vec<Vec<u32>> = vec![vec![]; again.len()];
        for i in 1..n {
            let at = place[self.parent[i] as usize];
            if at != NONE {
                inside[at as usize].push(i as u32);
            }
        }
        let mut fresh = vec![];
        for ((around, list), inside) in again.iter().zip(lists).zip(inside) {
            // Gone unless it turns up below. Then so is all that is in it.
            for i in &inside {
                self.list.kind[*i as usize] |= GONE;
            }
            // It was deleted itself, or can't be opened any more.
            let Some((list, time)) = list else { continue };
            if *around != 0 {
                self.list.time[*around as usize] = time;
            }
            let known: HashMap<(u64, &str), u32> =
                inside.iter().map(|i| ((self.list.id[*i as usize], self.name(*i as usize)), *i)).collect();
            let mut same = vec![];
            let mut new = List::default();
            for i in 0..list.len() {
                let kind = list.kind[i];
                let old = known.get(&(list.id[i], list.name(i))).copied();
                match old.filter(|old| (self.list.kind[*old as usize] ^ kind) & FOLDER == 0) {
                    Some(old) => same.push((old as usize, i)),
                    None => {
                        let (folder, unsure) = (kind & FOLDER != 0, kind & UNSURE != 0);
                        let entry = Entry { size: list.size[i], time: list.time[i], folder, unsure, id: list.id[i] };
                        new.push(list.name(i).chars(), entry);
                    }
                }
            }
            for (old, i) in same {
                self.list.size[old] = list.size[i];
                // Windows can be late to note down that a folder changed.
                let late = if self.folder(old) { self.list.time[old] } else { 0 };
                self.list.time[old] = list.time[i].max(late);
                self.list.kind[old] = list.kind[i];
            }
            if new.len() > 0 {
                fresh.push((*around, new));
            }
        }
        self.pass_on_gone();
        let mut unread = vec![];
        for (around, new) in fresh {
            if self.gone(around as usize) {
                continue;
            }
            let first = self.add(around, &new) as usize;
            unread.extend((first..self.len()).filter(|i| self.folder(*i)));
        }
        if !unread.is_empty() {
            let unread: Vec<_> = unread.into_iter().map(|i| (scan::long(&self.path(i)), i as u32)).collect();
            *p.index.lock().unwrap() = std::mem::take(self);
            unread.into_par_iter().for_each(|(path, i)| scan::walk_into(&path, i, p));
            *self = std::mem::take(&mut *p.index.lock().unwrap());
        }
        self.drop_gone();
        (!p.stop.load(Relaxed)).then_some(())
    }

    /// Whatever is in a folder that is gone is gone too.
    fn pass_on_gone(&mut self) {
        for i in 1..self.len() {
            if self.gone(self.parent[i] as usize) {
                self.list.kind[i] |= GONE;
            }
        }
    }

    /// Leaves out what is gone, so that everything else moves up.
    fn drop_gone(&mut self) {
        let Some(first) = (1..self.len()).find(|i| self.gone(*i)) else { return };
        let old = std::mem::take(&mut self.list);
        let parents = std::mem::take(&mut self.parent);
        let mut moved: Vec<u32> = (0..parents.len() as u32).collect();
        let list = &mut self.list;
        list.names.reserve(old.names.len());
        list.lower.reserve(old.lower.len());
        for i in 0..parents.len() {
            if i >= first && old.kind[i] & GONE != 0 {
                continue;
            }
            moved[i] = list.len() as u32;
            list.names.push_str(old.name(i));
            list.lower.push_str(Self::part(&old.lower, &old.lower_ends, i));
            list.name_ends.push(end(list.names.len()));
            list.lower_ends.push(end(list.lower.len()));
            list.size.push(old.size[i]);
            list.time.push(old.time[i]);
            list.kind.push(old.kind[i]);
            list.id.push(old.id[i]);
            self.parent.push(moved[parents[i] as usize]);
        }
    }

    /// Everything about a drive as bytes, to be remembered. Has to be done
    /// before `finish`. `open` is kept along with it.
    pub fn pack(&self, open: &Ids, out: &mut Vec<u8>) {
        let List { names, name_ends, size, time, kind, id, .. } = &self.list;
        out.reserve(names.len() + self.len() * 28 + open.len() * 8 + 64);
        for n in [self.len(), names.len(), open.len()] {
            out.extend((n as u64).to_le_bytes());
        }
        size.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        id.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        open.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        time.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        self.parent.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        name_ends.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        out.extend_from_slice(kind);
        out.extend_from_slice(names.as_bytes());
    }

    /// The opposite. `None` if it makes no sense. Folders have no size yet.
    pub fn unpack(base: &str, bytes: &[u8]) -> Option<(Index, Ids)> {
        let mut rest = bytes;
        let mut take = |n: usize, each: usize| {
            let (part, left) = rest.split_at_checked(n.checked_mul(each)?)?;
            rest = left;
            Some(part)
        };
        let words = |b: &[u8]| -> Vec<u64> { b.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w)).collect() };
        let halves = |b: &[u8]| -> Vec<u32> { b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect() };
        let counts = words(take(3, 8)?);
        let count = |i: usize| usize::try_from(*counts.get(i)?).ok();
        let (n, letters, opened) = (count(0)?, count(1)?, count(2)?);
        let mut size = words(take(n, 8)?);
        let id = words(take(n, 8)?);
        let open = words(take(opened, 8)?).into_iter().collect();
        let time = halves(take(n, 4)?);
        let parent = halves(take(n, 4)?);
        let name_ends = halves(take(n, 4)?);
        let mut kind = take(n, 1)?.to_vec();
        let names = String::from_utf8(take(letters, 1)?.to_vec()).ok()?;

        let ordered = name_ends.is_sorted() && name_ends.last().is_some_and(|last| *last as usize == names.len());
        let whole = name_ends.par_iter().all(|end| names.is_char_boundary(*end as usize));
        // What is around something comes before it, and is a folder.
        let nested = parent.first() == Some(&0)
            && (1..n).into_par_iter().all(|i| (parent[i] as usize) < i && kind[parent[i] as usize] & FOLDER != 0);
        if !ordered || !whole || !nested || names[..name_ends[0] as usize] != *base {
            return None;
        }
        // Folders in folders without end would use up the stack later on.
        let mut depth = vec![0u16; n];
        for i in 1..n {
            depth[i] = depth[parent[i] as usize] + 1;
            if depth[i] as usize > scan::DEEPEST + 1 {
                return None;
            }
        }
        for (kind, size) in kind.iter_mut().zip(&mut size) {
            *kind &= FOLDER;
            if *kind != 0 {
                *size = 0;
            }
        }
        // Done in parts at the same time. Each knows where it starts.
        const STEP: usize = 32 << 10;
        let parts: Vec<(String, Vec<u32>)> = (0..n)
            .into_par_iter()
            .step_by(STEP)
            .map(|from| {
                let to = (from + STEP).min(n);
                let mut at = if from == 0 { 0 } else { name_ends[from - 1] };
                let text = &names[at as usize..name_ends[to - 1] as usize];
                if text.is_ascii() {
                    let shift = at;
                    return (text.to_ascii_lowercase(), name_ends[from..to].iter().map(|end| end - shift).collect());
                }
                let mut lower = String::with_capacity(text.len() + 64);
                let ends = name_ends[from..to].iter().map(|to| {
                    lower.push_str(&names[at as usize..*to as usize].to_lowercase());
                    at = *to;
                    end(lower.len())
                });
                let ends = ends.collect();
                (lower, ends)
            })
            .collect();
        let mut lower = String::with_capacity(names.len() + 1024);
        let mut lower_ends = Vec::with_capacity(n);
        for (text, ends) in parts {
            let start = end(lower.len());
            lower.push_str(&text);
            let _ = end(lower.len());
            lower_ends.extend(ends.into_iter().map(|end| end + start));
        }
        let list = List { names, lower, name_ends, lower_ends, size, time, kind, id };
        Some((Index { base: base.to_string(), watch: None, list, parent, numbered: true }, open))
    }

    /// The folders, and the files worth naming, largest first.
    pub fn tree(&self) -> Node {
        let n = self.len();
        let mut files = vec![0u32; n];
        let mut starts = vec![0u32; n + 1];
        let named = |i: usize| self.folder(i) || (self.size(i) >= KEEP_FILE && self.counts(i));
        for i in (1..n).rev() {
            let around = self.parent[i] as usize;
            files[around] += if self.folder(i) { files[i] } else { 1 };
            starts[around + 1] += named(i) as u32;
        }
        for i in 0..n {
            starts[i + 1] += starts[i];
        }
        let mut next = starts.clone();
        let mut inside = vec![0u32; starts[n] as usize];
        for i in (1..n).filter(|i| named(*i)) {
            let slot = &mut next[self.parent[i] as usize];
            inside[*slot as usize] = i as u32;
            *slot += 1;
        }
        self.node(0, &files, &starts, &inside)
    }

    fn node(&self, i: usize, files: &[u32], starts: &[u32], inside: &[u32]) -> Node {
        let folder = self.folder(i);
        let kids = &inside[starts[i] as usize..starts[i + 1] as usize];
        let node = |kid: &u32| self.node(*kid as usize, files, starts, inside);
        // Large folders are worth sharing between the cores.
        let mut kids: Vec<Node> =
            if files[i] > 3000 { kids.par_iter().map(node).collect() } else { kids.iter().map(node).collect() };
        kids.sort_unstable_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        Node {
            name: if i == 0 { String::new() } else { self.name(i).to_string() },
            size: self.size(i),
            files: if folder { files[i] as u64 } else { 1 },
            is_file: !folder,
            gone: false,
            kids,
        }
    }

    /// The size and number of files of each type, largest first.
    pub fn types(&self) -> Vec<(String, u64, u64)> {
        let add = |mut all: HashMap<_, (u64, u64)>, (ending, size, files)| {
            let total = all.entry(ending).or_default();
            total.0 += size;
            total.1 += files;
            all
        };
        let all = (1..self.len())
            .into_par_iter()
            .filter(|i| !self.folder(*i))
            .fold(HashMap::new, |all, i| {
                let name = self.lower(i);
                let ending = name.rfind('.').filter(|at| *at > 0).map_or("", |at| &name[at + 1..]);
                add(all, (ending, if self.counts(i) { self.size(i) } else { 0 }, 1))
            })
            .reduce(HashMap::new, |a, b| b.into_iter().fold(a, |a, (e, (size, files))| add(a, (e, size, files))));
        let mut all: Vec<_> = all.into_iter().map(|(e, (size, files))| (e.to_string(), size, files)).collect();
        all.sort_unstable_by(|a, b| (Reverse(a.1), Reverse(a.2), &a.0).cmp(&(Reverse(b.1), Reverse(b.2), &b.0)));
        all
    }

    fn part<'a>(text: &'a str, ends: &[u32], i: usize) -> &'a str {
        &text[if i == 0 { 0 } else { ends[i - 1] as usize }..ends[i] as usize]
    }
    pub fn name(&self, i: usize) -> &str {
        Self::part(&self.list.names, &self.list.name_ends, i)
    }
    pub fn lower(&self, i: usize) -> &str {
        Self::part(&self.list.lower, &self.list.lower_ends, i)
    }
    pub fn size(&self, i: usize) -> u64 {
        self.list.size[i]
    }
    pub fn time(&self, i: usize) -> u32 {
        self.list.time[i]
    }
    pub fn folder(&self, i: usize) -> bool {
        self.list.kind[i] & FOLDER != 0
    }
    pub fn gone(&self, i: usize) -> bool {
        self.list.kind[i] & GONE != 0
    }
    /// False for all but one of the names of a file.
    pub fn counts(&self, i: usize) -> bool {
        self.list.kind[i] & AGAIN == 0
    }
    pub fn parent(&self, i: usize) -> usize {
        self.parent[i] as usize
    }

    /// Gives every entry in the range with this in its lower-case name, going
    /// through the names as one long text. That is far quicker than one by one.
    pub fn containing(&self, part: &memchr::memmem::Finder, range: Range<usize>, mut each: impl FnMut(usize)) {
        let ends = &self.list.lower_ends;
        let mut i = range.start;
        let mut at = if i == 0 { 0 } else { ends[i - 1] as usize };
        while i < range.end {
            let text = &self.list.lower.as_bytes()[at..ends[range.end - 1] as usize];
            let Some(found) = part.find(text) else { return };
            at += found;
            i += ends[i..range.end].partition_point(|end| *end as usize <= at);
            if i >= range.end {
                return;
            }
            if at + part.needle().len() <= ends[i] as usize {
                each(i);
                at = ends[i] as usize;
                i += 1;
            } else {
                // It runs from one name into the next.
                at += 1;
            }
        }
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
        let old = std::mem::replace(&mut self.list.size[i], size);
        if !self.counts(i) {
            return;
        }
        let mut at = i;
        while at != 0 {
            at = self.parent[at] as usize;
            self.list.size[at] = (self.list.size[at] + size).saturating_sub(old);
        }
    }

    /// Looks up many paths at once, in one pass over everything.
    pub fn numbers(&self, wanted: &HashSet<String>) -> HashMap<String, usize> {
        let mut steps: HashSet<&str> = HashSet::new();
        for path in wanted {
            steps.insert(path);
            steps.extend(path.match_indices('\\').map(|(at, _)| &path[..at]));
        }
        let base = self.lower(0).to_string();
        // Asked for every entry, so this has to be quicker than the map.
        let mut open = vec![false; self.len()];
        open[0] = true;
        let mut paths: HashMap<u32, String> = HashMap::from([(0, base.clone())]);
        let mut found = HashMap::from([(base, 0)]);
        for i in 1..self.len() {
            if !open[self.parent[i] as usize] || self.gone(i) {
                continue;
            }
            let path = format!("{}\\{}", paths[&self.parent[i]], self.lower(i));
            if steps.contains(path.as_str()) {
                if self.folder(i) {
                    open[i] = true;
                    paths.insert(i as u32, path.clone());
                }
                found.insert(path, i);
            }
        }
        found
    }

    /// Brings the index up to date with what Windows said has changed since.
    /// Returns whether there was anything, and whether some of it was missed.
    pub fn catch_up(&mut self) -> (bool, bool) {
        let Some(watch) = self.watch.clone() else { return (false, false) };
        let mut paths: Vec<String> = watch.take().into_iter().collect();
        if !paths.is_empty() {
            paths.sort_unstable();
            self.refresh(&paths);
        }
        (!paths.is_empty(), watch.missed())
    }

    /// Notes that something was deleted, for drives that aren't listened to.
    pub fn look_again(&mut self, path: &str) {
        let lower = path.to_lowercase();
        if !lower.starts_with(self.lower(0)) {
            return;
        }
        if fs::symlink_metadata(scan::long(path)).is_err() {
            return self.refresh(&[path.to_string()]);
        }
        if self.watch.is_some() {
            return;
        }
        let Some(top) = self.numbers(&HashSet::from([lower.clone()])).get(&lower).copied() else { return };
        let mut inside = HashSet::from([top]);
        for i in top + 1..self.len() {
            if inside.contains(&self.parent(i)) && !self.gone(i) {
                inside.insert(i);
            }
        }
        inside.remove(&top);
        let mut paths: Vec<String> = inside.into_iter().map(|i| self.path(i)).collect();
        paths.sort_unstable();
        self.refresh(&paths);
    }

    /// Looks at these paths again. They must be sorted.
    fn refresh(&mut self, paths: &[String]) {
        let mut known = self.numbers(&paths.iter().map(|p| p.to_lowercase()).collect());
        // The disk is asked about all of them at the same time.
        let metas: Vec<_> = paths.par_iter().map(|path| fs::symlink_metadata(scan::long(path))).collect();
        let mut fresh: Option<String> = None;
        let mut lost = false;
        for (path, meta) in paths.iter().zip(metas) {
            let lower = path.to_lowercase();
            // Already read along with the new folder it is in.
            if fresh.as_ref().is_some_and(|f| lower.starts_with(f.as_str())) {
                continue;
            }
            let mut number = known.get(&lower).copied().filter(|i| !self.gone(*i));
            let real = scan::long(path);
            let meta = match meta {
                Ok(meta) if !meta.file_type().is_symlink() => Some(meta),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => continue,
                _ => None,
            };
            if let Some(i) = number
                && i != 0
                && meta.as_ref().is_none_or(|m| m.is_dir() != self.folder(i))
            {
                self.resize(i, 0);
                self.list.kind[i] |= GONE;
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
                self.list.time[i] = time;
                if !meta.is_dir() {
                    self.resize(i, size);
                }
                continue;
            }
            let Some((around, _)) = lower.rsplit_once('\\') else { continue };
            let Some(parent) = known.get(around).copied() else { continue };
            let name = path.rsplit('\\').next().unwrap_or_default();
            let mut new = List::default();
            new.push(name.chars(), Entry { time, folder: meta.is_dir(), ..Default::default() });
            let i = self.add(parent as u32, &new) as usize;
            known.insert(lower.clone(), i);
            let size = if meta.is_dir() {
                let p = Progress { index: Mutex::new(std::mem::take(self)), ..Default::default() };
                scan::walk_into(&real, i as u32, &p);
                *self = p.index.into_inner().unwrap();
                self.settle(i + 1, &p.stop);
                fresh = Some(lower + "\\");
                std::mem::take(&mut self.list.size[i])
            } else {
                size
            };
            self.resize(i, size);
        }
        if lost {
            self.pass_on_gone();
        }
    }
}

/// What is in a folder, and when that last changed.
fn list_folder(path: &Path) -> Option<(List, u32)> {
    let (mut list, mut time) = (List::default(), 0);
    let mut each = |e: scan::Listed| {
        // A folder lists itself as a dot.
        if e.name == [b'.' as u16] {
            time = seconds(e.time);
        } else if let Some(entry) = e.entry() {
            list.push(e.letters(), entry);
        }
    };
    scan::look(path, &mut vec![], &mut each).ok()?;
    Some((list, time))
}

/// A made-up index: the folder each thing is in, its name, size, time and
/// whether it is a folder.
#[cfg(test)]
pub fn made_up(base: &str, things: &[(u32, &str, u64, u32, bool)]) -> Index {
    let mut index = Index::new(base, false);
    for (parent, name, size, time, folder) in things {
        let mut list = List::default();
        list.push(name.chars(), Entry { size: *size, time: *time, folder: *folder, ..Default::default() });
        index.add(*parent, &list);
    }
    index.settle(1, &AtomicBool::new(false));
    index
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

    #[test]
    fn finds_names_as_one_text() {
        let index = made_up("c:", &[(0, "Abba", 1, 0, false), (0, "bab", 1, 0, false), (0, "x", 1, 0, false), (0, "ÉÉ", 1, 0, false), (0, "ab", 1, 0, false)]);
        for part in ["a", "b", "ab", "ba", "bab", "x", "é", "c:", "xé", "abba", "éa", "zz"] {
            let finder = memchr::memmem::Finder::new(part);
            for from in 0..index.len() {
                for to in from..=index.len() {
                    let mut found = vec![];
                    index.containing(&finder, from..to, |i| found.push(i));
                    let expected: Vec<_> = (from..to).filter(|i| index.lower(*i).contains(part)).collect();
                    assert_eq!(found, expected, "{part} in {from}..{to}");
                }
            }
        }
    }
}
