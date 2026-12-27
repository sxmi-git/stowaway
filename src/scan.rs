//! Walks a drive or folder and adds up what each part really takes up. Read only.

use crate::index::{Entry, Index, List, seconds};
use rayon::prelude::*;
use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// Files smaller than this are added to their folder and not kept by name.
pub const KEEP_FILE: u64 = 1 << 20;

/// Looking up what a shrunk file takes up is slow, and for thousands of files
/// this small it makes no difference anyone could see.
const TINY: u64 = 16 << 10;

/// Nothing real is nested this deep. The limit stops a folder made to be
/// endless from using up the stack.
pub const DEEPEST: usize = 400;

/// OneDrive and similar: the file is listed here but its contents are online.
pub const ONLINE_ONLY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
/// Not `OFFLINE`: anybody can set that by hand on a file that is here.
const COMES_WHEN_OPENED: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
const SQUEEZED: u32 = FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE;

#[derive(Default, Debug)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub is_file: bool,
    /// Deleted since. It keeps its place, because others are found by theirs.
    pub gone: bool,
    pub kids: Vec<Node>,
}

impl Node {
    /// Brings the tree up to date after a deletion. `path` is where that was,
    /// `was` the size and number of files it had, and `now` what is left.
    /// Returns how much less there is, which every folder around it loses too.
    pub fn cut(&mut self, path: &[String], was: (u64, u64), now: Option<Node>) -> (i64, i64) {
        let old = (self.size, self.files);
        if let Some((name, rest)) = path.split_first() {
            let kid = self.kids.iter_mut().find(|k| !k.gone && k.name.to_lowercase() == *name);
            let lost = match kid {
                Some(kid) => kid.cut(rest, was, now),
                // Too small to be here by name, so it is in the total only.
                None => {
                    let named = self.kids.iter().fold((0, 0), |n, k| (n.0 + k.size, n.1 + k.files));
                    let now = now.map_or((0, 0), |n| (n.size, n.files));
                    (was.0.saturating_sub(now.0).min(self.size - named.0) as i64,
                     was.1.saturating_sub(now.1).min(self.files - named.1) as i64)
                }
            };
            self.size = self.size.wrapping_add_signed(-lost.0);
            self.files = self.files.wrapping_add_signed(-lost.1);
            return lost;
        }
        match now {
            Some(now) => (self.size, self.files, self.kids) = (now.size, now.files, now.kids),
            None => (self.size, self.files, self.kids, self.gone) = (0, 0, vec![], true),
        }
        (old.0 as i64 - self.size as i64, old.1 as i64 - self.files as i64)
    }
}

#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    /// Folders Windows would not let us open.
    pub denied: AtomicU64,
    pub stop: AtomicBool,
    /// Everything that was seen. The scan's result is worked out from this.
    pub index: Mutex<Index>,
}

