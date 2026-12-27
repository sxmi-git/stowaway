//! Moves a folder to another drive.
//!
//! The order matters: copy, compare every byte, step aside, and only then
//! delete. If anything goes wrong or the PC loses power, there is always one
//! complete copy, and the original stays where it was until the new one has
//! been checked.
//!
//! Everything is copied through open folders and never through paths. So when
//! this runs as an administrator, no other program can swap a folder for a link
//! and have something written where it doesn't belong. See `guard`.

use crate::compress::allowed;
use crate::guard;
use crate::scan::{Progress, drive, long, readers, volume};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows_sys::Wdk::Storage::FileSystem::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};
use windows_sys::Win32::UI::Shell::*;

/// Room left on the other drive once everything is there.
const SPARE: u64 = 1 << 30;

#[derive(Clone, Debug)]
pub struct Plan {
    pub from: PathBuf,
    /// The full path the folder will have.
    pub to: PathBuf,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Moved {
    pub files: u64,
    pub bytes: u64,
    pub to: String,
    pub link: bool,
    /// Where the original still is, if some of it could not be deleted.
    pub leftover: Option<String>,
}

fn plain(path: &Path) -> String {
    path.to_string_lossy().trim_start_matches(r"\\?\").to_string()
}

/// Checks that a folder may be moved at all.
pub fn check_source(folder: &str) -> Result<PathBuf, String> {
    let real = allowed(folder)?;
    let text = plain(&real);
    let own = [
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
        FOLDERID_SkyDrive,
    ];
    if own.iter().filter_map(guard::known).any(|folder| folder.eq_ignore_ascii_case(&text)) {
        return Err("Windows has its own way to move this one: right-click the folder in File \
                    Explorer, then Properties > Location. Folders inside it can be moved here."
            .into());
    }
    crate::delete::Fence::of_this_pc(None).may_move(&real)?;
    Ok(real)
}

/// Checks the destination and works out the new path.
pub fn plan(from: &Path, into: &str) -> Result<Plan, String> {
    let real = fs::canonicalize(into).map_err(|_| "That folder can't be opened.".to_string())?;
    let (source, target) = (plain(from), plain(&real));
    let letter = |text: &str| text.get(..2).map(str::to_uppercase);
    let to = letter(&target).filter(|l| l.ends_with(':')).and_then(|l| drive(&l));
    if to.is_none() {
        return Err("Choose a folder on a drive in this PC.".into());
    }
    if letter(&source) == letter(&target) {
        return Err("That is the same drive, so moving there wouldn't free anything up.".into());
    }
    if target.len() > 3 {
        allowed(&target)?;
    }
    let name = from.file_name().ok_or("That folder can't be moved.")?;
    let to = long(&target).join(name);
    if fs::symlink_metadata(&to).is_ok() {
        return Err(format!("There is already something called {} there.", name.to_string_lossy()));
    }
    let plan = Plan { from: long(&source), to };
    if loses_protection(&plan) { Err(UNPROTECTED.into()) } else { Ok(plan) }
}

const UNPROTECTED: &str = "Only an administrator can change this folder, which keeps other programs from \
    tampering with it. Where you want to put it, that protection would be lost. Choose the top of a \
    built-in NTFS drive, such as D:, instead of a folder on it.";

/// Whether a copy there can have the same permissions as the original.
pub fn keeps_rules(plan: &Plan) -> bool {
    can_link(plan) && volume(&plain(&plan.to)[..2]).1 == "NTFS"
}

/// Whether only administrators can change the original, but anybody could
/// swap the copy for something else. Without administrator rights such a
/// folder can't be moved at all, so then there is nothing to lose.
fn loses_protection(plan: &Plan) -> bool {
    guard::elevated()
        && !guard::changeable(&plan.from)
        && (!keeps_rules(plan) || plan.to.parent().is_none_or(guard::replaceable))
}

/// Links only make sense to a drive that is always there.
pub fn can_link(plan: &Plan) -> bool {
    let root: Vec<u16> =
        format!("{}\\", &plain(&plan.to)[..2]).encode_utf16().chain([0]).collect();
    const FIXED: u32 = 3;
    let from = plain(&plan.from);
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == FIXED && volume(&from[..2]).1 == "NTFS"
}

#[derive(PartialEq, Debug, Clone, Copy)]
struct Entry {
    folder: bool,
    length: u64,
    written: u64,
}

impl Entry {
    fn of(meta: &fs::Metadata) -> Entry {
        let (length, written) = if meta.is_dir() { (0, 0) } else { (meta.file_size(), meta.last_write_time()) };
        Entry { folder: meta.is_dir(), length, written }
    }
}

/// Everything in a folder, by its path inside it.
fn list(root: &Path, p: &Progress) -> Result<BTreeMap<PathBuf, Entry>, String> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![PathBuf::new()];
    while let Some(inside) = waiting.pop() {
        stopped(p)?;
        let unreadable = |_| format!("Can't read {}.", plain(&root.join(&inside)));
        for entry in fs::read_dir(root.join(&inside)).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let meta = entry.metadata().map_err(unreadable)?;
            let path = inside.join(entry.file_name());
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(format!(
                    "It contains a link or an online-only file ({}), which can't be moved safely.",
                    path.display()
                ));
            }
            // The copy would not be.
            if meta.file_attributes() & FILE_ATTRIBUTE_ENCRYPTED != 0 {
                return Err(format!("It contains something encrypted ({}), which can't be moved safely.", path.display()));
            }
            if meta.is_dir() {
                waiting.push(path.clone());
            }
            found.insert(path, Entry::of(&meta));
        }
    }
    Ok(found)
}

