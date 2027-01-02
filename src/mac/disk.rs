//! What macOS says about drives, and about what is in a folder.
//!
//! A Mac starts from several volumes that look like one. Most of what is there
//! is on one of them, which can also be found under `/System/Volumes/Data`, so
//! everything there would be counted twice. See `belongs`.

use crate::index::Entry;
use crate::scan::Drive;
use libc::{c_int, c_void};
use objc2_foundation::{NSArray, NSNumber, NSString, NSURL, NSURLVolumeIsInternalKey};
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What is between two folders in a path.
pub const SEP: char = '/';

/// Where the other drives are.
const VOLUMES: &str = "/Volumes/";
/// Where most of the drive that the Mac starts from is as well.
const DATA: &str = "/System/Volumes/Data";
/// iCloud Drive and similar: the file is listed here but its contents are
/// online.
const ONLINE_ONLY: u32 = 0x4000_0000;

/// The path to ask macOS about. The drive the Mac starts from has no name.
pub fn long(path: &str) -> PathBuf {
    let path = path.trim_end_matches('/');
    PathBuf::from(if path.is_empty() { "/" } else { path })
}

/// The drive that a path is on: nothing for the one the Mac starts from, and
/// `/Volumes/Name` for others.
pub fn drive_of(path: &str) -> &str {
    let other = path.get(..VOLUMES.len()).is_some_and(|start| start.eq_ignore_ascii_case(VOLUMES));
    if !other || path.len() == VOLUMES.len() {
        return &path[..0];
    }
    let end = path[VOLUMES.len()..].find('/').map_or(path.len(), |at| VOLUMES.len() + at);
    &path[..end]
}

/// Whether this is a drive, and not a folder on one.
pub fn whole(path: &str) -> bool {
    path == drive_of(path)
}

pub fn is_place(_: &str) -> bool {
    true
}

/// The path as people know it, without the second way there is to it.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    let rest = text.strip_prefix(DATA).filter(|rest| rest.is_empty() || rest.starts_with('/'));
    rest.unwrap_or(&text).trim_end_matches('/').to_string()
}

/// A folder can be a link. What it shows is deleted by where it really is.
pub fn real(base: &str) -> String {
    fs::canonicalize(long(base)).map_or_else(|_| base.trim_end_matches('/').to_string(), |real| plain(&real))
}

/// The name of the drive the Mac starts from. There is a link with that name
/// among the other drives.
fn first_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let links = fs::read_dir(VOLUMES).into_iter().flatten().flatten();
        let mut names = links.filter(|e| fs::read_link(e.path()).is_ok_and(|to| to == Path::new("/")));
        names.next().map_or("Macintosh HD".into(), |e| e.file_name().to_string_lossy().into_owned())
    })
}

/// What to call it on the page.
pub fn called(base: &str) -> String {
    match base {
        "" => first_name().to_string(),
        _ if whole(base) => base[VOLUMES.len()..].to_string(),
        _ => base.to_string(),
    }
}

pub fn problem_with(_: &str) -> Option<&'static str> {
    None
}

/// What a drive is remembered by in the settings, and the way back. Only the
/// one the Mac starts from is always there.
pub fn sign_of(drive: &Drive) -> Option<char> {
    drive.letter.is_empty().then_some('/')
}

pub fn signed(_: char) -> String {
    String::new()
}

/// Every file has a number here, and those with several names say so.
pub fn numbered(_: &str) -> bool {
    true
}

/// What notes about a drive are kept under.
pub fn kept_as(drive: &Drive) -> String {
    if drive.letter.is_empty() {
        return "First".into();
    }
    // Another drive can have the same name.
    let name: String = drive.label.chars().take(60).map(|c| if c == '/' { ':' } else { c }).collect();
    format!("{name} {:X}", drive.total)
}