/// The \\?\ prefix lets Windows accept paths longer than 260 characters.
pub fn long(path: &str) -> PathBuf {
    let path = path.trim_end_matches('\\');
    PathBuf::from(if path.ends_with(':') {
        format!(r"\\?\{path}\")
    } else {
        format!(r"\\?\{path}")
    })
}

/// Fills `p.index`. `root` is a drive such as `C:` or the full path of a folder.
pub fn scan(root: &str, p: &Progress) {
    // Only NTFS gives every file a number that no other has.
    let numbered = root.get(..2).is_some_and(|drive| volume(drive).1 == "NTFS");
    *p.index.lock().unwrap() = Index::new(root, numbered);
    walk(&long(root), 0, 0, p);
    let mut index = std::mem::take(&mut *p.index.lock().unwrap());
    index.settle(1, &p.stop);
    p.bytes.store(index.size(0), Relaxed);
    *p.index.lock().unwrap() = index;
}

/// Adds what is in a folder to an index that already has the folder itself.
pub fn walk_into(path: &Path, number: u32, p: &Progress) {
    walk(path, number, 0, p);
}

/// Kept from one folder to the next, so nothing is set aside again each time.
#[derive(Default)]
struct Desk {
    listing: Vec<u64>,
    list: List,
}

thread_local!(static DESK: Cell<Option<Box<Desk>>> = const { Cell::new(None) });

/// `number` is the folder in the index.
fn walk(path: &Path, number: u32, depth: usize, p: &Progress) {
    if p.stop.load(Relaxed) {
        return;
    }
    let mut desk = DESK.take().unwrap_or_default();
    let Desk { listing, list } = &mut *desk;
    list.clear();
    let mut folders: Vec<(OsString, u32)> = Vec::new();
    let (mut bytes, mut files) = (0, 0);
    let mut each = |e: Listed| {
        let Some(entry) = e.entry() else { return };
        if entry.folder {
            folders.push((OsString::from_wide(e.name), list.len() as u32));
        } else {
            bytes += entry.size;
            files += 1;
        }
        list.push(e.letters(), entry);
    };
    let read = if depth < DEEPEST { look(path, listing, &mut each) } else { Err(io::Error::other("too deep")) };
    if read.is_err() {
        p.denied.fetch_add(1, Relaxed);
    }
    p.bytes.fetch_add(bytes, Relaxed);
    p.files.fetch_add(files, Relaxed);
    let first = if list.len() > 0 { p.index.lock().unwrap().add(number, list) } else { 0 };
    // Put back first: the folders inside want to use it too.
    DESK.set(Some(desk));
    folders
        .into_par_iter()
        .for_each(|(name, i)| walk(&path.join(&name), first + i, depth + 1, p));
}

/// One thing in a folder, as Windows lists it.
pub struct Listed<'a> {
    pub name: &'a [u16],
    pub attributes: u32,
    pub link: bool,
    pub size: u64,
    /// The space set aside for it on the drive.
    room: u64,
    pub time: u64,
    id: u64,
}

impl Listed<'_> {
    /// `None` for what isn't counted.
    pub fn entry(&self) -> Option<Entry> {
        // Links and junctions point at something counted elsewhere.
        if self.link || self.name == [b'.' as u16] || self.name == [b'.' as u16; 2] {
            return None;
        }
        let folder = self.attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        // Listing an online-only folder would make OneDrive download it.
        if folder && self.attributes & FILE_ATTRIBUTE_RECALL_ON_OPEN != 0 {
            return None;
        }
        let size = if folder || self.attributes & COMES_WHEN_OPENED != 0 { 0 } else { self.size };
        // It takes up less than its length, so it has been shrunk.
        let unsure = size > TINY && (self.room < size || self.attributes & (SQUEEZED | FILE_ATTRIBUTE_OFFLINE) != 0);
        Some(Entry { size, time: seconds(self.time), folder, unsure, id: self.id })
    }

    pub fn letters(&self) -> impl Iterator<Item = char> {
        char::decode_utf16(self.name.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'))
    }
}

/// Tags with this bit stand for something elsewhere.
const POINTS_ELSEWHERE: u32 = 0x2000_0000;

/// Lists a folder in as few requests as possible.
pub fn look(path: &Path, buffer: &mut Vec<u64>, each: &mut dyn FnMut(Listed)) -> io::Result<()> {
    let folder = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | SYNCHRONIZE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    list(&folder, path, buffer, each)
}

/// The same for a folder that is open already.
pub fn list(folder: &fs::File, path: &Path, buffer: &mut Vec<u64>, each: &mut dyn FnMut(Listed)) -> io::Result<()> {
    const NO_MORE_FILES: i32 = 18;
    const NOT_FOUND: i32 = 2;
    buffer.resize(16 << 10, 0);
    let mut started = false;
    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(
                folder.as_raw_handle() as _,
                FileIdBothDirectoryInfo,
                buffer.as_mut_ptr() as _,
                (buffer.len() * 8) as u32,
            )
        };
        if ok == 0 {
            let problem = io::Error::last_os_error();
            return match problem.raw_os_error() {
                Some(NO_MORE_FILES | NOT_FOUND) => Ok(()),
                // Some drives made by programs only know the older way.
                _ if !started => look_simply(path, each),
                _ => Err(problem),
            };
        }
        started = true;
        read_listing(buffer, each);
    }
}