/// How many files a folder holds and their full size.
pub fn measure(from: &Path, p: &Progress) -> Result<(u64, u64), String> {
    let files = list(from, p)?;
    let count = files.values().filter(|e| !e.folder).count() as u64;
    Ok((count, files.values().map(|e| e.length).sum()))
}

const STOPPED: &str = "Stopped. Nothing was moved.";

fn stopped(p: &Progress) -> Result<(), String> {
    if p.stop.load(Relaxed) { Err(STOPPED.into()) } else { Ok(()) }
}

/// Adds to the end of a folder's name.
fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(ending);
    path.with_file_name(name)
}

/// Antivirus programs hold on to files for a moment, so try more than once.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut result = fs::rename(from, to);
    for _ in 0..20 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        result = fs::rename(from, to);
    }
    result
}

pub fn run(plan: &Plan, link: bool, p: &Progress) -> Result<Moved, String> {
    let Plan { from, to } = plan;
    let link = link && can_link(plan);
    // Held until the end, so that the paths below keep leading to the same
    // two folders, whatever another program does meanwhile.
    let around = |path: &Path| path.parent().map(guard::open_folder);
    let (Some(Ok(_here)), Some(Ok(_there))) = (around(from), around(to)) else {
        return Err("One of the two folders isn't where it was. Choose them again.".into());
    };
    let guarded = guard::elevated() && !guard::changeable(from);
    if loses_protection(plan) {
        return Err(UNPROTECTED.into());
    }
    let files = list(from, p)?;
    let bytes: u64 = files.values().map(|e| e.length).sum();
    let free = drive(&plain(to)[..2]).map_or(0, |d| d.free);
    if bytes + SPARE > free {
        return Err("There isn't enough free space on that drive.".into());
    }

    let (part, old) = (beside(to, ".stowaway-part"), beside(from, ".stowaway-old"));
    for path in [&part, &old] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(format!("{} is in the way. Look at what it is first.", plain(path)));
        }
    }
    // Windows only lets a folder be renamed when nothing in it is in use and
    // it may be changed, so this finds problems before any copying is done.
    if fs::rename(from, &old).is_err() {
        return Err("Something in this folder is in use, or it needs an administrator. \
                    Close the program it belongs to and try again."
            .into());
    }
    rename(&old, from)
        .map_err(|_| format!("Your folder is safe, but it is now called {}.", plain(&old)))?;

    // Only the unfinished copy, which this made itself.
    let clean_up = || _ = crate::delete::remove(&part);
    if let Err(problem) = copy(from, &part, &files, keeps_rules(plan), p) {
        clean_up();
        return Err(problem);
    }
    if guarded && guard::replaceable(&part) {
        clean_up();
        return Err(UNPROTECTED.into());
    }
    let give_up = |problem: &str| {
        clean_up();
        Err(problem.to_string())
    };
    if rename(from, &old).is_err() {
        return give_up("Something in this folder is now in use, so it was left where it was.");
    }
    let put_back = || rename(&old, from).is_ok();
    // Nothing can be using the folder now, so a last look is reliable.
    if list(&old, &Progress::default()).ok().as_ref() != Some(&files) {
        return if put_back() {
            give_up("Files in this folder changed while it was being copied, so it was left where it was.")
        } else {
            give_up(&format!("Nothing was moved, but your folder is now called {}.", plain(&old)))
        };
    }
    if fs::symlink_metadata(to).is_ok() || rename(&part, to).is_err() {
        put_back();
        return give_up("The new folder couldn't be put in place, so nothing was moved.");
    }
    if link && make_link(from, to).is_err() {
        let _ = fs::remove_dir(from);
        if put_back() {
            let _ = crate::delete::remove(to);
            return Err("The link couldn't be made, so nothing was moved.".into());
        }
        return Err(format!("The link couldn't be made. Both copies are safe: {} and {}.", plain(&old), plain(to)));
    }
    let leftover = crate::delete::remove(&old).is_err().then(|| plain(&old));
    Ok(Moved {
        files: files.values().filter(|e| !e.folder).count() as u64,
        bytes,
        to: plain(to),
        link,
        leftover,
    })
}