/// Whether what is in a folder isn't written down, only how large it is. macOS
/// doesn't let other programs look in there, so Stowaway doesn't leave what it
/// saw where they can read it.
pub fn is_private(path: &str) -> bool {
    const IN_HOME: [&str; 24] = [
        "Desktop", "Documents", "Downloads", ".Trash", "Pictures/Photos Library.photoslibrary",
        "Library/Mail", "Library/Messages", "Library/Safari", "Library/Containers", "Library/Group Containers",
        "Library/Daemon Containers", "Library/Mobile Documents", "Library/CloudStorage", "Library/Cookies",
        "Library/HTTPStorages", "Library/Calendars", "Library/Reminders", "Library/HomeKit", "Library/Suggestions",
        "Library/Metadata", "Library/Application Support/AddressBook", "Library/Application Support/CallHistoryDB",
        "Library/Application Support/MobileSync", "Library/Application Support/com.apple.TCC",
    ];
    static HOME: OnceLock<String> = OnceLock::new();
    let home = HOME.get_or_init(crate::guard::home);
    path.ends_with(".photoslibrary")
        || path.strip_prefix(home.as_str()).and_then(|rest| rest.strip_prefix('/')).is_some_and(|rest| IN_HOME.contains(&rest))
}

/// Folders that look like one file in Finder. What is in them belongs together.
pub fn is_package(name: &str) -> bool {
    const ENDINGS: [&str; 16] = [
        ".app", ".photoslibrary", ".photolibrary", ".musiclibrary", ".tvlibrary", ".imovielibrary", ".fcpbundle",
        ".logicx", ".band", ".framework", ".bundle", ".kext", ".plugin", ".sparsebundle", ".backupbundle", ".xcarchive",
    ];
    ENDINGS.iter().any(|ending| name.len() > ending.len() && name.ends_with(ending))
}

/// Tells files that belong to macOS or an app, and those in the Trash. By
/// their paths in lower case.
pub fn not_ours() -> impl Fn(&str) -> bool {
    let home = crate::guard::home().to_lowercase();
    let theirs = ["library", ".trash"].map(|name| format!("{home}/{name}/"));
    move |path| {
        const SYSTEM: [&str; 6] = ["/system/", "/library/", "/private/", "/bin/", "/sbin/", "/applications/"];
        SYSTEM.iter().any(|start| path.starts_with(start))
            || path.starts_with("/usr/") && !path.starts_with("/usr/local/")
            || theirs.iter().any(|start| path.starts_with(start))
            || path.contains("/.trashes/")
            || path.split('/').rev().skip(1).any(is_package)
    }
}

/// When something was last changed.
pub fn written(meta: &fs::Metadata) -> u32 {
    meta.mtime().clamp(0, u32::MAX as i64) as u32
}

/// Reading a file that is only online would download it.
pub fn is_here(meta: &fs::Metadata) -> bool {
    meta.st_flags() & ONLINE_ONLY == 0
}

/// Has macOS never download anything because Stowaway looks at it.
pub fn stay_offline() {
    const WHAT_IS_ONLINE: c_int = 3;
    const WHOLE_PROGRAM: c_int = 0;
    const LEAVE_IT: c_int = 1;
    unsafe extern "C" {
        fn setiopolicy_np(kind: c_int, scope: c_int, policy: c_int) -> c_int;
    }
    unsafe { setiopolicy_np(WHAT_IS_ONLINE, WHOLE_PROGRAM, LEAVE_IT) };
}

/// One thing in a folder, as macOS lists it.
pub struct Listed<'a> {
    pub name: &'a [u8],
    pub folder: bool,
    pub link: bool,
    /// What it takes up on the drive.
    room: u64,
    time: i64,
    online: bool,
    /// The same for every name of a file that has more than one, or 0.
    id: u64,
}

impl Listed<'_> {
    pub fn whole_name(&self) -> OsString {
        OsStr::from_bytes(self.name).to_os_string()
    }

    pub fn when(&self) -> u32 {
        self.time.clamp(0, u32::MAX as i64) as u32
    }

    /// `None` for what isn't counted.
    pub fn entry(&self) -> Option<Entry> {
        // What a link points at is counted elsewhere, and listing a folder that
        // is only online would download it.
        if self.link || self.folder && self.online {
            return None;
        }
        let size = if self.folder { 0 } else { self.room };
        Some(Entry { size, time: self.when(), folder: self.folder, unsure: false, id: self.id })
    }

    pub fn letters(&self) -> impl Iterator<Item = char> {
        self.name.utf8_chunks().flat_map(|part| part.valid().chars().chain((!part.invalid().is_empty()).then_some('\u{FFFD}')))
    }
}