/// Windows never makes a name with these in it, but a drive that somebody has
/// prepared can have one, and as part of a path it would lead somewhere else.
pub fn possible(name: &[u16]) -> bool {
    !name.iter().any(|c| [0, b'/' as u16, b'\\' as u16].contains(c))
}

/// Reads FILE_ID_BOTH_DIR_INFO: eight bytes at a time, then the name.
fn read_listing(words: &[u64], each: &mut dyn FnMut(Listed)) {
    const HEAD: usize = 13;
    let mut at = 0;
    while let Some(w) = words.get(at..at + HEAD) {
        let (attributes, length) = (w[7] as u32, (w[7] >> 32) as usize / 2);
        let Some(text) = words.get(at + HEAD..at + HEAD + length.div_ceil(4)) else { return };
        // Four letters to a word, and looking at them that way is always sound.
        let (_, letters, _) = unsafe { text.align_to::<u16>() };
        let name = &letters[..length];
        let next = w[0] as u32 as usize / 8;
        if possible(name) {
            each(Listed {
                name,
                attributes,
                link: attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && w[8] as u32 & POINTS_ELSEWHERE != 0,
                size: w[5],
                room: w[6],
                time: w[3],
                id: w[12],
            });
        }
        if next < HEAD {
            return;
        }
        at += next;
    }
}

fn look_simply(path: &Path, each: &mut dyn FnMut(Listed)) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let Ok(meta) = entry.metadata() else { continue };
        let name: Vec<u16> = entry.file_name().encode_wide().collect();
        if !possible(&name) {
            continue;
        }
        each(Listed {
            name: &name,
            attributes: meta.file_attributes(),
            link: meta.file_type().is_symlink(),
            size: meta.file_size(),
            // Unknown, so the larger ones are looked up.
            room: if meta.file_size() >= KEEP_FILE { 0 } else { u64::MAX },
            time: meta.last_write_time(),
            id: 0,
        });
    }
    Ok(())
}

/// What a file takes up, which is less than its length when it is compressed.
pub fn on_disk(path: &Path, size: u64, attributes: u32) -> u64 {
    if attributes & COMES_WHEN_OPENED != 0 {
        return 0;
    }
    // Files shrunk in place carry no mark, so the larger ones are looked up.
    let marked = attributes & (SQUEEZED | FILE_ATTRIBUTE_OFFLINE) != 0;
    if marked || size >= KEEP_FILE {
        return shrunk_size(path).filter(|found| marked || *found < size).unwrap_or(size);
    }
    size
}

pub fn shrunk_size(path: &Path) -> Option<u64> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut high = 0u32;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    (low != u32::MAX).then_some((high as u64) << 32 | low as u64)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Drive {
    pub letter: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
    /// Built in, not one that gets pulled out.
    pub fixed: bool,
}

pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| drive(&format!("{}:", (b'A' + i) as char)))
        .collect()
}

pub fn drive(letter: &str) -> Option<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let root = wide(&format!("{letter}\\"));
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    if !matches!(kind, REMOVABLE | FIXED) {
        return None;
    }
    let (mut total, mut free) = (0u64, 0u64);
    let ok = unsafe {
        GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free)
    };
    if ok == 0 || total == 0 {
        return None;
    }
    Some(Drive { letter: letter.to_string(), label: volume(letter).0, total, free, fixed: kind == FIXED })
}

/// The name of a drive, its file system, such as NTFS, and the number it got
/// when it was formatted.
pub fn volume(letter: &str) -> (String, String, u32) {
    let root = wide(&format!("{letter}\\"));
    let (mut label, mut system, mut number) = ([0u16; 261], [0u16; 261], 0);
    unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut number,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    let text = |b: &[u16]| {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
    };
    (text(&label), text(&system), number)
}