/// Copies everything into a new folder. `keep` gives it the same permissions.
fn copy(from: &Path, part: &Path, files: &BTreeMap<PathBuf, Entry>, keep: bool, p: &Progress) -> Result<(), String> {
    let unreadable = |e: io::Error| format!("This folder can't be read, so nothing was moved. {e}");
    let source = guard::open(from, READ_AND_MORE).and_then(guard::not_a_link).map_err(unreadable)?;
    let refused = |_| "Can't write to that folder. Choose another.".to_string();
    if keep {
        let rules = guard::rules(&source, false).map_err(unreadable)?;
        let rules = guard::rules_to_keep(&rules, true).ok_or("The permissions of this folder can't be read.")?;
        guard::make_folder(part, &rules).map_err(refused)?;
    } else {
        fs::create_dir(part).map_err(refused)?;
    }
    let access = FILE_LIST_DIRECTORY | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | FILE_WRITE_ATTRIBUTES | FILE_WRITE_EA;
    let target = guard::open(part, access).and_then(guard::not_a_link).map_err(refused)?;

    let mut inside: HashMap<&Path, Vec<(&Path, Entry)>> = HashMap::new();
    for (path, entry) in files {
        inside.entry(path.parent().unwrap_or(path)).or_default().push((path, *entry));
    }
    // Several at once, which makes most difference with many small files.
    let threads = readers(&from.to_string_lossy()).min(readers(&part.to_string_lossy()));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).stack_size(16 << 20).build();
    let work = Work { inside, keep, p };
    pool.map_err(|e| e.to_string())?.install(|| work.folder(&source, &target, Path::new("")))?;
    work.streams(&source, &target).map_err(|e| failed(Path::new("it"), e))?;
    details(&source, &target).map_err(|e| failed(Path::new("it"), e))?;
    // Until now some of it may only be in memory, and the original goes next.
    flush(&target, 0).map_err(|e| failed(Path::new("it"), e))
}

const READ_AND_MORE: u32 = FILE_READ_DATA | FILE_READ_EA | READ_CONTROL;
/// Each thread reads and writes this much at a time.
const BLOCK: usize = 1 << 20;