/// Lists a folder in as few requests as possible.
pub fn look(path: &Path, buffer: &mut Vec<u64>, each: &mut dyn FnMut(Listed)) -> io::Result<()> {
    list(&fs::File::open(path)?, path, buffer, each)
}

/// What to say about each thing. macOS answers in this order.
mod ask {
    pub const NAME: u32 = libc::ATTR_CMN_NAME;
    pub const DEVICE: u32 = libc::ATTR_CMN_DEVID;
    pub const KIND: u32 = libc::ATTR_CMN_OBJTYPE;
    pub const CHANGED: u32 = libc::ATTR_CMN_MODTIME;
    pub const FLAGS: u32 = libc::ATTR_CMN_FLAGS;
    pub const NUMBER: u32 = libc::ATTR_CMN_FILEID;
    pub const PROBLEM: u32 = 0x2000_0000;
    /// About a folder: whether another drive is there.
    pub const DRIVES: u32 = libc::ATTR_DIR_MOUNTSTATUS;
    /// About a file.
    pub const NAMES: u32 = libc::ATTR_FILE_LINKCOUNT;
    pub const ROOM: u32 = libc::ATTR_FILE_ALLOCSIZE;
}

/// The same for a folder that is open already.
pub fn list(folder: &fs::File, path: &Path, buffer: &mut Vec<u64>, each: &mut dyn FnMut(Listed)) -> io::Result<()> {
    buffer.resize(16 << 10, 0);
    let mut about: libc::attrlist = unsafe { std::mem::zeroed() };
    about.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    about.commonattr = libc::ATTR_CMN_RETURNED_ATTRS | ask::NAME | ask::DEVICE | ask::KIND | ask::CHANGED | ask::FLAGS | ask::NUMBER | ask::PROBLEM;
    about.dirattr = ask::DRIVES;
    about.fileattr = ask::NAMES | ask::ROOM;
    let around = path.to_string_lossy();
    let mut each = |listed: Listed, drive: bool| {
        if belongs(&around, listed.name, drive) {
            each(listed)
        }
    };
    // Applications, Users and others there are on another volume. The fast way
    // would tell when the empty places for them were made.
    if around == "/" {
        return look_simply(path, &mut each);
    }
    let mut started = false;
    loop {
        let bytes = buffer.len() * 8;
        let found = unsafe { libc::getattrlistbulk(folder.as_raw_fd(), &raw mut about as *mut c_void, buffer.as_mut_ptr() as *mut c_void, bytes, 0) };
        match found {
            0 => return Ok(()),
            1.. => {
                started = true;
                let (_, bytes, _) = unsafe { buffer.align_to::<u8>() };
                read_listing(bytes, found as usize, &mut each);
            }
            _ => {
                let problem = io::Error::last_os_error();
                match problem.raw_os_error() {
                    Some(libc::EINTR) => {}
                    // Drives of other kinds may only know the older way.
                    Some(libc::ENOTSUP | libc::EINVAL | libc::ENOSYS) if !started => return look_simply(path, &mut each),
                    _ => return Err(problem),
                }
            }
        }
    }
}

/// Reads the numbers of one answer, one after the other.
struct Reading<'a>(&'a [u8]);

impl Reading<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (first, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*first)
    }
    fn small(&mut self) -> Option<u32> {
        self.take().map(u32::from_ne_bytes)
    }
    fn large(&mut self) -> Option<u64> {
        self.take().map(u64::from_ne_bytes)
    }
}