/// How many files to read at the same time from the drive a path is on. More
/// than a few only slow down a disk with moving parts.
pub fn readers(path: &str) -> usize {
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const SEEK_PENALTY: u32 = 7;
    let path = path.trim_start_matches(r"\\?\");
    let Some(letter) = path.get(..2) else { return 2 };
    // Access 0: only asks about the drive, which anyone may do.
    let Ok(volume) = fs::OpenOptions::new().access_mode(0).open(format!(r"\\.\{letter}")) else { return 2 };
    let question = [SEEK_PENALTY, 0, 0];
    let mut answer = [0u32; 3];
    let mut got = 0;
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle() as _,
            IOCTL_STORAGE_QUERY_PROPERTY,
            question.as_ptr() as _,
            size_of_val(&question) as u32,
            answer.as_mut_ptr() as _,
            size_of_val(&answer) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    // Version, size, and one byte that says whether the disk has to seek.
    if ok != 0 && got >= 9 && answer[2] & 0xFF == 0 { rayon::current_num_threads().clamp(4, 8) } else { 2 }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_deletion_reaches_every_folder_around_it() {
        let node = |name: &str, size, files, kids| Node { name: name.into(), size, files, is_file: files == 1, gone: false, kids };
        let mut root = node("", 100, 20, vec![
            node("Films", 70, 5, vec![node("a.mkv", 40, 1, vec![]), node("B.mkv", 25, 1, vec![])]),
            node("Other", 20, 10, vec![]),
        ]);
        let path = |p: &str| p.split('\\').map(String::from).collect::<Vec<_>>();
        assert_eq!(root.cut(&path(r"films\b.mkv"), (25, 1), None), (25, 1));
        assert_eq!((root.size, root.files, root.kids[0].size, root.kids[0].files), (75, 19, 45, 4));
        assert!(root.kids[0].kids[1].gone && root.kids[0].kids[0].size == 40);
        // Too small to be listed, and never more than there was.
        assert_eq!(root.cut(&path(r"films\tiny.txt"), (3, 1), None), (3, 1));
        assert_eq!(root.cut(&path(r"films\large.txt"), (99, 1), None), (2, 1));
        // Part of it is left, and more than there was at the scan.
        assert_eq!(root.cut(&path("other"), (20, 10), Some(node("", 24, 11, vec![]))), (-4, -1));
        assert_eq!((root.size, root.files, root.kids[1].size), (74, 18, 24));
        assert_eq!(root.kids[1].name, "Other");
        assert_eq!(root.cut(&path("films"), (40, 2), None), (40, 2));
        assert_eq!((root.size, root.files), (34, 16));
        // The same name again, once the first is gone.
        assert_eq!(root.cut(&path("films"), (0, 0), None), (0, 0));
    }

    use super::*;

    #[test]
    fn adds_up_a_real_folder() {
        let dir = std::env::temp_dir().join("stowaway-scan-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("inner/none")).unwrap();
        fs::write(dir.join("a.BIN"), vec![1u8; 3000]).unwrap();
        fs::write(dir.join("inner/b.bin"), vec![1u8; 2 << 20]).unwrap();
        // A second name for the same file takes up nothing more.
        fs::hard_link(dir.join("inner/b.bin"), dir.join("inner/none/again.bin")).unwrap();
        // A link back to the top must not be followed round and round.
        let _ = crate::guard::silently("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(dir.join("loop"))
            .arg(&dir)
            .output();

        let p = Progress::default();
        scan(dir.to_str().unwrap(), &p);
        let index = p.index.lock().unwrap();
        let node = index.tree();
        assert_eq!(node.size, 3000 + (2 << 20));
        assert_eq!(node.files, 3);
        let types = index.types();
        assert_eq!(types, [("bin".to_string(), 3000 + (2 << 20), 3)]);
        assert_eq!(node.kids.len(), 1);
        let inner: Vec<_> = node.kids[0].kids.iter().map(|k| (k.name.as_str(), k.size, k.files)).collect();
        assert_eq!(inner, [("b.bin", 2 << 20, 1), ("none", 0, 1)]);
        fs::remove_dir(dir.join("loop")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn both_ways_of_listing_agree() {
        let dir = std::env::temp_dir().join("stowaway-listing-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Folder")).unwrap();
        // Enough to need several requests.
        for i in 0..1500 {
            fs::write(dir.join(format!("Grüße, a file with quite a long name {i}.txt")), vec![0; i]).unwrap();
        }
        let mut found = [vec![], vec![]];
        let row = |e: Listed| (String::from_utf16_lossy(e.name), e.attributes, e.size, e.time, e.link);
        look(&dir, &mut vec![], &mut |e| found[0].push(row(e))).unwrap();
        look_simply(&dir, &mut |e| found[1].push(row(e))).unwrap();
        found[0].retain(|e| e.0 != "." && e.0 != "..");
        found.iter_mut().for_each(|f| f.sort());
        assert_eq!(found[0].len(), 1501);
        assert!(found[0] == found[1]);
        assert!(look(&dir.join("missing"), &mut vec![], &mut |_| ()).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_listings_are_survived() {
        let count = |words: &[u64]| {
            let mut n = 0;
            read_listing(words, &mut |_| n += 1);
            n
        };
        let mut one = vec![0u64; 14];
        one[7] = 8 << 32;
        one[13] = 0x0061_0062_0063_0064;
        assert_eq!(count(&one), 1);
        // Names that would lead somewhere else in a path.
        for odd in [0x0061_005C_0063_0064, 0x0061_0062_002F_0064, 0x0000_0062_0063_0064] {
            one[13] = odd;
            assert_eq!(count(&one), 0, "{odd:x}");
        }
        one[13] = 0x0061_0062_0063_0064;
        assert_eq!(count(&one[..13]), 0);
        one[7] = u64::MAX;
        assert_eq!(count(&one), 0);
        one[7] = 0;
        for next in [1, 8, 104, u64::MAX] {
            one[0] = next;
            assert_eq!(count(&one), 1);
        }
        assert_eq!(count(&[]), 0);
    }

    #[test]
    fn drives_keep_their_slash() {
        assert!((2..=8).contains(&readers("C:")) && readers("") == 2 && readers("é") == 2);
        assert_eq!(long("C:"), PathBuf::from(r"\\?\C:\"));
        assert_eq!(long(r"C:\"), PathBuf::from(r"\\?\C:\"));
        assert_eq!(long(r"C:\a\"), PathBuf::from(r"\\?\C:\a"));
    }

    /// How long a real drive takes: cargo test --release how_fast -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_fast() {
        let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();
        for d in drives() {
            for _ in 0..2 {
                let p = Progress::default();
                let start = std::time::Instant::now();
                scan(&d.letter, &p);
                let all = start.elapsed();
                let index = p.index.lock().unwrap();
                let node = index.tree();
                let types = index.types().len();
                println!(
                    "{} {} files, {} MB of {} used, in {all:?}, and {:?} for the tree and {types} types",
                    d.letter, node.files, node.size >> 20, (d.total - d.free) >> 20, start.elapsed() - all
                );
                for k in node.kids.iter().take(9) {
                    println!("   {} {} files {} MB", k.name, k.files, k.size >> 20);
                }
                for text in ["", "e", "readme", "*.dll", "video:", "path:steam", "size:>1gb", "zqzq"] {
                    let start = std::time::Instant::now();
                    let mut hits: Vec<_> = crate::query::Query::read(text, 0).unwrap().find(&index).into_iter().map(|i| (0, i)).collect();
                    let (all, found) = (hits.len(), start.elapsed());
                    crate::query::first(&[&index], &mut hits, crate::query::Order::Name, false, 400);
                    println!("   {text:12} {all:8} in {found:?}, {:?} with sorting", start.elapsed());
                }
            }
        }
    }
}