fn failed(path: &Path, e: io::Error) -> String {
    format!("Couldn't copy {}, so nothing was moved. {e}", path.display())
}

struct Work<'a> {
    /// What is in each folder.
    inside: HashMap<&'a Path, Vec<(&'a Path, Entry)>>,
    keep: bool,
    p: &'a Progress,
}

impl Work<'_> {
    fn folder(&self, from: &File, to: &File, at: &Path) -> Result<(), String> {
        let Some(all) = self.inside.get(at) else { return Ok(()) };
        all.par_iter().try_for_each(|(path, entry)| {
            stopped(self.p)?;
            let name: Vec<u16> = path.file_name().unwrap_or_default().encode_wide().collect();
            // Nobody can write to a file while it is being read here.
            let share = if entry.folder { guard::HELD } else { FILE_SHARE_READ };
            let source = guard::open_in(from, &name, READ_AND_MORE, share).map_err(|e| failed(path, e))?;
            let now = source.metadata().map_err(|e| failed(path, e))?;
            if now.file_type().is_symlink() || Entry::of(&now) != *entry {
                return Err(format!("{} changed while it was being copied, so nothing was moved.", path.display()));
            }
            let target = guard::make_in(to, &name, entry.folder, entry.length).map_err(|e| failed(path, e))?;
            if entry.folder {
                self.folder(&source, &target, path)?;
            } else if !same_contents(&source, &target, self.p).map_err(|e| failed(path, e))? {
                stopped(self.p)?;
                return Err(format!("The copy of {} didn't match, so nothing was moved.", path.display()));
            }
            self.extras(&source, &target).map_err(|e| failed(path, e))?;
            details(&source, &target).map_err(|e| failed(path, e))?;
            if !entry.folder {
                flush(&target, FLUSH_DATA).map_err(|e| failed(path, e))?;
                self.p.files.fetch_add(1, Relaxed);
                self.p.bytes.fetch_add(entry.length, Relaxed);
            }
            Ok(())
        })
    }

    /// What else belongs to a file: where it was downloaded from, for example,
    /// which has Windows warn about it.
    fn streams(&self, from: &File, to: &File) -> io::Result<()> {
        for name in streams(from)? {
            let source = guard::open_in(from, &name, FILE_READ_DATA, FILE_SHARE_READ)?;
            // Drives with another format have no place for these.
            let Ok(target) = guard::make_in(to, &name, false, 0) else {
                if self.keep { return Err(io::Error::other("part of it can't be copied")) } else { continue }
            };
            if !same_contents(&source, &target, self.p)? {
                return Err(io::Error::other("part of it can't be copied"));
            }
        }
        more_attributes(from, to);
        Ok(())
    }

    /// That, and permissions of its own.
    fn extras(&self, from: &File, to: &File) -> io::Result<()> {
        self.streams(from, to)?;
        if self.keep
            && let Some(rules) = guard::rules_to_keep(&guard::rules(from, false)?, false)
        {
            guard::set_rules(to, &rules)?;
        }
        Ok(())
    }
}

/// Copies what is in an open file to a new one and reads that back. Says
/// whether it is the same.
fn same_contents(from: &File, to: &File, p: &Progress) -> io::Result<bool> {
    thread_local!(static BLOCKS: RefCell<[Vec<u8>; 2]> = const { RefCell::new([vec![], vec![]]) });
    BLOCKS.with_borrow_mut(|[block, back]| {
        block.resize(BLOCK, 0);
        back.resize(BLOCK, 0);
        let mut at = 0;
        loop {
            if p.stop.load(Relaxed) {
                return Ok(false);
            }
            let mut length = 0;
            while length < BLOCK {
                match from.seek_read(&mut block[length..], at + length as u64) {
                    Ok(0) => break,
                    Ok(n) => length += n,
                    Err(e) if e.raw_os_error() == Some(38) => break,
                    Err(e) => return Err(e),
                }
            }
            if length == 0 {
                return Ok(to.metadata()?.file_size() == at || at == 0);
            }
            let mut written = 0;
            while written < length {
                written += to.seek_write(&block[written..length], at + written as u64)?;
            }
            let mut read = 0;
            while read < length {
                match to.seek_read(&mut back[read..length], at + read as u64)? {
                    0 => return Ok(false),
                    n => read += n,
                }
            }
            if block[..length] != back[..length] {
                return Ok(false);
            }
            at += length as u64;
        }
    })
}

