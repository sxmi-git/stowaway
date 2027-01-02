//! Reads a drive's own table of files (NTFS calls it the MFT) instead of
//! opening every folder. Only administrators may. Windows hands it over record
//! by record, which leaves out all that are empty. A disk with moving parts
//! would go back and forth for that, so there it is read from start to end in
//! large pieces, if that is possible. Nothing is ever written.
//!
//! Whatever is on the disk is treated as possibly damaged: every read of a
//! record is checked, and anything that makes no sense is left out.

use crate::disk::seconds;
use crate::index::{Entry, Index, List};
use crate::scan::{self, DEEPEST, Progress, possible};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;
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

/// The size of a record, of the whole table, and of the pieces the drive is
/// divided into, in bytes.
struct Shape {
    record: u64,
    length: u64,
    cluster: u64,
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
        record: u32_at(&bytes, 48)? as u64,
        length: u64_at(&bytes, 56)?,
        cluster: u32_at(&bytes, 44)? as u64,
    };
    let sound = matches!(shape.record, 1024 | 4096);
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
    if (1..count).any(|sector| u16_at(record, sector * 512 - 2) != Some(mark)) {
        return None;
    }
    for sector in 1..count {
        let end = sector * 512 - 2;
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

impl Part {
    /// Adds this to the running totals on the page. Close enough for that.
    fn count(&self, p: &Progress) {
        let size: u64 = self.facts.iter().map(|f| f.size.min(f.shrunk)).filter(|s| *s != NONE).sum();
        let files = self.facts.iter().filter(|f| f.flags & (IN_USE | FOLDER) == IN_USE).count();
        p.bytes.fetch_add(size, Relaxed);
        p.files.fetch_add(files as u64, Relaxed);
    }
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

/// Takes a record that has been mended.
fn read_record(number: u32, bytes: &[u8], out: &mut Part) -> Option<()> {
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
                let letters = letters.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
                // As with an ordinary listing, see `scan::possible`.
                if letters.clone().any(|c| !possible(&[c])) {
                    continue;
                }
                let start = out.text.len();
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
                    // The room it takes is rounded up, so it can be more than
                    // the length. The ordinary scan counts the length then.
                    None if a.flags & SPARSE_OR_COMPRESSED != 0 => {
                        u64_at(a.all, 64).zip(u64_at(a.all, 48)).map(|(room, length)| room.min(length))
                    }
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

type Parts = Result<Vec<Part>, &'static str>;

/// Fills `p.index`. Fails if the drive can't be read this way: scan it the
/// usual way then.
pub fn scan(letter: &str, p: &Progress) -> Result<(), &'static str> {
    let open = || File::open(format!(r"\\.\{letter}")).map_err(|_| "it can't be opened");
    let volume = open()?;
    let shape = shape(&volume).ok_or("it is laid out in an unusual way")?;
    // A drive made to do harm could claim any length.
    if scan::drive(letter).is_none_or(|d| shape.length > d.total) {
        return Err("its table is larger than the drive");
    }
    let count = u32::try_from(shape.length / shape.record).map_err(|_| "it has too many files")?;
    let parts = if scan::is_quick(letter) {
        ask_for_records(open, count, shape.record, rayon::current_num_threads(), p)
    } else {
        read_all(letter, &volume, &shape, p).or_else(|_| {
            p.bytes.store(0, Relaxed);
            p.files.store(0, Relaxed);
            // More at a time would only get in each other's way.
            ask_for_records(open, count, shape.record, scan::readers(letter), p)
        })
    }?;
    let tree = Tree::new(count as usize, parts).ok_or("it is empty")?;
    if p.stop.load(Relaxed) {
        return Ok(());
    }
    let index = tree.build(letter, p);
    // If this doesn't fit what Windows says is in use, don't trust it.
    let (size, used) = (index.size(0), scan::drive(letter).map_or(0, |d| d.total - d.free));
    if used >= 1 << 30 && !(used / 2..=used + used / 4).contains(&size) {
        return Err("the sizes don't add up");
    }
    p.bytes.store(size, Relaxed);
    *p.index.lock().unwrap() = index;
    Ok(())
}

/// Gets one record. Asked for one that isn't in use, Windows gives the nearest
/// one before it, so this also says which one it is.
fn ask<'a>(volume: &File, number: u32, size: u64, answer: &'a mut Vec<u64>) -> Option<(u32, &'a mut [u8])> {
    const FSCTL_GET_NTFS_FILE_RECORD: u32 = 0x0009_0068;
    /// Before the record come its number and its length.
    const HEAD: usize = 12;
    answer.resize((HEAD + size as usize).div_ceil(8) + 1, 0);
    let number = number as u64;
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle() as _,
            FSCTL_GET_NTFS_FILE_RECORD,
            &number as *const u64 as _,
            8,
            answer.as_mut_ptr() as _,
            (answer.len() * 8) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let found = (answer[0] & 0xFFFF_FFFF_FFFF) as u32;
    // Numbers seen as the bytes they are made of, which always works.
    let (_, bytes, _) = unsafe { answer.align_to_mut::<u8>() };
    let record = &mut bytes[HEAD..HEAD + size as usize];
    // Windows has usually done this already.
    let _ = mend(record);
    Some((found, record))
}

/// Asks Windows for each record, going backwards. This always works, but the
/// drive has to be asked for every little piece.
fn ask_for_records(open: impl Fn() -> Result<File, &'static str> + Sync, count: u32, size: u64, threads: usize, p: &Progress) -> Parts {
    const STEP: u32 = 16 << 10;
    // Windows does one thing at a time for each opening of a drive.
    scan::in_turn(threads, count.div_ceil(STEP) as usize, || Ok((open()?, vec![])), |(volume, answer), i| {
        let first = i as u32 * STEP;
        let mut part = Part::default();
        let mut next = Some((first.saturating_add(STEP) - 1).min(count - 1));
        while let Some(wanted) = next.filter(|n| *n >= first && !p.stop.load(Relaxed)) {
            let (found, record) = ask(volume, wanted, size, answer).ok_or("Windows won't hand over its table")?;
            if found < first || found > wanted {
                break;
            }
            if record.starts_with(b"FILE") {
                read_record(found, record, &mut part);
            }
            next = found.checked_sub(1);
        }
        part.count(p);
        Ok(part)
    })
}

/// A piece of the table that is in one place: its first cluster in the table and
/// on the drive, and how many there are.
type Piece = (u64, u64, u64);

/// Reads where the contents of a file are, if this attribute is about that.
fn runs(a: &Attribute) -> Option<Vec<Piece>> {
    if a.kind != 0x80 || !a.name.is_empty() || a.value.is_some() {
        return None;
    }
    let mut at = u64_at(a.all, 16)?;
    let mut bytes = a.all.get(u16_at(a.all, 32)? as usize..)?;
    let (mut place, mut all) = (0i64, vec![]);
    // Each begins with how long its two numbers are. The first is how many
    // clusters, the second how far from the last place, which can be backwards.
    while let Some((head, rest)) = bytes.split_first().filter(|(head, _)| **head != 0) {
        let (long, far) = ((head & 15) as usize, (head >> 4) as usize);
        if !(1..=8).contains(&long) || !(1..=8).contains(&far) {
            return None;
        }
        let number = |b: &[u8]| {
            let mut all = [if b.last().is_some_and(|b| *b > 127) { 0xFF } else { 0 }; 8];
            all[..b.len()].copy_from_slice(b);
            i64::from_le_bytes(all)
        };
        let (count, rest) = rest.split_at_checked(long)?;
        let (step, rest) = rest.split_at_checked(far)?;
        let count = u64::try_from(number(count)).ok().filter(|n| *n > 0)?;
        place = place.checked_add(number(step))?;
        all.push((at, u64::try_from(place).ok()?, count));
        at = at.checked_add(count)?;
        bytes = rest;
    }
    Some(all)
}

/// Where the table itself is, which its first record says. If it is in very
/// many pieces, that one only says which other records know. `get` gives a
/// record by its number.
fn pieces(mut get: impl FnMut(u32) -> Option<Vec<u8>>) -> Option<Vec<Piece>> {
    let first = get(0)?;
    let mut all: Vec<Piece> = attributes(&first).filter_map(|a| runs(&a)).flatten().collect();
    if let Some(list) = attributes(&first).find(|a| a.kind == 0x20) {
        let mut list = list.value?;
        let mut others = vec![];
        while let (Some(kind), Some(length)) = (u32_at(list, 0), u16_at(list, 4).filter(|n| *n >= 24)) {
            let number = u32::try_from(u64_at(list, 16)? & 0xFFFF_FFFF_FFFF).ok()?;
            if kind == 0x80 && number != 0 && !others.contains(&number) {
                others.push(number);
            }
            list = list.get(length as usize..).unwrap_or_default();
        }
        for number in others {
            let record = get(number).filter(|r| u64_at(r, 32).is_some_and(|base| base & 0xFFFF_FFFF_FFFF == 0))?;
            all.extend(attributes(&record).filter_map(|a| runs(&a)).flatten());
        }
    }
    all.sort_unstable();
    // From the start, and with nothing missing in between.
    let whole = all.iter().try_fold(0, |end, (at, _, n)| (*at == end).then_some(at + n));
    whole.filter(|n| *n > 0).map(|_| all)
}

/// So much at a time is read as fast as a drive can go.
const LARGE: usize = 4 << 20;

/// What is read without Windows keeping a copy has to begin at an even place.
#[repr(align(4096))]
#[derive(Clone, Copy)]
struct Page(#[allow(dead_code)] [u8; 4096]);

/// Reads the table from the drive itself, from start to end in large pieces.
/// `ask` adds a record that was just being written.
fn read_table(
    open: impl Fn() -> Result<File, &'static str> + Sync,
    pieces: &[Piece],
    shape: &Shape,
    threads: usize,
    ask: impl Fn(u32, &mut Part) + Sync,
    p: &Progress,
) -> Parts {
    let Shape { record, cluster, length } = *shape;
    // Or a record could be in two places.
    if cluster < record || !cluster.is_power_of_two() || cluster > LARGE as u64 {
        return Err("its records may be in parts");
    }
    let (needed, most) = (length.div_ceil(cluster), LARGE as u64 / cluster);
    let parts: Vec<Piece> = pieces
        .iter()
        .flat_map(|(at, place, n)| (0..*n).step_by(most as usize).map(move |i| (at + i, place.saturating_add(i), most.min(n - i))))
        .take_while(|(at, ..)| *at < needed)
        .collect();
    if parts.last().is_none_or(|(at, _, n)| at + n < needed) {
        return Err("a part of its table is missing");
    }
    let own = || Ok((open()?, vec![Page([0; 4096]); LARGE / 4096]));
    scan::in_turn(threads, parts.len(), own, |(drive, pages), i| {
        let mut part = Part::default();
        if p.stop.load(Relaxed) {
            return Ok(part);
        }
        let (at, place, n) = parts[i];
        // Pages seen as the bytes they are made of, which always works.
        let (_, bytes, _) = unsafe { pages.align_to_mut::<u8>() };
        let bytes = &mut bytes[..(n * cluster) as usize];
        let got = place.checked_mul(cluster).and_then(|place| drive.seek_read(bytes, place).ok());
        if got != Some(bytes.len()) {
            return Err("it can't be read");
        }
        let first = at * cluster / record;
        for (number, bytes) in (first..length / record).zip(bytes.chunks_exact_mut(record as usize)) {
            if !bytes.starts_with(b"FILE") {
                continue;
            }
            match mend(bytes) {
                Some(()) => _ = read_record(number as u32, bytes, &mut part),
                None => ask(number as u32, &mut part),
            }
        }
        part.count(p);
        Ok(part)
    })
}

/// Gets the table in the quickest way this drive allows. Some drives, and some
/// programs that watch over them, don't let anyone read past Windows.
fn read_all(letter: &str, volume: &File, shape: &Shape, p: &Progress) -> Parts {
    let name = format!(r"\\.\{letter}");
    // What Windows has changed but not written down yet would be missing.
    // Nothing else is ever done with the right to write.
    let flushed = OpenOptions::new().read(true).write(true).open(&name).and_then(|all| all.sync_all());
    flushed.map_err(|_| "it can't be brought up to date")?;
    let get = |number: u32| {
        let mut answer = vec![];
        let (found, record) = ask(volume, number, shape.record, &mut answer)?;
        (found == number).then(|| record.to_vec())
    };
    let pieces = pieces(get).ok_or("its table can't be found")?;
    let open = || OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(&name).map_err(|_| "it can't be opened");
    let again = |number: u32, part: &mut Part| _ = get(number).and_then(|record| read_record(number, &record, part));
    read_table(open, &pieces, shape, scan::readers(letter), again, p)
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

    fn build(&self, letter: &str, p: &Progress) -> Index {
        let mut index = Index::new(letter, true);
        let mut seen = vec![false; self.records.len()];
        seen[ROOT as usize] = true;
        self.fill(&mut index, &mut seen, ROOT, 0, 0);
        index.settle(1, &p.stop);
        index
    }

    /// Adds what is in a folder. `number` is the folder in the index.
    fn fill(&self, index: &mut Index, seen: &mut [bool], record: u32, number: u32, depth: usize) {
        if depth >= DEEPEST {
            return;
        }
        let range = self.starts[record as usize] as usize..self.starts[record as usize + 1] as usize;
        let mut list = List::default();
        let mut folders = vec![];
        for (part, name) in &self.inside[range] {
            let part = &self.parts[*part as usize];
            let n = &part.names[*name as usize];
            let name = &part.text[n.start as usize..(n.start + n.length) as usize];
            let r = &self.records[n.record as usize];
            let folder = r.flags & FOLDER != 0;
            if folder {
                // Only a damaged drive has a folder in two places.
                if std::mem::replace(&mut seen[n.record as usize], true) {
                    continue;
                }
                folders.push((n.record, list.len() as u32));
            }
            let size = if folder { 0 } else if r.shrunk != NONE { r.shrunk } else if r.size != NONE { r.size } else { 0 };
            // One file with several names takes up space once.
            let id = if self.links[n.record as usize] > 1 { n.record as u64 } else { 0 };
            list.push(name.chars(), Entry { size, time: r.time, folder, unsure: false, id });
        }
        if list.len() == 0 {
            return;
        }
        let first = index.add(number, &list);
        drop(list);
        for (record, i) in folders {
            self.fill(index, seen, record, first + i, depth + 1);
        }
    }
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
            if mend(&mut record).is_some() {
                read_record(round, &record, &mut part);
            }
        }
        println!("{} facts, {} names", part.facts.len(), part.names.len());
        assert!(part.facts.len() > 40_000 && !part.names.is_empty());
        let p = Progress::default();
        let root = Tree::new(60_000, vec![part]).unwrap().build("X:", &p).tree();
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
            // Marked as sparse but full, so it has been given a little too much.
            /* 22 */ record(1, 0, &[named(5, 7, "full.bin", 3), data(6 * MB - 9, 6 * MB, 0x8000, "", 0)]),
        ]);
        let mut part = Part::default();
        for (i, r) in records.iter_mut().enumerate() {
            mend(r).unwrap();
            read_record(i as u32, r, &mut part);
        }
        let p = Progress::default();
        let index = Tree::new(records.len(), vec![part]).unwrap().build("C:", &p);
        let root = index.tree();

        let mut all: Vec<_> = (1..index.len()).map(|i| (index.path(i), index.size(i))).collect();
        all.sort();
        let long = format!("C:\\{}", long.repeat(2));
        let mut expected = vec![
            (r"C:\Windows", 0), (r"C:\Windows\System32", 0), (r"C:\Windows\System32\part.dll", 3 * MB),
            (r"C:\Windows\WinSxS", 0), (r"C:\Windows\WinSxS\part.dll", 3 * MB),
            (r"C:\full.bin", 6 * MB - 9), (r"C:\game.exe", 30 * MB), (r"C:\sparse.vhd", 2 * MB), (r"C:\tiny.txt", 5), (&long, 5 * MB),
        ];
        expected.sort();
        for ((path, size), (wanted, bytes)) in all.iter().zip(&expected) {
            assert_eq!(path, wanted);
            if *bytes > 0 {
                assert_eq!(size, bytes, "{path}");
            }
        }
        assert_eq!(all.len(), expected.len());
        assert_eq!((root.size, root.files), (46 * MB - 4, 7));
        assert_eq!(index.size(0), 46 * MB - 4, "folders add up");
    }

    /// Contents in several places: the first cluster of the file that this is
    /// about, and how many there are where on the drive.
    fn spread(first: u64, places: &[(i64, i64)]) -> Vec<u8> {
        let mut a = data(1 << 20, 0, 0, "", first);
        a[32] = a.len() as u8;
        let mut last = 0;
        for (count, place) in places {
            let short = |n: i64| (1..=8).find(|len| *len == 8 || (-(1i64 << (len * 8 - 1))..1i64 << (len * 8 - 1)).contains(&n)).unwrap();
            let (long, far) = (short(*count), short(place - last));
            a.push((far << 4 | long) as u8);
            a.extend(&count.to_le_bytes()[..long]);
            a.extend(&(place - last).to_le_bytes()[..far]);
            last = *place;
        }
        a.push(0);
        a.resize(a.len().next_multiple_of(8), 0);
        let length = a.len() as u32;
        a[4..8].copy_from_slice(&length.to_le_bytes());
        a
    }

    #[test]
    fn finds_its_own_place() {
        let mended = |mut r: Vec<u8>| mend(&mut r).map(|()| r);
        let only = |parts: &[Vec<u8>]| {
            let first = record(1, 0, parts);
            pieces(|n| mended(first.clone()).filter(|_| n == 0))
        };
        assert_eq!(only(&[spread(0, &[(200, 786_432)])]), Some(vec![(0, 786_432, 200)]));
        // Further on, back again, and a long way off.
        let places = [(64, 786_432), (1, 70), (40_000, 900_000_000), (128, 899_999_999)];
        let expected = vec![(0, 786_432, 64), (64, 70, 1), (65, 900_000_000, 40_000), (40_065, 899_999_999, 128)];
        assert_eq!(only(&[resident(0x10, &[0; 48]), spread(0, &places)]), Some(expected));

        // In so many pieces that the first record only says who knows the rest.
        let mut list = vec![];
        for (kind, from, number) in [(0x10u32, 0u64, 0u64), (0x80, 0, 0), (0x80, 64, 21), (0x80, 69, 20), (0xB0, 0, 20)] {
            let mut one = [0u8; 32];
            one[..4].copy_from_slice(&kind.to_le_bytes());
            one[4] = 32;
            one[8..16].copy_from_slice(&from.to_le_bytes());
            one[16..24].copy_from_slice(&(number | 1 << 48).to_le_bytes());
            list.extend(one);
        }
        let first = record(1, 0, &[resident(0x20, &list), spread(0, &[(64, 5000)])]);
        let others = [(21, record(1, 1 << 48, &[spread(64, &[(2, 100), (3, 90)])])), (20, record(1, 1 << 48, &[spread(69, &[(9, 40)])]))];
        let get = |missing: u32| {
            let (first, others) = (&first, &others);
            pieces(move |n| match n {
                0 => mended(first.clone()),
                n => others.iter().find(|o| o.0 == n && n != missing).and_then(|o| mended(o.1.clone())),
            })
        };
        assert_eq!(get(0), Some(vec![(0, 5000, 64), (64, 100, 2), (66, 90, 3), (69, 40, 9)]));
        assert_eq!(get(21), None);

        // What makes no sense isn't followed.
        assert_eq!(only(&[]), None);
        assert_eq!(only(&[spread(8, &[(4, 100)])]), None, "the start is missing");
        assert_eq!(only(&[spread(0, &[(4, 100), (4, -7)])]), None, "before the drive");
        assert_eq!(only(&[spread(0, &[(-4, 100)])]), None);
        let mut odd = spread(0, &[(4, 100)]);
        for head in [0x01, 0x10, 0x19, 0x91, 0xFF] {
            odd[72] = head;
            assert_eq!(only(&[odd.clone()]), None, "{head:x}");
        }
    }

    #[test]
    fn a_table_in_pieces_is_read_whole() {
        const CLUSTER: usize = 4096;
        let file = std::env::temp_dir().join("stowaway-table-test");
        // 42 records in eleven clusters, the last of which isn't full.
        let mut records = vec![record(0, 0, &[]); 5];
        records.push(record(3, 0, &[named(5, 7, ".", 1)]));
        records.extend((6..42).map(|n| record(1, 0, &[named(5, 7, &format!("file {n}"), 1), data(n << 20, 0, 0, "", 0)])));
        // One is half written, so its two halves don't belong together.
        records[30][1022] ^= 1;
        let pieces = [(0, 50, 4), (4, 7, 1), (5, 30, 6)];
        let mut drive = vec![0xEE; 64 * CLUSTER];
        for (at, place, n) in pieces {
            for i in (at * 4..(at + n) * 4).filter(|i| *i < 42) {
                let to = place * CLUSTER + (i - at * 4) * 1024;
                drive[to..to + 1024].copy_from_slice(&records[i]);
            }
        }
        std::fs::write(&file, &drive).unwrap();
        let open = || OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(&file).map_err(|_| "no");
        let pieces = pieces.map(|(at, place, n)| (at as u64, place as u64, n as u64));
        let shape = Shape { record: 1024, length: 42 * 1024, cluster: CLUSTER as u64 };
        let again = |n: u32, part: &mut Part| {
            assert_eq!(n, 30);
            let mut whole = record(1, 0, &[named(5, 7, "file 30", 1), data(30 << 20, 0, 0, "", 0)]);
            mend(&mut whole).and_then(|()| read_record(n, &whole, part)).unwrap();
        };
        for threads in [1, 2, 8] {
            let p = Progress::default();
            let parts = read_table(open, &pieces, &shape, threads, again, &p).unwrap();
            let index = Tree::new(42, parts).unwrap().build("X:", &p);
            assert_eq!((index.len(), index.size(0)), (37, (6..42u64).sum::<u64>() << 20));
            assert_eq!(p.files.load(Relaxed), 36);
        }
        let p = Progress::default();
        let refused = |pieces: &[Piece], shape: &Shape| read_table(open, pieces, shape, 2, again, &p).err();
        assert_eq!(refused(&pieces[..2], &shape), Some("a part of its table is missing"));
        assert_eq!(refused(&[(0, 60, 11)], &shape), Some("it can't be read"));
        assert_eq!(refused(&[(0, u64::MAX / 4, 11)], &shape), Some("it can't be read"));
        assert!(refused(&pieces, &Shape { record: 4096, length: 42 * 1024, cluster: 512 }).is_some());
        std::fs::remove_file(&file).unwrap();
    }

    /// Whether the quick way works on the drives of this PC, and how much
    /// quicker it is than asking for each record, which depends on the drive.
    /// Needs an administrator:
    /// `cargo test --release -- --ignored fast_as_administrator --nocapture` in
    /// an administrator's terminal.
    #[test]
    #[ignore]
    fn fast_as_administrator() {
        for drive in crate::scan::drives() {
            let open = || File::open(format!(r"\\.\{}", drive.letter)).map_err(|_| "it can't be opened");
            let Some((volume, shape)) = open().ok().and_then(|v| shape(&v).map(|shape| (v, shape))) else { continue };
            let (p, count) = (Progress::default(), (shape.length / shape.record) as u32);
            for quick in [true, false, true, false] {
                let start = std::time::Instant::now();
                let parts = if quick { read_all(&drive.letter, &volume, &shape, &p) } else { ask_for_records(open, count, shape.record, rayon::current_num_threads(), &p) };
                let names = parts.map(|parts| parts.iter().map(|part| part.names.len()).sum::<usize>());
                println!("{} {count} records, {names:?} names, all at once: {quick}, {:?}", drive.letter, start.elapsed());
            }
            println!("{} has no moving parts: {}", drive.letter, scan::is_quick(&drive.letter));
            for _ in 0..3 {
                let p = Progress::default();
                let start = std::time::Instant::now();
                let done = scan(&drive.letter, &p);
                println!("{} {:?} {} entries in {:?}", drive.letter, done, p.index.lock().unwrap().len(), start.elapsed());
            }
        }
    }

    /// `cargo test -- --ignored agrees` in an administrator's terminal. Started
    /// from a Store app, Windows shows that app's own files in a second place,
    /// and the ordinary scan then finds those there too.
    #[test]
    #[ignore]
    fn agrees_with_the_ordinary_scan() {
        use std::collections::{HashMap, HashSet};
        for drive in crate::scan::drives() {
            // Files come and go meanwhile, so this way goes both before and
            // after: what is in neither of those was missed.
            let mut scans = vec![];
            for way in ["this", "ordinary", "this"] {
                let p = Progress::default();
                let start = std::time::Instant::now();
                if way == "ordinary" {
                    crate::scan::scan(&drive.letter, &p);
                } else if let Err(why) = scan(&drive.letter, &p) {
                    println!("{} can't be read this way: {why}", drive.letter);
                    break;
                }
                let index = p.index.lock().unwrap();
                let all = index.tree();
                println!("{} {way}: {} files, {} MB in {:?}, {} refused", drive.letter, all.files, all.size >> 20, start.elapsed(), p.denied.load(Relaxed));
                let files: HashMap<String, (u64, bool)> = (1..index.len())
                    .filter(|i| !index.folder(*i))
                    .map(|i| (index.path(i), (index.size(i), index.counts(i))))
                    .collect();
                scans.push(files);
            }
            let [before, ordinary, after] = &scans[..] else { continue };
            println!("   used {} MB", (drive.total - drive.free) >> 20);
            let show = |what: &str, found: Vec<&String>| {
                println!("   {what}: {}", found.len());
                let mut places: HashMap<String, usize> = HashMap::new();
                for path in &found {
                    let parts: Vec<&str> = path.split('\\').collect();
                    *places.entry(parts[..parts.len().saturating_sub(1).min(7)].join("\\")).or_default() += 1;
                }
                let mut places: Vec<_> = places.into_iter().collect();
                places.sort_by_key(|p| std::cmp::Reverse(p.1));
                places.iter().take(12).for_each(|(place, n)| println!("      {n} in {place}"));
            };
            let here: HashSet<&String> = before.keys().chain(after.keys()).collect();
            show("missed by this", ordinary.keys().filter(|f| !here.contains(f)).collect());
            show("missed by the ordinary scan", before.keys().filter(|f| after.contains_key(*f) && !ordinary.contains_key(*f)).collect());
            show("counted under another name", ordinary.iter().filter(|(f, o)| before.get(*f).is_some_and(|b| b.1 != o.1)).map(|f| f.0).collect());
            show("another size, though the same before and after", ordinary.iter()
                .filter(|(f, o)| o.1 && before.get(*f).is_some_and(|b| b.1 && b.0.abs_diff(o.0) > 16 << 10 && after.get(*f) == Some(b)))
                .map(|f| f.0).collect());
        }
    }
}