/// Reads what `getattrlistbulk` gave: for each thing how long that is, which of
/// the answers are there, and those.
fn read_listing(mut bytes: &[u8], count: usize, each: &mut dyn FnMut(Listed, bool)) {
    const FOLDER: u32 = 2;
    const LINK: u32 = 5;
    for _ in 0..count {
        let Some(length) = Reading(bytes).small().map(|n| n as usize) else { return };
        let Some(one) = bytes.get(..length).filter(|_| length >= 4) else { return };
        bytes = &bytes[length..];
        let _ = (|| {
            let mut at = Reading(&one[4..]);
            // Common, volume, folder, file and fork.
            let has = [at.small()?, at.small()?, at.small()?, at.small()?, at.small()?];
            let (common, folders, files) = (has[0], has[2], has[3]);
            if common & ask::PROBLEM != 0 && at.small()? != 0 {
                return None;
            }
            // Where the name is, counted from here, and how long with the 0.
            let here = length - at.0.len();
            let (from, long) = (at.small()? as i32, at.small()? as usize);
            let start = here.checked_add_signed(from as isize)?;
            let name = one.get(start..start.checked_add(long.checked_sub(1)?)?)?;
            let device = if common & ask::DEVICE != 0 { at.small()? } else { 0 };
            let kind = if common & ask::KIND != 0 { at.small()? } else { 0 };
            let time = if common & ask::CHANGED != 0 { (at.large()?, at.large()?).0 as i64 } else { 0 };
            let flags = if common & ask::FLAGS != 0 { at.small()? } else { 0 };
            let number = if common & ask::NUMBER != 0 { at.large()? } else { 0 };
            let drive = folders & ask::DRIVES != 0 && at.small()? & libc::DIR_MNTSTATUS_MNTPOINT != 0;
            let names = if files & ask::NAMES != 0 { at.small()? } else { 1 };
            let room = if files & ask::ROOM != 0 { at.large()? } else { 0 };
            if !possible(name) {
                return None;
            }
            // Volumes number their files each for themselves.
            let id = if names > 1 && kind != FOLDER { number ^ (device as u64) << 40 } else { 0 };
            each(Listed { name, folder: kind == FOLDER, link: kind == LINK, room, time, online: flags & ONLINE_ONLY != 0, id }, drive);
            Some(())
        })();
    }
}

fn look_simply(path: &Path, each: &mut dyn FnMut(Listed, bool)) -> io::Result<()> {
    let here = fs::symlink_metadata(path)?.dev();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name();
        if !possible(name.as_bytes()) {
            continue;
        }
        let id = if meta.nlink() > 1 && !meta.is_dir() { meta.ino() ^ meta.dev() << 40 } else { 0 };
        let listed = Listed {
            name: name.as_bytes(),
            folder: meta.is_dir(),
            link: meta.file_type().is_symlink(),
            room: meta.blocks() * 512,
            time: meta.mtime(),
            online: !is_here(&meta),
            id,
        };
        each(listed, meta.is_dir() && meta.dev() != here);
    }
    Ok(())
}

/// A drive that somebody has prepared can have a name with these in it, and as
/// part of a path that would lead somewhere else.
fn possible(name: &[u8]) -> bool {
    !name.is_empty() && name != b"." && name != b".." && !name.contains(&0) && !name.contains(&b'/')
}

/// Whether something in a folder counts as part of it. Other drives don't, but
/// the hidden volumes that the Mac starts from do.
fn belongs(around: &str, name: &[u8], drive: bool) -> bool {
    match around {
        // Everything else in there can be seen from the top as well.
        DATA => {
            const TWICE: [&[u8]; 10] =
                [b"Applications", b"Library", b"Users", b"System", b"Volumes", b"cores", b"opt", b"private", b"usr", b"AppleInternal"];
            !drive && !TWICE.contains(&name)
        }
        "/System/Volumes" => true,
        _ => !drive,
    }
}

/// What a file takes up.
pub fn on_disk(_: &Path, meta: &fs::Metadata) -> u64 {
    meta.blocks() * 512
}

/// Nothing here needs looking up twice: each listing says what everything takes
/// up already.
pub fn shrunk_size(_: &Path) -> Option<u64> {
    None
}

fn text_of(letters: &[libc::c_char]) -> String {
    unsafe { CStr::from_ptr(letters.as_ptr()) }.to_string_lossy().into_owned()
}

/// What macOS says about the drive that a path is on.
pub fn about(path: &Path) -> Option<libc::statfs> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut about: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statfs(path.as_ptr(), &mut about) } == 0).then_some(about)
}

/// The kind of file system, such as `apfs`.
pub fn kind_of(about: &libc::statfs) -> String {
    text_of(&about.f_fstypename)
}

pub fn drives() -> Vec<Drive> {
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) }.max(0) as usize;
    // Some more, for those that come in the meantime.
    let mut mounts: Vec<libc::statfs> = Vec::with_capacity(count + 8);
    let room = (mounts.capacity() * size_of::<libc::statfs>()) as i32;
    let count = unsafe { libc::getfsstat(mounts.as_mut_ptr(), room, libc::MNT_NOWAIT) }.max(0) as usize;
    unsafe { mounts.set_len(count) };
    let mut found: Vec<Drive> = mounts.iter().filter_map(as_drive).collect();
    found.sort_by_key(|d| (!d.letter.is_empty(), !d.fixed, d.letter.to_lowercase()));
    found
}

