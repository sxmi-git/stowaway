//! Reads a drive's own table of files (NTFS calls it the MFT) in one go,
//! instead of opening every folder. Needs an administrator. Read only.
//!
//! Whatever is on the disk is treated as possibly damaged: every read of a
//! record is checked, and anything that makes no sense is left out.

use crate::index::{Index, New, seconds};
use crate::scan::{DEEPEST, KEEP_FILE, Node, Progress};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::System::IO::DeviceIoControl;

const ROOT: u32 = 5;
const NONE: u64 = u64::MAX;

const IN_USE: u16 = 1;
const FOLDER: u16 = 2;
/// Ours: a link to somewhere else, which is counted there.
const LINK: u16 = 0x8000;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

struct Shape {
    cluster: u64,
    record: u64,
    /// Where the table starts, in clusters, and its length in bytes.
    start: u64,
    length: u64,
}

fn shape(volume: &File) -> Option<Shape> {
    const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
    let mut data = [0u64; 16];
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle() as _,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            data.as_mut_ptr() as _,
            size_of_val(&data) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || got < 96 {
        return None;
    }
    let bytes: Vec<u8> = data.iter().flat_map(|n| n.to_le_bytes()).collect();
    let shape = Shape {
        cluster: u32_at(&bytes, 44)? as u64,
        record: u32_at(&bytes, 48)? as u64,
        length: u64_at(&bytes, 56)?,
        start: u64_at(&bytes, 64)?,
    };
    // A record that spans clusters could be in two places. No normal drive
    // does that, so it isn't worth supporting.
    let sound = matches!(shape.record, 1024 | 4096)
        && shape.cluster >= shape.record
        && shape.cluster <= 2 << 20
        && shape.cluster.is_multiple_of(shape.record);
    sound.then_some(shape)
}

/// Checks a record and puts back the two bytes at the end of each sector that
/// NTFS keeps elsewhere to notice half-written records.
fn mend(record: &mut [u8]) -> Option<()> {
    if record.get(..4)? != b"FILE" {
        return None;
    }
    let from = u16_at(record, 4)? as usize;
    let count = u16_at(record, 6)? as usize;
    if count == 0 || (count - 1) * 512 != record.len() {
        return None;
    }
    let mark = u16_at(record, from)?;
    for sector in 1..count {
        let end = sector * 512 - 2;
        if u16_at(record, end)? != mark {
            return None;
        }
        let real = u16_at(record, from + sector * 2)?.to_le_bytes();
        record.get_mut(end..end + 2)?.copy_from_slice(&real);
    }
    Some(())
}

struct Attribute<'a> {
    kind: u32,
    flags: u16,
    name: &'a [u8],
    /// The value itself, if it is kept in the record.
    value: Option<&'a [u8]>,
    all: &'a [u8],
}

fn attributes(record: &[u8]) -> impl Iterator<Item = Attribute<'_>> {
    let mut at = u16_at(record, 20).unwrap_or(u16::MAX) as usize;
    std::iter::from_fn(move || {
        let kind = u32_at(record, at)?;
        let length = u32_at(record, at + 4)? as usize;
        if kind == u32::MAX || length < 24 {
            return None;
        }
        let all = record.get(at..at.checked_add(length)?)?;
        at += length;
        let name_at = u16_at(all, 10)? as usize;
        let name = all.get(name_at..name_at + all[9] as usize * 2).unwrap_or_default();
        let value = if all[8] == 0 {
            let start = u16_at(all, 20)? as usize;
            Some(all.get(start..start.checked_add(u32_at(all, 16)? as usize)?)?)
        } else {
            None
        };
        Some(Attribute { kind, flags: u16_at(all, 12)?, name, value, all })
    })
}

