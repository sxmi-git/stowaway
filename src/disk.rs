//! What Windows says about drives, and about what is in a folder.

use crate::index::Entry;
use crate::scan::{Drive, KEEP_FILE, SECTOR};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// What is between two folders in a path.
pub const SEP: char = '\\';

/// Looking up what a shrunk file takes up is slow, and for thousands of files
/// this small it makes no difference anyone could see.
const TINY: u64 = 16 << 10;

/// OneDrive and similar: the file is listed here but its contents are online.
pub const ONLINE_ONLY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
/// Not `OFFLINE`: anybody can set that by hand on a file that is here.
const COMES_WHEN_OPENED: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
const SQUEEZED: u32 = FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE;

/// The \\?\ prefix lets Windows accept paths longer than 260 characters.
pub fn long(path: &str) -> PathBuf {
    let path = path.trim_end_matches('\\');
    PathBuf::from(if path.ends_with(':') {
        format!(r"\\?\{path}\")
    } else {
        format!(r"\\?\{path}")
    })
}

/// The drive that a path is on.
pub fn drive_of(path: &str) -> &str {
    path.get(..2).unwrap_or(path)
}

/// Whether this is a drive, and not a folder on one.
pub fn whole(path: &str) -> bool {
    path.len() == 2
}

/// Windows doesn't know every folder on every PC.
pub fn is_place(path: &str) -> bool {
    !path.is_empty()
}

/// A folder can be a link. What it shows is deleted by where it really is.
pub fn real(base: &str) -> String {
    let base = base.trim_end_matches('\\');
    let real = fs::canonicalize(long(base)).ok().filter(|_| !whole(base)).map(|real| crate::delete::plain(&real));
    let real = real.filter(|real| real.as_bytes().get(1) == Some(&b':'));
    real.as_deref().unwrap_or(base).trim_end_matches('\\').to_string()
}

/// What to call it on the page.
pub fn called(base: &str) -> String {
    base.to_string()
}

/// The rules only fit what has a letter, which folders on a network don't.
pub fn problem_with(folder: &str) -> Option<&'static str> {
    let lettered = folder.as_bytes().get(1) == Some(&b':');
    (!lettered).then_some("Choose a folder on a drive that has a letter, such as C:.")
}

/// What a drive is remembered by in the settings, and the way back.
pub fn sign_of(drive: &Drive) -> Option<char> {
    drive.letter.chars().next()
}

pub fn signed(sign: char) -> String {
    format!("{sign}:")
}

/// Only NTFS gives every file a number that no other has.
pub fn numbered(root: &str) -> bool {
    volume(drive_of(root)).1 == "NTFS"
}

/// What notes about a drive are kept under.
pub fn kept_as(drive: &Drive) -> String {
    let letter = &drive.letter[..1];
    // The next drive to be plugged in gets the same letter.
    if drive.fixed { letter.into() } else { format!("{letter} {:08X}", volume(&drive.letter).2) }
}

/// Whether what is in a folder isn't written down, only how large it is.
pub fn is_private(_: &str) -> bool {
    false
}

/// Tells files that are Windows' own, and those in the Recycle Bin. By their
/// paths in lower case.
pub fn not_ours() -> impl Fn(&str) -> bool {
    let windows = format!("{}\\", crate::system::windows_folder().to_lowercase());
    move |path| path.starts_with(&windows) || path.contains(":\\$recycle.bin\\")
}

/// Windows counts tenths of a microsecond from 1601.
pub fn seconds(filetime: u64) -> u32 {
    (filetime / 10_000_000).saturating_sub(11_644_473_600).min(u32::MAX as u64) as u32
}

/// When something was last changed.
pub fn written(meta: &fs::Metadata) -> u32 {
    seconds(meta.last_write_time())
}