fn as_drive(about: &libc::statfs) -> Option<Drive> {
    const READ_ONLY: u32 = libc::MNT_RDONLY as u32;
    let flags = about.f_flags;
    let path = text_of(&about.f_mntonname);
    let first = path == "/";
    let letter = if first { String::new() } else { path };
    if !first {
        let hidden = flags & libc::MNT_DONTBROWSE as u32 != 0 || flags & libc::MNT_LOCAL as u32 == 0;
        // The kind that programs are handed out in: open for a moment, and full.
        let image = flags & READ_ONLY != 0 && matches!(kind_of(about).as_str(), "apfs" | "hfs");
        if hidden || image || letter.is_empty() || !whole(&letter) {
            return None;
        }
    }
    let block = about.f_bsize as u64;
    let (total, free) = (about.f_blocks * block, about.f_bavail * block);
    if total == 0 {
        return None;
    }
    Some(Drive { label: called(&letter), fixed: first || is_built_in(&letter), letter, total, free })
}

/// Whether a drive is in the Mac, and not one that gets pulled out.
fn is_built_in(path: &str) -> bool {
    objc2::rc::autoreleasepool(|_| {
        let place = NSURL::fileURLWithPath(&NSString::from_str(path));
        let key = unsafe { NSURLVolumeIsInternalKey };
        let about = place.resourceValuesForKeys_error(&NSArray::from_slice(&[key])).ok();
        about.and_then(|about| about.objectForKey(key)?.downcast::<NSNumber>().ok()).is_some_and(|yes| yes.as_bool())
    })
}

pub fn drive(letter: &str) -> Option<Drive> {
    let about = about(&long(letter))?;
    // Otherwise it has been taken out, and this is what is left of its folder.
    let there = text_of(&about.f_mntonname);
    let same = if letter.is_empty() { there == "/" } else { there == letter };
    if same { as_drive(&about) } else { None }
}

/// How many folders to list at the same time.
pub fn at_once() -> usize {
    rayon::current_num_threads()
}

/// Folders are made one after another, so their numbers say about where they are.
pub fn place_of(id: u64) -> u64 {
    id
}

/// Whether the drive a path is on can be read in many places at once. One that
/// isn't built in could have moving parts.
pub fn is_quick(path: &str) -> bool {
    let drive = drive_of(path);
    drive.is_empty() || is_built_in(drive)
}

/// How many files to read at the same time from the drive a path is on. More
/// than a few only slow down a disk with moving parts.
pub fn readers(path: &str) -> usize {
    if is_quick(path) { rayon::current_num_threads().clamp(4, 8) } else { 2 }
}

/// For reading all of a large file once. Copying it into the memory for recent
/// files would only take time, and push out what somebody is working with.
pub fn open_whole(path: &Path) -> io::Result<fs::File> {
    let file = fs::File::open(path)?;
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    Ok(file)
}

pub fn read_at(file: &fs::File, block: &mut [u8], at: u64) -> io::Result<usize> {
    file.read_at(block, at)
}

/// The same for every name of a file.
pub fn identity(file: &fs::File) -> Option<(u64, u64)> {
    file.metadata().ok().map(|meta| (meta.dev(), meta.ino()))
}