/// The names of the other streams of a file or folder, such as `:Zone.Identifier:$DATA`.
fn streams(file: &File) -> io::Result<Vec<Vec<u16>>> {
    const END: i32 = 38;
    const MORE: i32 = 234;
    let mut buffer = vec![0u64; 512];
    loop {
        let size = (buffer.len() * 8) as u32;
        let ok = unsafe { GetFileInformationByHandleEx(file.as_raw_handle() as _, FileStreamInfo, buffer.as_mut_ptr() as _, size) };
        if ok != 0 {
            break;
        }
        let problem = io::Error::last_os_error();
        match problem.raw_os_error() {
            Some(MORE) if buffer.len() < 1 << 20 => buffer.resize(buffer.len() * 4, 0),
            Some(END) => return Ok(vec![]),
            // Other formats have none and don't know the question.
            Some(1 | 50 | 87) => return Ok(vec![]),
            _ => return Err(problem),
        }
    }
    // Where the next one starts, the length of the name in bytes, two sizes, and the name.
    let mut found = vec![];
    let mut at = 0;
    while let Some(head) = buffer.get(at..at + 3) {
        let (next, length) = (head[0] as u32 as usize, (head[0] >> 32) as usize / 2);
        let Some(text) = buffer.get(at + 3..at + 3 + length.div_ceil(4)) else { break };
        let (_, letters, _) = unsafe { text.align_to::<u16>() };
        let name = letters[..length].to_vec();
        let contents: Vec<u16> = "::$DATA".encode_utf16().collect();
        if name != contents && !name.is_empty() {
            found.push(name);
        }
        if next < 24 {
            break;
        }
        at += next / 8;
    }
    Ok(found)
}

/// Small notes that some programs attach to files. Nothing depends on them
/// being there, and other formats have no place for them.
fn more_attributes(from: &File, to: &File) {
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let (from, to) = (from.as_raw_handle() as _, to.as_raw_handle() as _);
    let mut size = 0u32;
    unsafe {
        let got = NtQueryInformationFile(from, &mut io, &mut size as *mut u32 as _, 4, FileEaInformation);
        if got < 0 || size == 0 {
            return;
        }
        // They are never more than 64 KB together.
        let mut notes = vec![0u32; 32 << 10];
        let room = (notes.len() * 4) as u32;
        let got = NtQueryEaFile(from, &mut io, notes.as_mut_ptr() as _, room, false, std::ptr::null(), 0, std::ptr::null(), true);
        if got == 0 {
            NtSetEaFile(to, &mut io, notes.as_ptr() as _, io.Information as u32);
        }
    }
}