/// The pieces a file lies in: (first cluster, how many).
fn pieces(attribute: &[u8]) -> Option<Vec<(u64, u64)>> {
    let mut at = u16_at(attribute, 32)? as usize;
    let (mut found, mut place) = (vec![], 0i64);
    loop {
        let sizes = *attribute.get(at)?;
        if sizes == 0 {
            return Some(found);
        }
        let (n, m) = ((sizes & 15) as usize, (sizes >> 4) as usize);
        if n == 0 || n > 8 || m == 0 || m > 8 {
            return None;
        }
        let mut number = |length: usize, signed: bool| {
            let bytes = attribute.get(at + 1..at + 1 + length)?;
            at += length;
            let fill = if signed && bytes[length - 1] & 0x80 != 0 { 0xFF } else { 0 };
            let mut whole = [fill; 8];
            whole[..length].copy_from_slice(bytes);
            Some(i64::from_le_bytes(whole))
        };
        let count = number(n, false)?;
        place = place.checked_add(number(m, true)?)?;
        at += 1;
        if count <= 0 || place < 0 {
            return None;
        }
        found.push((place as u64, count as u64));
    }
}

/// Where the table itself lies. A very scattered one describes the rest of
/// itself in further records, listed in the first.
fn whole_table(volume: &File, shape: &Shape) -> Option<Vec<(u64, u64)>> {
    const LIST: u32 = 0x20;
    const DATA: u32 = 0x80;
    let read = |place: u64| {
        let mut cluster = vec![0u8; shape.cluster as usize];
        volume.seek_read(&mut cluster, place * shape.cluster).ok()?;
        Some(cluster)
    };
    let data = |record: &mut [u8]| {
        mend(record)?;
        let found = attributes(record).find(|a| a.kind == DATA && a.name.is_empty())?;
        pieces(found.all)
    };
    let mut first = read(shape.start)?;
    let first = &mut first[..shape.record as usize];
    let mut found = data(first)?;
    let list = match attributes(first).find(|a| a.kind == LIST) {
        // Kept outside the record: rare enough to scan the usual way.
        Some(list) => list.value?,
        None => &[],
    };
    let mut at = 0;
    while at + 26 <= list.len() {
        let length = u16_at(list, at + 4)? as usize;
        let record = u64_at(list, at + 16)? & 0xFFFF_FFFF_FFFF;
        if u32_at(list, at)? == DATA && record != 0 {
            let mut cluster_number = record * shape.record / shape.cluster;
            let place = found.iter().find_map(|(place, count)| {
                if cluster_number < *count {
                    return Some(place + cluster_number);
                }
                cluster_number -= count;
                None
            })?;
            let mut cluster = read(place)?;
            let from = (record * shape.record % shape.cluster) as usize;
            found.extend(data(&mut cluster[from..from + shape.record as usize])?);
        }
        if length < 26 {
            return None;
        }
        at += length;
    }
    let total: u64 = found.iter().map(|(_, count)| count * shape.cluster).sum();
    (total >= shape.length).then_some(found)
}

struct Name {
    record: u32,
    parent: u32,
    /// Changes when a record is used again, so old references can be told.
    parent_age: u16,
    start: u32,
    length: u32,
}

#[derive(Default)]
struct Part {
    names: Vec<Name>,
    text: String,
    facts: Vec<Fact>,
}

/// What one record says. A file with a lot to say has several.
struct Fact {
    record: u32,
    flags: u16,
    age: u16,
    time: u32,
    size: u64,
    /// The size as shrunk by Windows' newer compression.
    shrunk: u64,
}

