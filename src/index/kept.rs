//! What is remembered of a drive between two scans, and how that is brought up
//! to date. Only Windows has the log that says what changed meanwhile.

use super::{Entry, FOLDER, GONE, Index, List, UNSURE, end};
use crate::scan::{self, Progress};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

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

impl List {
    fn name(&self, i: usize) -> &str {
        Index::part(&self.names, &self.name_ends, i)
    }
}

impl Index {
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

        // In the order they are on the drive, which it is quickest at.
        let mut order: Vec<u32> = (0..again.len() as u32).collect();
        order.sort_unstable_by_key(|at| scan::place_of(self.list.id[again[*at as usize] as usize]));
        let list = |_: &mut (), n: usize| {
            if p.stop.load(Relaxed) {
                return Ok::<_, Infallible>(None);
            }
            // By its path, as the first time. If that leads somewhere else
            // by now, the folder around it changed too, and is seen to.
            Ok(list_folder(&scan::long(&self.path(again[order[n] as usize] as usize))))
        };
        let Ok(listed) = scan::in_turn(scan::at_once(), order.len(), || Ok(()), list);
        let mut lists: Vec<Option<(List, u32)>> = (0..again.len()).map(|_| None).collect();
        for (at, list) in order.into_iter().zip(listed) {
            lists[at as usize] = list;
        }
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
            scan::walk_into(unread, p);
            *self = std::mem::take(&mut *p.index.lock().unwrap());
        }
        self.drop_gone();
        (!p.stop.load(Relaxed)).then_some(())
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
}

/// What is in a folder, and when that last changed.
fn list_folder(path: &Path) -> Option<(List, u32)> {
    let (mut list, mut time) = (List::default(), 0);
    let mut each = |e: scan::Listed| {
        if e.is_itself() {
            time = e.when();
        } else if let Some(entry) = e.entry() {
            list.push(e.letters(), entry);
        }
    };
    scan::look(path, &mut vec![], &mut each).ok()?;
    Some((list, time))
}