/// Dates, and whether it is hidden or read-only.
fn details(from: &File, to: &File) -> io::Result<()> {
    const KEPT: u32 = FILE_ATTRIBUTE_READONLY
        | FILE_ATTRIBUTE_HIDDEN
        | FILE_ATTRIBUTE_SYSTEM
        | FILE_ATTRIBUTE_ARCHIVE
        | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
    let mut about: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    let size = size_of::<FILE_BASIC_INFO>() as u32;
    let ok = unsafe { GetFileInformationByHandleEx(from.as_raw_handle() as _, FileBasicInfo, &mut about as *mut _ as _, size) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    about.ChangeTime = 0;
    about.FileAttributes = match about.FileAttributes & KEPT {
        0 => FILE_ATTRIBUTE_NORMAL,
        some => some,
    };
    let ok = unsafe { SetFileInformationByHandle(to.as_raw_handle() as _, FileBasicInfo, &about as *const _ as _, size) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Only what is in the file, without waiting for the drive's own memory.
const FLUSH_DATA: u32 = 1;

/// Has Windows write down what it only keeps in memory. With 0, everything.
fn flush(file: &File, how: u32) -> io::Result<()> {
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let result = unsafe { NtFlushBuffersFileEx(file.as_raw_handle() as _, how, std::ptr::null(), 0, &mut io) };
    // Some formats have no way of doing this.
    const NOT_SUPPORTED: [i32; 3] = [0xC000_0010u32 as i32, 0xC000_00BBu32 as i32, 0xC000_000Du32 as i32];
    if result >= 0 || NOT_SUPPORTED.contains(&result) { Ok(()) } else { Err(io::Error::other("it could not be saved")) }
}

/// Makes a junction: a folder that Windows and every program follow to `to`.
fn make_link(at: &Path, to: &Path) -> io::Result<()> {
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const MOUNT_POINT: u32 = 0xA000_0003;
    fs::create_dir(at)?;
    let shown: Vec<u16> = Path::new(&plain(to)).as_os_str().encode_wide().collect();
    let real: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
    let (real_size, shown_size) = (real.len() * 2, shown.len() * 2);
    // REPARSE_DATA_BUFFER: the tag, sizes, then both names, each ending in 0.
    let mut data = Vec::new();
    data.extend(MOUNT_POINT.to_le_bytes());
    data.extend(((8 + real_size + 2 + shown_size + 2) as u16).to_le_bytes());
    data.extend([0u8; 2]);
    for n in [0, real_size, real_size + 2, shown_size] {
        data.extend((n as u16).to_le_bytes());
    }
    for unit in real.iter().chain(&[0]).chain(&shown).chain(&[0]) {
        data.extend(unit.to_le_bytes());
    }
    // Windows allows 16 KB for this.
    if data.len() > 16 * 1024 {
        return Err(io::Error::other("path too long"));
    }
    let folder = fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(at)?;
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            folder.as_raw_handle() as _,
            FSCTL_SET_REPARSE_POINT,
            data.as_ptr() as _,
            data.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    drop(folder);
    fs::read_dir(at).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder to move and a place to put it. The tests stay on one drive,
    /// so they build the plan themselves instead of asking `plan`.
    fn set_up(name: &str) -> (PathBuf, Plan) {
        let dir = std::env::temp_dir().join(format!("stowaway-move-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("from/game/empty")).unwrap();
        fs::create_dir_all(dir.join("to")).unwrap();
        fs::write(dir.join("from/game/a & %b% é.txt"), "hello").unwrap();
        fs::create_dir_all(dir.join("from/game/data")).unwrap();
        fs::write(dir.join("from/game/data/big.bin"), vec![7u8; 3 << 20]).unwrap();
        let locked = dir.join("from/game/data/readonly.txt");
        fs::write(&locked, "keep me").unwrap();
        let mut rights = fs::metadata(&locked).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&locked, rights).unwrap();
        let long = |p: &str| long(dir.join(p).to_str().unwrap().replace('/', "\\").as_str());
        let plan = Plan { from: long("from\\game"), to: long("to\\game") };
        (dir, plan)
    }

    fn untouched(dir: &Path) {
        assert_eq!(fs::read_to_string(dir.join("from/game/a & %b% é.txt")).unwrap(), "hello");
        assert_eq!(fs::read(dir.join("from/game/data/big.bin")).unwrap().len(), 3 << 20);
        assert_eq!(fs::read_dir(dir.join("from")).unwrap().count(), 1, "something was left behind");
        assert_eq!(fs::read_dir(dir.join("to")).unwrap().count(), 0, "a part copy was left behind");
    }

    #[test]
    fn moves_everything_and_leaves_a_link() {
        let (dir, plan) = set_up("link");
        let done = run(&plan, true, &Progress::default()).unwrap();
        assert_eq!((done.files, done.link, done.leftover), (3, true, None));
        assert!(fs::symlink_metadata(&plan.from).unwrap().file_type().is_symlink());
        // Through the link and directly.
        for place in ["from", "to"] {
            assert_eq!(fs::read_to_string(dir.join(place).join("game/a & %b% é.txt")).unwrap(), "hello");
            assert_eq!(fs::read_to_string(dir.join(place).join("game/data/readonly.txt")).unwrap(), "keep me");
            assert!(dir.join(place).join("game/empty").is_dir());
        }
        assert_eq!(fs::read_dir(dir.join("from")).unwrap().count(), 1);
        assert!(!fs::symlink_metadata(&plan.to).unwrap().file_type().is_symlink());
        fs::remove_dir(&plan.from).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    /// What Windows shows about a file, and what it doesn't.
    #[test]
    fn nothing_about_a_file_is_lost() {
        let (dir, plan) = set_up("extras");
        let from = |p: &str| dir.join("from/game").join(p);
        let to = |p: &str| dir.join("to/game").join(p);
        // Marked as downloaded, and with permissions of its own.
        fs::write(from("data/a.exe"), "program").unwrap();
        fs::write(from("data/a.exe:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        // Folders can have such notes too.
        for folder in ["", "data"] {
            fs::write(format!("{}:note", from(folder).to_string_lossy().trim_end_matches(['/', '\\'])), folder).unwrap();
        }
        let done = crate::guard::silently("icacls").arg(from("data/big.bin")).args(["/deny", "*S-1-5-7:(W)"]).output().unwrap();
        assert!(done.status.success());
        let closed = crate::guard::silently("icacls").arg(from("data")).args(["/inheritance:d"]).output().unwrap();
        assert!(closed.status.success());
        // Shrunk in place: it has to be read as what it is.
        let words = "the same words again. ".repeat(9000);
        fs::write(from("shrunk.txt"), &words).unwrap();
        assert!(crate::compress::convert(&fs::canonicalize(from("shrunk.txt")).unwrap(), true).unwrap());
        let hidden = crate::guard::silently("attrib").arg("+h").arg(from("data/a.exe").as_os_str().to_string_lossy().replace('/', "\\")).output().unwrap();
        assert!(hidden.status.success());
        let rules = |p: &Path| guard::rules(&guard::open(&fs::canonicalize(p).unwrap(), READ_CONTROL).unwrap(), false).unwrap();
        let explicit = |text: String| guard::rules_to_keep(&text, true).unwrap();
        let before: Vec<_> = ["", "data", "data/big.bin", "shrunk.txt"].map(|p| explicit(rules(&from(p)))).into();
        let dates = |p: &Path| fs::metadata(p).map(|m| (m.creation_time(), m.last_write_time(), m.file_attributes())).unwrap();
        let old = [dates(&from("data/a.exe")), dates(&from("data"))];

        run(&plan, false, &Progress::default()).unwrap();
        assert_eq!(fs::read_to_string(to("data/a.exe:Zone.Identifier")).unwrap(), "[ZoneTransfer]\r\nZoneId=3");
        assert_eq!(fs::read_to_string(to("shrunk.txt")).unwrap(), words);
        for folder in ["", "data"] {
            assert_eq!(fs::read_to_string(format!("{}:note", to(folder).to_string_lossy().trim_end_matches(['/', '\\']))).unwrap(), folder);
        }
        assert_eq!([dates(&to("data/a.exe")), dates(&to("data"))], old);
        let after: Vec<_> = ["", "data", "data/big.bin", "shrunk.txt"].map(|p| explicit(rules(&to(p)))).into();
        assert_eq!(before, after);
        assert!(rules(&to("data/big.bin")).contains("(D;"), "{}", rules(&to("data/big.bin")));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Another program swaps the folder a move goes to for a link.
    #[test]
    fn a_swapped_destination_is_not_written_to() {
        let (dir, plan) = set_up("swapped");
        fs::create_dir(dir.join("precious")).unwrap();
        fs::rename(dir.join("to"), dir.join("aside")).unwrap();
        make_link(&dir.join("to"), &dir.join("precious")).unwrap();
        assert!(run(&plan, true, &Progress::default()).unwrap_err().contains("isn't where it was"));
        assert_eq!(fs::read_dir(dir.join("precious")).unwrap().count(), 0);
        fs::remove_dir(dir.join("to")).unwrap();
        fs::rename(dir.join("aside"), dir.join("to")).unwrap();
        // And while it is under way it can't be.
        let part = beside(&plan.to, ".stowaway-part");
        fs::create_dir(&part).unwrap();
        let held = guard::open(&part, FILE_LIST_DIRECTORY).unwrap();
        assert!(fs::rename(dir.join("to"), dir.join("aside")).is_err());
        assert!(fs::rename(&part, dir.join("aside")).is_err());
        drop(held);
        fs::remove_dir(&part).unwrap();
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// cargo test --release how_fast_it_copies -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_fast_it_copies() {
        let dir = std::env::temp_dir().join("stowaway-move-speed");
        let _ = fs::remove_dir_all(&dir);
        for (name, count, size) in [("small", 8000usize, 9000usize), ("large", 3, 700 << 20)] {
            let from = dir.join("from").join(name);
            for i in 0..count {
                let folder = from.join(format!("{}", i % 50));
                fs::create_dir_all(&folder).unwrap();
                let data: Vec<u8> = (0..size.div_ceil(8)).flat_map(|n| ((n * 31 + i) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes()).collect();
                fs::write(folder.join(format!("{i}.dat")), data).unwrap();
            }
            let real = fs::canonicalize(&from).unwrap();
            fs::create_dir_all(dir.join("to")).unwrap();
            let to = fs::canonicalize(dir.join("to")).unwrap().join(name);
            let p = Progress::default();
            let files = list(&real, &p).unwrap();
            for keep in [false, true] {
                let start = std::time::Instant::now();
                copy(&real, &to, &files, keep, &p).unwrap();
                println!("{name}: {:?} (permissions kept: {keep})", start.elapsed());
                let start = std::time::Instant::now();
                crate::delete::remove(&to).unwrap();
                println!("  deleted in {:?}", start.elapsed());
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moves_without_a_link() {

        let (dir, plan) = set_up("plain");
        assert!(!run(&plan, false, &Progress::default()).unwrap().link);
        assert!(fs::symlink_metadata(&plan.from).is_err());
        assert_eq!(fs::read(dir.join("to/game/data/big.bin")).unwrap(), vec![7u8; 3 << 20]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_in_use_stops_it() {
        let (dir, plan) = set_up("busy");
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join("from/game/data/big.bin"))
            .unwrap();
        assert!(run(&plan, true, &Progress::default()).unwrap_err().contains("in use"));
        drop(open);
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stopping_leaves_the_original() {
        let (dir, plan) = set_up("stop");
        let p = Progress::default();
        p.stop.store(true, Relaxed);
        assert_eq!(run(&plan, true, &p).unwrap_err(), STOPPED);
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn links_inside_are_refused() {
        let (dir, plan) = set_up("inner");
        make_link(&dir.join("from/game/inner"), &dir.join("to")).unwrap();
        assert!(run(&plan, true, &Progress::default()).unwrap_err().contains("link"));
        fs::remove_dir(dir.join("from/game/inner")).unwrap();
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_sensible_moves_are_planned() {
        let (dir, ours) = set_up("plan");
        assert!(plan(&ours.from, dir.join("to").to_str().unwrap()).unwrap_err().contains("same drive"));
        let home = std::env::var("USERPROFILE").unwrap();
        for place in [format!("{home}\\Documents"), home, r"C:\Windows\Fonts".into(), r"C:\".into()] {
            assert!(check_source(&place).is_err(), "{place} was allowed");
        }
        assert!(check_source(dir.join("from/game").to_str().unwrap()).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }
}