fn read_record(number: u32, bytes: &mut [u8], out: &mut Part) -> Option<()> {
    mend(bytes)?;
    let flags = u16_at(bytes, 22)?;
    if flags & IN_USE == 0 {
        return None;
    }
    let base = u64_at(bytes, 32)? & 0xFFFF_FFFF_FFFF;
    let own = base == 0;
    let mut fact = Fact {
        record: if own { number } else { u32::try_from(base).ok()? },
        flags: if own { flags & (IN_USE | FOLDER) } else { 0 },
        age: if own { u16_at(bytes, 16)? } else { 0 },
        time: 0,
        size: NONE,
        shrunk: NONE,
    };
    for a in attributes(bytes) {
        match (a.kind, a.value) {
            (0x10, Some(value)) => fact.time = u64_at(value, 8).map_or(0, seconds),
            (0x30, Some(value)) => {
                const SHORT_NAME: u8 = 2;
                let (Some(parent), Some(&length), Some(&space)) =
                    (u64_at(value, 0), value.get(64), value.get(65))
                else {
                    continue;
                };
                let Some(letters) = value.get(66..66 + length as usize * 2) else { continue };
                let Ok(place) = u32::try_from(parent & 0xFFFF_FFFF_FFFF) else { continue };
                if space == SHORT_NAME {
                    continue;
                }
                let start = out.text.len();
                let letters = letters.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
                out.text.extend(char::decode_utf16(letters).map(|c| c.unwrap_or('\u{FFFD}')));
                out.names.push(Name {
                    record: fact.record,
                    parent: place,
                    parent_age: (parent >> 48) as u16,
                    start: start as u32,
                    length: (out.text.len() - start) as u32,
                });
            }
            (0x80, value) => {
                const SPARSE_OR_COMPRESSED: u16 = 0x80FF;
                let size = match value {
                    Some(value) => Some(value.len() as u64),
                    // Later parts of a file in many pieces repeat no size.
                    None if u64_at(a.all, 16) != Some(0) => None,
                    None if a.flags & SPARSE_OR_COMPRESSED != 0 => u64_at(a.all, 64),
                    None => u64_at(a.all, 48),
                };
                let Some(size) = size else { continue };
                if a.name.is_empty() {
                    fact.size = size;
                } else if a.name == b"W\0o\0f\0C\0o\0m\0p\0r\0e\0s\0s\0e\0d\0D\0a\0t\0a\0" {
                    fact.shrunk = u64_at(a.all, 48).filter(|_| value.is_none()).unwrap_or(size);
                }
            }
            (0xC0, Some(value)) => {
                const POINTS_ELSEWHERE: u32 = 0x2000_0000;
                if u32_at(value, 0).is_some_and(|tag| tag & POINTS_ELSEWHERE != 0) {
                    fact.flags |= LINK;
                }
            }
            _ => {}
        }
    }
    out.facts.push(fact);
    Some(())
}

#[derive(Clone, Copy)]
struct Record {
    size: u64,
    shrunk: u64,
    time: u32,
    flags: u16,
    age: u16,
}

/// Fails if the drive can't be read this way. Scan it the usual way then.
pub fn scan(letter: &str, p: &Progress) -> Option<Node> {
    let volume = File::open(format!(r"\\.\{letter}")).ok()?;
    let shape = shape(&volume)?;
    let table = whole_table(&volume, &shape)?;

    const STEP: u64 = 4 << 20;
    let mut jobs = vec![];
    let mut done = 0;
    for (place, count) in table {
        let bytes = (count * shape.cluster).min(shape.length.saturating_sub(done));
        let mut at = 0;
        while at < bytes {
            let length = STEP.min(bytes - at);
            jobs.push((place * shape.cluster + at, (done + at) / shape.record, length));
            at += length;
        }
        done += bytes;
    }
    let records = u32::try_from(done / shape.record).ok()? as usize;
    let parts: Option<Vec<Part>> = jobs
        .into_par_iter()
        .map(|(from, first, length)| {
            let mut part = Part::default();
            if p.stop.load(Relaxed) {
                return Some(part);
            }
            let mut bytes = vec![0u8; length.next_multiple_of(shape.cluster) as usize];
            let mut got = 0;
            while got < bytes.len() {
                match volume.seek_read(&mut bytes[got..], from + got as u64).ok()? {
                    0 => return None,
                    n => got += n,
                }
            }
            let whole = length - length % shape.record;
            for (i, record) in bytes[..whole as usize].chunks_exact_mut(shape.record as usize).enumerate() {
                read_record((first + i as u64) as u32, record, &mut part);
            }
            let size: u64 = part.facts.iter().map(|f| f.size.min(f.shrunk)).filter(|s| *s != NONE).sum();
            p.bytes.fetch_add(size, Relaxed);
            p.files.fetch_add(part.facts.iter().filter(|f| f.flags & (IN_USE | FOLDER) == IN_USE).count() as u64, Relaxed);
            Some(part)
        })
        .collect();
    let tree = Tree::new(records, parts?)?;
    if p.stop.load(Relaxed) {
        return Some(Node::default());
    }
    let root = tree.build(letter, p);
    // If this doesn't fit what Windows says is in use, don't trust it.
    let used = crate::scan::drive(letter).map(|d| d.total - d.free)?;
    let sound = root.size <= used + used / 4 && root.size >= used / 2;
    (sound || used < 1 << 30).then_some(root)
}