/// A path as macOS wants it.
pub fn bytes(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().to_os_string().into_vec()).map_err(|_| io::ErrorKind::InvalidInput.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_drive_a_path_is_on() {
        for (path, drive) in [
            ("", ""),
            ("/", ""),
            ("/Users/sam", ""),
            ("/Volumes", ""),
            ("/Volumes/", ""),
            ("/Volumes/USB", "/Volumes/USB"),
            ("/volumes/usb/a/b", "/volumes/usb"),
            ("/VolumesElse/a", ""),
        ] {
            assert_eq!(drive_of(path), drive, "{path}");
        }
        assert!(whole("") && whole("/Volumes/USB") && !whole("/Users") && !whole("/Volumes/USB/a"));
        assert_eq!(long(""), Path::new("/"));
        assert_eq!(long("/Volumes/USB/"), Path::new("/Volumes/USB"));
    }

    #[test]
    fn knows_both_ways_to_a_place() {
        assert_eq!(plain(Path::new("/System/Volumes/Data/Users/sam")), "/Users/sam");
        assert_eq!(plain(Path::new("/System/Volumes/Data")), "");
        assert_eq!(plain(Path::new("/System/Volumes/Database")), "/System/Volumes/Database");
        assert_eq!(plain(Path::new("/")), "");
        assert_eq!(real("/System/Volumes/Data/Users/"), "/Users");
        assert_eq!(real("/tmp"), "/private/tmp");
    }

    #[test]
    fn counts_every_volume_once() {
        assert!(belongs("/", b"Users", false) && !belongs("/", b"dev", true));
        assert!(belongs("/System/Volumes", b"Preboot", true) && belongs("/System/Volumes", b"Data", true));
        assert!(!belongs("/System/Volumes/Data", b"Users", false) && belongs("/System/Volumes/Data", b".Spotlight-V100", false));
        assert!(!belongs("/System/Volumes/Data", b"home", true));
        assert!(!belongs("/Volumes", b"USB", true) && belongs("/Volumes/USB", b"photos", false));
    }

    /// The fast way to list a folder has to agree with the usual one.
    #[test]
    fn lists_folders_like_the_system_does() {
        // What is on another volume has two dates, as `list` says.
        let elsewhere = fs::read_to_string("/usr/share/firmlinks").unwrap_or_default();
        let elsewhere: Vec<&str> = elsewhere.lines().filter_map(|line| line.split('\t').next()).collect();
        for folder in ["/", "/usr/bin", "/System/Library", "/Applications", "/private/etc", "/System/Volumes"] {
            let (mut fast, mut slow) = (vec![], vec![]);
            let path = Path::new(folder);
            let into = |all: &mut Vec<_>, e: Listed| all.push((e.name.to_vec(), e.folder, e.link, e.room, e.when(), e.id));
            look(path, &mut vec![], &mut |e| into(&mut fast, e)).unwrap();
            look_simply(path, &mut |e, drive| {
                if belongs(folder, e.name, drive) {
                    into(&mut slow, e)
                }
            })
            .unwrap();
            for list in [&mut fast, &mut slow] {
                list.sort();
                // How much room a folder itself takes isn't asked for.
                list.iter_mut().filter(|e| e.1).for_each(|e| e.3 = 0);
                let apart = |name: &[u8]| folder == "/System/Volumes" || elsewhere.contains(&path.join(OsStr::from_bytes(name)).to_str().unwrap());
                list.iter_mut().filter(|e| apart(&e.0)).for_each(|e| e.4 = 0);
            }
            assert!(!fast.is_empty(), "{folder}");
            assert_eq!(fast, slow, "{folder}");
        }
    }

    #[test]
    fn finds_the_drive_the_mac_starts_from() {
        let all = drives();
        let first = &all[0];
        assert!(first.letter.is_empty() && first.fixed && first.total > first.free && first.free > 0, "{first:?}");
        assert!(!first.label.is_empty());
        assert_eq!(drive("").map(|d| d.label), Some(first.label.clone()));
        assert!(drive("/Volumes/Stowaway Isn't Here").is_none());
        assert_eq!(sign_of(first).map(signed), Some(String::new()));
        assert!(all.iter().skip(1).all(|d| whole(&d.letter) && sign_of(d).is_none()));
    }

    #[test]
    fn keeps_private_folders_to_itself() {
        let home = crate::guard::home();
        assert!(is_private(&format!("{home}/Library/Mail")) && is_private(&format!("{home}/Documents")));
        assert!(!is_private(&home) && !is_private(&format!("{home}/Library")) && !is_private("/Applications"));
        let not = not_ours();
        let home = home.to_lowercase();
        assert!(not("/system/library/x") && not("/applications/a.app/contents/x") && not(&format!("{home}/library/caches/x")));
        assert!(not(&format!("{home}/movies/a.fcpbundle/x")));
        assert!(!not(&format!("{home}/documents/a.pdf")) && !not(&format!("{home}/downloads/setup.app")));
    }
}