/// Reading a file that is only online would download it.
pub fn is_here(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & ONLINE_ONLY == 0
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
    pub fn whole_name(&self) -> OsString {
        OsString::from_wide(self.name)
    }

    /// A folder lists itself as a dot.
    pub fn is_itself(&self) -> bool {
        self.name == [b'.' as u16]
    }

    pub fn when(&self) -> u32 {
        seconds(self.time)
    }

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
        // It takes up less than its length, so it has been shrunk. Usually
        // Windows says how much room is left of it. If not, that is looked up.
        let shrunk = self.attributes & SQUEEZED != 0 && self.room != 0;
        let unsure = size > TINY && !shrunk && (self.room < size || self.attributes & (SQUEEZED | FILE_ATTRIBUTE_OFFLINE) != 0);
        let size = if shrunk { size.min(self.room) } else { size };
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
pub fn on_disk(path: &Path, meta: &fs::Metadata) -> u64 {
    squeezed(path, meta.file_size(), meta.file_attributes())
}

pub fn squeezed(path: &Path, size: u64, attributes: u32) -> u64 {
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

/// How many folders to list at the same time. That is more than there are cores,
/// because nearly all of the time they wait for the drive. Drives of every kind
/// are quicker when they can choose what to do next, and most look at 32.
pub fn at_once() -> usize {
    32
}

/// Where a folder's own record is on the drive, by its number. The upper part
/// only says how often that one was used.
pub fn place_of(id: u64) -> u64 {
    id & 0xFFFF_FFFF_FFFF
}

/// Whether the drive a path is on has no moving parts, so that it can be read in
/// many places at once. One that doesn't say is taken for one that has.
pub fn is_quick(path: &str) -> bool {
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const SEEK_PENALTY: u32 = 7;
    let path = path.trim_start_matches(r"\\?\");
    let Some(letter) = path.get(..2) else { return false };
    // Access 0: only asks about the drive, which anyone may do.
    let Ok(volume) = fs::OpenOptions::new().access_mode(0).open(format!(r"\\.\{letter}")) else { return false };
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
    ok != 0 && got >= 9 && answer[2] & 0xFF == 0
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn read_at(file: &fs::File, block: &mut [u8], at: u64) -> io::Result<usize> {
    file.seek_read(block, at)
}

/// How many files to read at the same time from the drive a path is on. More
/// than a few only slow down a disk with moving parts.
pub fn readers(path: &str) -> usize {
    if is_quick(path) { rayon::current_num_threads().clamp(4, 8) } else { 2 }
}

/// For reading all of a large file once, past the memory that Windows keeps for
/// recent files: it would take time to copy everything there, and push out what
/// somebody is working with. That wants whole sectors, see `SECTOR`. A drive
/// with larger ones is read as usual.
pub fn open_whole(path: &Path) -> io::Result<fs::File> {
    #[repr(align(4096))]
    struct Sector([u8; SECTOR]);
    let open = |flags| fs::OpenOptions::new().read(true).custom_flags(flags).open(path);
    let past = open(FILE_FLAG_NO_BUFFERING).and_then(|file| read_at(&file, &mut Sector([0; SECTOR]).0, 0).map(|_| file));
    past.or_else(|_| open(FILE_FLAG_SEQUENTIAL_SCAN))
}

/// The same for every name of a file.
pub fn identity(file: &fs::File) -> Option<(u64, u64)> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    (ok != 0).then_some((info.dwVolumeSerialNumber as u64, (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{Progress, scan};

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
    fn what_windows_shrank_needs_no_second_look() {
        let file = std::env::temp_dir().join("stowaway-room-test").join("dull.txt");
        let dir = file.parent().unwrap();
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
        fs::write(&file, vec![b'a'; 3 << 20]).unwrap();
        let did = crate::guard::silently("compact").arg("/c").arg(&file).output().unwrap();
        // Not every drive can do that.
        let (meta, mut seen) = (fs::metadata(&file).unwrap(), None);
        if did.status.success() && meta.file_attributes() & FILE_ATTRIBUTE_COMPRESSED != 0 {
            look(dir, &mut vec![], &mut |e| seen = e.entry().or(seen)).unwrap();
            let seen = seen.unwrap();
            assert!(!seen.unsure && seen.size < 1 << 20, "{}", seen.size);
            assert_eq!(Some(seen.size), shrunk_size(&file));
        }
        fs::remove_dir_all(dir).unwrap();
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
}