struct Tree {
    parts: Vec<Part>,
    records: Vec<Record>,
    /// For each record, where the names of what is in it start in `inside`.
    starts: Vec<u32>,
    /// (part, name) for everything, grouped by folder.
    inside: Vec<(u32, u32)>,
    /// How many names each record has.
    links: Vec<u16>,
}

impl Tree {
    fn new(count: usize, parts: Vec<Part>) -> Option<Tree> {
        let empty = Record { size: NONE, shrunk: NONE, time: 0, flags: 0, age: 0 };
        let mut records = vec![empty; count];
        for f in parts.iter().flat_map(|p| &p.facts) {
            let Some(r) = records.get_mut(f.record as usize) else { continue };
            r.flags |= f.flags;
            r.age |= f.age;
            r.time |= f.time;
            r.size = r.size.min(f.size);
            r.shrunk = r.shrunk.min(f.shrunk);
        }
        let mut starts = vec![0u32; count + 1];
        let mut links = vec![0u16; count];
        let real = |n: &Name| {
            let (Some(own), Some(parent)) =
                (records.get(n.record as usize), records.get(n.parent as usize))
            else {
                return false;
            };
            own.flags & (IN_USE | LINK) == IN_USE
                && parent.flags & (IN_USE | FOLDER | LINK) == IN_USE | FOLDER
                && parent.age == n.parent_age
                // The top folder is listed as being inside itself.
                && n.record != n.parent
        };
        for n in parts.iter().flat_map(|p| &p.names).filter(|n| real(n)) {
            starts[n.parent as usize + 1] += 1;
            links[n.record as usize] = links[n.record as usize].saturating_add(1);
        }
        for i in 0..count {
            starts[i + 1] += starts[i];
        }
        let mut next = starts.clone();
        let mut inside = vec![(0, 0); starts[count] as usize];
        for (i, part) in parts.iter().enumerate() {
            for (j, n) in part.names.iter().enumerate().filter(|(_, n)| real(n)) {
                let slot = &mut next[n.parent as usize];
                inside[*slot as usize] = (i as u32, j as u32);
                *slot += 1;
            }
        }
        (count > ROOT as usize).then_some(Tree { parts, records, starts, inside, links })
    }

    fn build(&self, letter: &str, p: &Progress) -> Node {
        let mut index = Index::new(letter);
        let mut types: HashMap<String, (u64, u64)> = HashMap::new();
        let mut counted = vec![false; self.records.len()];
        let mut store = None;
        let mut root = Node::default();
        // The store Windows keeps its parts in goes last: most of it is the
        // same files as elsewhere under a second name, and those count there.
        self.fill(&mut root, ROOT, 0, 0, &mut Building {
            index: &mut index, types: &mut types, counted: &mut counted, store: &mut store,
        });
        if let Some((record, number)) = store {
            let mut found = Node { name: "WinSxS".into(), ..Default::default() };
            self.fill(&mut found, record, number, 2, &mut Building {
                index: &mut index, types: &mut types, counted: &mut counted, store: &mut None,
            });
            root.size += found.size;
            root.files += found.files;
            if let Some(windows) = root.kids.iter_mut().find(|k| k.name.eq_ignore_ascii_case("Windows")) {
                windows.size += found.size;
                windows.files += found.files;
                windows.kids.push(found);
                windows.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
            }
            root.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
        }
        index.add_up(1);
        p.bytes.store(root.size, Relaxed);
        p.files.store(root.files, Relaxed);
        *p.types.lock().unwrap() = types;
        *p.index.lock().unwrap() = index;
        root
    }

    fn fill(&self, node: &mut Node, record: u32, number: u32, depth: usize, b: &mut Building) {
        if depth >= DEEPEST {
            return;
        }
        let range = self.starts[record as usize] as usize..self.starts[record as usize + 1] as usize;
        let mut news = Vec::with_capacity(range.len());
        let mut folders = vec![];
        for (part, name) in &self.inside[range] {
            let part = &self.parts[*part as usize];
            let n = &part.names[*name as usize];
            let name = &part.text[n.start as usize..(n.start + n.length) as usize];
            let r = &self.records[n.record as usize];
            let folder = r.flags & FOLDER != 0;
            let mut size = 0;
            if folder {
                // Only a damaged drive has a folder in two places.
                if std::mem::replace(&mut b.counted[n.record as usize], true) {
                    continue;
                }
                folders.push((n.record, name, news.len() as u32));
            } else {
                // One file with several names takes up space once.
                if !std::mem::replace(&mut b.counted[n.record as usize], true)
                    || self.links[n.record as usize] == 1
                {
                    size = if r.shrunk != NONE { r.shrunk } else if r.size != NONE { r.size } else { 0 };
                }
                let ending = name.rfind('.').filter(|i| *i > 0).map_or("", |i| &name[i + 1..]);
                let lower = ending.to_lowercase();
                let total = b.types.entry(lower).or_default();
                total.0 += size;
                total.1 += 1;
                node.size += size;
                node.files += 1;
                if size >= KEEP_FILE {
                    node.kids.push(Node { name: name.into(), size, files: 1, is_file: true, kids: vec![] });
                }
            }
            news.push(New { name, size, time: r.time, folder });
        }
        let first = b.index.add(number, &news);
        for (record, name, i) in folders {
            if depth == 1 && node.name.eq_ignore_ascii_case("Windows") && name.eq_ignore_ascii_case("WinSxS") {
                *b.store = Some((record, first + i));
                continue;
            }
            let mut kid = Node { name: name.into(), ..Default::default() };
            self.fill(&mut kid, record, first + i, depth + 1, b);
            node.size += kid.size;
            node.files += kid.files;
            node.kids.push(kid);
        }
        node.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
    }
}

struct Building<'a> {
    index: &'a mut Index,
    types: &'a mut HashMap<String, (u64, u64)>,
    counted: &'a mut Vec<bool>,
    store: &'a mut Option<(u32, u32)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_records_are_survived() {
        // Plausible beginnings followed by every kind of nonsense.
        let mut seed = 12345u64;
        let mut random = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as u8
        };
        let kinds = [0x10u8, 0x20, 0x30, 0x80, 0xC0];
        let mut part = Part::default();
        for round in 0..60_000 {
            let mut record: Vec<u8> = (0..1024).map(|_| if round % 3 == 0 { random() } else { random() & 0x3F }).collect();
            record[..4].copy_from_slice(b"FILE");
            record[4..8].copy_from_slice(&[48, 0, 3, 0]);
            if round % 7 != 0 {
                record[32..40].fill(0);
            }
            record[16..18].copy_from_slice(&[1, 0]);
            record[20..24].copy_from_slice(&[56, 0, 1 | random() & 2, 0]);
            let mut at = 56;
            while at + 8 < 1000 {
                record[at..at + 4].copy_from_slice(&[kinds[random() as usize % 5], 0, 0, 0]);
                let length = 24 + random() as usize;
                record[at + 4..at + 8].copy_from_slice(&(length as u32).to_le_bytes());
                record[at + 8] &= 1;
                record[at + 21] = 0;
                // Half of the names are sound, so that some make it into the tree.
                if record[at] == 0x30 && random() > 127 && at + length < 1000 && length > 160 {
                    record[at + 8] = 0;
                    record[at + 16..at + 24].copy_from_slice(&[(length - 24) as u8, 0, 0, 0, 24, 0, 0, 0]);
                    record[at + 24..at + 32].copy_from_slice(&[random() & 31, 0, 0, 0, 0, 0, 1, 0]);
                    record[at + 88..at + 90].copy_from_slice(&[random() % 30, 1]);
                }
                at += length;
            }
            if round < 32 {
                record[22] = 3;
            }
            for end in [510, 1022] {
                let mark = [record[48], record[49]];
                record[end..end + 2].copy_from_slice(&mark);
            }
            for a in attributes(&record.clone()) {
                let _ = pieces(a.all);
            }
            read_record(round, &mut record, &mut part);
        }
        println!("{} facts, {} names", part.facts.len(), part.names.len());
        assert!(part.facts.len() > 40_000 && !part.names.is_empty());
        let p = Progress::default();
        let root = Tree::new(60_000, vec![part]).unwrap().build("X:", &p);
        println!("{} files in the tree", root.files);
    }

    fn resident(kind: u8, value: &[u8]) -> Vec<u8> {
        let length = (24 + value.len()).next_multiple_of(8);
        let mut a = vec![0u8; length];
        a[0] = kind;
        a[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        a[16..20].copy_from_slice(&(value.len() as u32).to_le_bytes());
        a[20] = 24;
        a[24..24 + value.len()].copy_from_slice(value);
        a
    }

    fn named(parent: u64, age: u64, name: &str, space: u8) -> Vec<u8> {
        let letters: Vec<u16> = name.encode_utf16().collect();
        let mut value = vec![0u8; 66];
        value[..8].copy_from_slice(&(parent | age << 48).to_le_bytes());
        value[64] = letters.len() as u8;
        value[65] = space;
        value.extend(letters.iter().flat_map(|l| l.to_le_bytes()));
        resident(0x30, &value)
    }

    /// Contents kept outside the record: length, space taken, flags, stream, first cluster.
    fn data(length: u64, taken: u64, flags: u16, stream: &str, first: u64) -> Vec<u8> {
        let mut a = vec![0u8; 72];
        a[0] = 0x80;
        a[8] = 1;
        a[9] = stream.len() as u8;
        a[10] = 72;
        a[12..14].copy_from_slice(&flags.to_le_bytes());
        a[16..24].copy_from_slice(&first.to_le_bytes());
        a[40..48].copy_from_slice(&length.next_multiple_of(4096).to_le_bytes());
        a[48..56].copy_from_slice(&length.to_le_bytes());
        a[64..72].copy_from_slice(&taken.to_le_bytes());
        a.extend(stream.encode_utf16().flat_map(|l| l.to_le_bytes()));
        a.resize(a.len().next_multiple_of(8), 0);
        let length = a.len() as u32;
        a[4..8].copy_from_slice(&length.to_le_bytes());
        a
    }

    fn record(flags: u8, base: u64, parts: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; 1024];
        r[..4].copy_from_slice(b"FILE");
        r[4..8].copy_from_slice(&[48, 0, 3, 0]);
        r[16] = 7;
        r[20] = 56;
        r[22] = flags;
        r[32..40].copy_from_slice(&base.to_le_bytes());
        let mut at = 56;
        for part in parts {
            r[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        r[at..at + 4].fill(0xFF);
        // The ends of the sectors are swapped for a mark, as on a real disk.
        r[48] = 0xAB;
        for (i, end) in [510, 1022].into_iter().enumerate() {
            r.copy_within(end..end + 2, 50 + i * 2);
            r[end..end + 2].copy_from_slice(&[0xAB, 0]);
        }
        r
    }

    #[test]
    fn reads_a_small_drive() {
        const MB: u64 = 1 << 20;
        let empty = || record(0, 0, &[]);
        let mut records = vec![empty(); 5];
        let folder = |parent, name| record(3, 0, &[named(parent, 7, name, 1)]);
        let long = "a very long name that runs over the end of the first sector of its record, so that mending it matters.bin";
        records.extend([
            /* 5 */ folder(5, "."),
            /* 6 */ folder(5, "Windows"),
            /* 7 */ folder(6, "WinSxS"),
            /* 8 */ folder(6, "System32"),
            // One file with a short name, and a second name in the store.
            /* 9 */ record(1, 0, &[named(7, 7, "part.dll", 0), named(8, 7, "PART~1.DLL", 2), named(8, 7, "part.dll", 1), data(3 * MB, 0, 0, "", 0)]),
            /* 10 */ record(1, 0, &[named(5, 7, "tiny.txt", 3), resident(0x80, b"hello")]),
            /* 11 */ record(1, 0, &[named(5, 7, "sparse.vhd", 3), data(900 * MB, 2 * MB, 0x8000, "", 0)]),
            // Shrunk by Windows: the contents are in a stream of their own.
            /* 12 */ record(1, 0, &[named(5, 7, "game.exe", 3), data(80 * MB, 0, 0x8000, "", 0), data(30 * MB, 0, 0, "WofCompressedData", 0)]),
            /* 13 */ record(3, 0, &[named(5, 7, "Junction", 3), resident(0xC0, &0xA000_0003u32.to_le_bytes())]),
            /* 14 */ record(1, 0, &[named(13, 7, "behind the junction", 3), data(MB, 0, 0, "", 0)]),
            // The folder this was in is gone and its number was used again.
            /* 15 */ record(1, 0, &[named(6, 3, "stale", 3), data(MB, 0, 0, "", 0)]),
            /* 16 */ record(0, 0, &[named(5, 7, "deleted", 3), data(MB, 0, 0, "", 0)]),
            // Too much for one record: the size is in the next, and a later
            // piece of the same file must not count again.
            /* 17 */ record(1, 0, &[resident(0x10, &[0; 48]), named(5, 7, &long.repeat(2), 0)]),
            /* 18 */ record(1, 17 | 7 << 48, &[data(5 * MB, 0, 0, "", 0)]),
            /* 19 */ record(1, 17 | 7 << 48, &[data(99 * MB, 0, 0, "", 500)]),
            // Two folders inside each other, unreachable from the top.
            /* 20 */ folder(21, "ring"),
            /* 21 */ folder(20, "ring"),
        ]);
        let mut part = Part::default();
        for (i, r) in records.iter_mut().enumerate() {
            read_record(i as u32, r, &mut part);
        }
        let p = Progress::default();
        let root = Tree::new(records.len(), vec![part]).unwrap().build("C:", &p);

        let index = p.index.lock().unwrap();
        let mut all: Vec<_> = (1..index.len()).map(|i| (index.path(i), index.size(i))).collect();
        all.sort();
        let long = format!("C:\\{}", long.repeat(2));
        let mut expected = vec![
            (r"C:\Windows", 0), (r"C:\Windows\System32", 0), (r"C:\Windows\System32\part.dll", 3 * MB),
            (r"C:\Windows\WinSxS", 0), (r"C:\Windows\WinSxS\part.dll", 0),
            (r"C:\game.exe", 30 * MB), (r"C:\sparse.vhd", 2 * MB), (r"C:\tiny.txt", 5), (&long, 5 * MB),
        ];
        expected.sort();
        for ((path, size), (wanted, bytes)) in all.iter().zip(&expected) {
            assert_eq!(path, wanted);
            if *bytes > 0 {
                assert_eq!(size, bytes, "{path}");
            }
        }
        assert_eq!(all.len(), expected.len());
        assert_eq!((root.size, root.files), (40 * MB + 5, 6));
        assert_eq!(index.size(0), 40 * MB + 5, "folders add up");
    }

    #[test]
    fn pieces_are_followed_backwards_too() {
        let mut a = vec![0u8; 34];
        a[32] = 34;
        a.extend([0x21, 0x10, 0x00, 0x01, 0x11, 0x04, 0xF0, 0x00]);
        assert_eq!(pieces(&a), Some(vec![(256, 16), (240, 4)]));
        a.truncate(38);
        assert_eq!(pieces(&a), None);
    }

    /// Compares this with the ordinary scan. Needs an administrator:
    /// `cargo test -- --ignored agrees` in an administrator's terminal.
    #[test]
    #[ignore]
    fn agrees_with_the_ordinary_scan() {
        for drive in crate::scan::drives() {
            let (fast, slow) = (Progress::default(), Progress::default());
            let start = std::time::Instant::now();
            let Some(a) = scan(&drive.letter, &fast) else {
                println!("{} can't be read this way", drive.letter);
                continue;
            };
            let took = start.elapsed();
            let start = std::time::Instant::now();
            let b = crate::scan::scan(&drive.letter, &slow);
            println!(
                "{} {} files {} MB in {:?}; ordinary {} files {} MB in {:?}, {} refused; used {} MB",
                drive.letter, a.files, a.size >> 20, took, b.files, b.size >> 20, start.elapsed(),
                slow.denied.load(Relaxed), (drive.total - drive.free) >> 20
            );
            for k in a.kids.iter().take(12) {
                let other = b.kids.iter().find(|o| o.name == k.name);
                println!("   {} {} {} | {:?}", k.name, k.files, k.size >> 20, other.map(|o| (o.files, o.size >> 20)));
            }
        }
    }
}
