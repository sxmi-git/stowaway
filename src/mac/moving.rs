//! Moves a folder to another drive.
//!
//! The order matters: copy, compare every byte, step aside, and only then
//! delete. If anything goes wrong or the Mac loses power, there is always one
//! complete copy, and the original stays where it was until the new one has
//! been checked.
//!
//! Everything is copied through open folders and never through paths, so no
//! other program can swap a folder for a link and have something written where
//! it doesn't belong.

use crate::delete::Fence;
use crate::guard;
use crate::page::Moved;
use crate::scan::{Progress, about, bytes, drive, drive_of, is_here, is_package, kind_of, long, plain, readers};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, OsStr};
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;

/// Room left on the other drive once everything is there.
const SPARE: u64 = 1 << 30;

#[derive(Clone, Debug)]
pub struct Plan {
    pub from: PathBuf,
    /// The full path the folder will have.
    pub to: PathBuf,
}

/// Checks that a folder may be moved at all.
pub fn check_source(folder: &str) -> Result<PathBuf, String> {
    let real = fs::canonicalize(long(folder)).map_err(|_| "That folder can't be opened.")?;
    if !real.is_dir() {
        return Err("Choose a folder, not a file.".into());
    }
    if drive_of(&plain(&real)) == plain(&real) {
        return Err("That is a whole drive. Choose a folder on it.".into());
    }
    Fence::of_this_pc(None).may_move(&real)?;
    Ok(real)
}

/// Checks the destination and works out the new path.
pub fn plan(from: &Path, into: &str) -> Result<Plan, String> {
    let real = fs::canonicalize(long(into)).map_err(|_| "That folder can't be opened.")?;
    let (source, target) = (plain(from), plain(&real));
    if drive(drive_of(&target)).is_none() {
        return Err("Choose a folder on a drive in this Mac.".into());
    }
    let same = matches!((fs::metadata(from), fs::metadata(&real)), (Ok(a), Ok(b)) if a.dev() == b.dev());
    if same || drive_of(&source) == drive_of(&target) {
        return Err("That is the same drive, so moving there wouldn't free anything up.".into());
    }
    let in_app = Path::new(&target.to_lowercase()).iter().any(|name| is_package(&name.to_string_lossy()));
    let ours = guard::home();
    let on_first = drive_of(&target).is_empty();
    if in_app || on_first && !(target.starts_with(&format!("{ours}/")) && !target.starts_with(&format!("{ours}/Library")) || target.starts_with("/Users/Shared")) {
        return Err("Choose a folder of your own, such as one in Documents.".into());
    }
    if unsafe { libc::access(bytes(&real).map_err(|e| e.to_string())?.as_ptr(), libc::W_OK) } != 0 {
        return Err("Can't write to that folder. Choose another.".into());
    }
    let to = real.join(from.file_name().ok_or("That folder can't be moved.")?);
    if fs::symlink_metadata(&to).is_ok() {
        return Err(format!("There is already something called {} there.", to.file_name().unwrap_or_default().to_string_lossy()));
    }
    Ok(Plan { from: from.to_path_buf(), to })
}

/// Whether files there can be kept from other people who use the drive.
pub fn keeps_rules(plan: &Plan) -> bool {
    let there = about(plan.to.parent().unwrap_or(&plan.to));
    there.is_some_and(|there| there.f_flags & libc::MNT_IGNORE_OWNERSHIP as u32 == 0 && knows_owners(&there))
}

fn knows_owners(drive: &libc::statfs) -> bool {
    ["apfs", "hfs"].contains(&kind_of(drive).as_str())
}

/// Links only make sense to a drive that is always there.
pub fn can_link(plan: &Plan) -> bool {
    let drive = drive(drive_of(&plain(&plan.to)));
    drive.is_some_and(|drive| drive.fixed) && about(&plan.from).is_some_and(|here| knows_owners(&here))
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Kind {
    Folder,
    File,
    Link,
}

#[derive(PartialEq, Debug, Clone, Copy)]
struct Entry {
    kind: Kind,
    length: u64,
    /// In billionths of a second.
    written: i128,
}

impl Entry {
    fn of(meta: &fs::Metadata) -> Entry {
        let when = meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128;
        let kind = if meta.is_dir() {
            Kind::Folder
        } else if meta.file_type().is_symlink() {
            Kind::Link
        } else {
            Kind::File
        };
        let (length, written) = if kind == Kind::Folder { (0, 0) } else { (meta.len(), when) };
        Entry { kind, length, written }
    }
}

/// Everything in a folder, by its path inside it.
fn list(root: &Path, p: &Progress) -> Result<BTreeMap<PathBuf, Entry>, String> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![PathBuf::new()];
    let unreadable = |inside: &Path| format!("Can't read {}.", plain(&root.join(inside)));
    let top = fs::symlink_metadata(root).map_err(|_| unreadable(Path::new("")))?;
    while let Some(inside) = waiting.pop() {
        stopped(p)?;
        for entry in fs::read_dir(root.join(&inside)).map_err(|_| unreadable(&inside))? {
            let entry = entry.map_err(|_| unreadable(&inside))?;
            let meta = entry.metadata().map_err(|_| unreadable(&inside))?;
            let path = inside.join(entry.file_name());
            if let Some(what) = in_the_way(&root.join(&path), &path, &meta, &top) {
                return Err(format!("It contains {what} ({}), which can't be moved safely.", path.display()));
            }
            if meta.is_dir() {
                waiting.push(path.clone());
            }
            found.insert(path, Entry::of(&meta));
        }
    }
    Ok(found)
}

/// What a copy would lose, or the original would keep.
fn in_the_way(real: &Path, inside: &Path, meta: &fs::Metadata, top: &fs::Metadata) -> Option<&'static str> {
    const LOCKED: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND;
    let kind = meta.file_type();
    if !is_here(meta) {
        return Some("something that is only online");
    }
    if meta.dev() != top.dev() {
        return Some("another drive");
    }
    if !(kind.is_dir() || kind.is_file() || kind.is_symlink()) {
        return Some("something that isn't an ordinary file");
    }
    if meta.st_flags() & LOCKED != 0 {
        return Some("something that is locked");
    }
    if !guard::is_ours(meta) {
        return Some("something that belongs to somebody else");
    }
    // Followed from the other drive, it would lead somewhere else.
    if kind.is_symlink() && fs::read_link(real).is_ok_and(|to| leads_out(inside, &to)) {
        return Some("a link to something outside it");
    }
    None
}

/// Whether a link that counts from where it is leaves the folder being moved.
fn leads_out(link: &Path, to: &Path) -> bool {
    if to.is_absolute() {
        return false;
    }
    let mut depth = link.components().count() as i64 - 1;
    to.components().any(|part| {
        depth += match part {
            Component::ParentDir => -1,
            Component::Normal(_) => 1,
            _ => 0,
        };
        depth < 0
    })
}

/// How many files a folder holds and their full size.
pub fn measure(from: &Path, p: &Progress) -> Result<(u64, u64), String> {
    let files = list(from, p)?;
    let count = files.values().filter(|e| e.kind != Kind::Folder).count() as u64;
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

/// The program that has something in a folder open, if there is one. macOS lets
/// a folder be renamed all the same, and what is then saved would be lost.
fn in_use(folder: &Path) -> Option<String> {
    let ours = unsafe { libc::getuid() }.to_string();
    let list = std::process::Command::new("/usr/sbin/lsof").args(["-n", "-P", "-w", "-l", "-u", &ours, "-F", "pcn"]).output().ok()?;
    who_has(&String::from_utf8_lossy(&list.stdout), &plain(folder), std::process::id())
}

/// `p` starts a program, `c` is its name and `n` something it has open.
fn who_has(list: &str, folder: &str, me: u32) -> Option<String> {
    // Spotlight reads whatever is new, and never changes it.
    const READERS: [&str; 4] = ["mds", "mds_stores", "mdworker", "mdworker_shared"];
    let (mut mine, mut program) = (false, "");
    for line in list.lines() {
        match line.split_at_checked(1) {
            Some(("p", number)) => mine = number == me.to_string(),
            Some(("c", name)) => {
                program = name;
                mine |= READERS.contains(&name);
            }
            Some(("n", path)) if !mine && path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) => {
                return Some(program.to_string());
            }
            _ => {}
        }
    }
    None
}

pub fn run(plan: &Plan, link: bool, p: &Progress) -> Result<Moved, String> {
    let Plan { from, to } = plan;
    let link = link && can_link(plan);
    let around = |path: &Path| path.parent().map(guard::open_folder);
    let (Some(Ok(here)), Some(Ok(there))) = (around(from), around(to)) else {
        return Err("One of the two folders isn't where it was. Choose them again.".into());
    };
    let files = list(from, p)?;
    let bytes: u64 = files.values().map(|e| e.length).sum();
    let free = drive(drive_of(&plain(to))).map_or(0, |d| d.free);
    if bytes + SPARE > free {
        return Err("There isn't enough free space on that drive.".into());
    }
    let (part, old) = (beside(to, ".stowaway-part"), beside(from, ".stowaway-old"));
    for path in [&part, &old] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(format!("{} is in the way. Look at what it is first.", plain(path)));
        }
    }
    let busy = |program: String| format!("{program} has something in this folder open. Close it and try again.");
    if let Some(program) = in_use(from) {
        return Err(busy(program));
    }
    // This finds problems before any copying is done.
    let refused = "macOS doesn't allow this folder to be moved.".to_string();
    rename(&here, from, &old).map_err(|_| refused)?;
    rename(&here, &old, from).map_err(|_| format!("Your folder is safe, but it is now called {}.", plain(&old)))?;

    // Only the unfinished copy, which this made itself.
    let clean_up = || _ = crate::delete::remove(&part);
    if let Err(problem) = copy(from, &there, &part, &files, keeps_rules(plan), p) {
        clean_up();
        return Err(problem);
    }
    let give_up = |problem: String| {
        clean_up();
        Err(problem)
    };
    if rename(&here, from, &old).is_err() {
        return give_up("The folder couldn't be put aside, so it was left where it was.".into());
    }
    let put_back = || rename(&here, &old, from).is_ok();
    // It isn't where any program would look for it now, so a last look at what
    // changed and who still has it open is reliable.
    let changed = if let Some(program) = in_use(&old) {
        Some(busy(program))
    } else if list(&old, &Progress::default()).ok().as_ref() != Some(&files) {
        Some("Files in this folder changed while it was being copied, so it was left where it was.".into())
    } else {
        None
    };
    if let Some(problem) = changed {
        return give_up(if put_back() { problem } else { format!("Nothing was moved, but your folder is now called {}.", plain(&old)) });
    }
    if rename(&there, &part, to).is_err() {
        put_back();
        return give_up("The new folder couldn't be put in place, so nothing was moved.".into());
    }
    if link && std::os::unix::fs::symlink(to, from).is_err() {
        if put_back() {
            let _ = crate::delete::remove(to);
            return Err("The link couldn't be made, so nothing was moved.".into());
        }
        return Err(format!("The link couldn't be made. Both copies are safe: {} and {}.", plain(&old), plain(to)));
    }
    let leftover = crate::delete::remove(&old).is_err().then(|| plain(&old));
    let count = files.values().filter(|e| e.kind != Kind::Folder).count() as u64;
    Ok(Moved { files: count, bytes, to: plain(to), link, leftover })
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The last part of a path, as macOS wants it.
fn name_of(path: &Path) -> io::Result<CString> {
    bytes(Path::new(path.file_name().unwrap_or_default()))
}

/// Gives something in an open folder another name, unless that is taken.
fn rename(around: &File, from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (name_of(from)?, name_of(to)?);
    let around = around.as_raw_fd();
    let result = done(unsafe { libc::renameatx_np(around, from.as_ptr(), around, to.as_ptr(), libc::RENAME_EXCL) });
    match result {
        // Drives of other kinds only know the older way.
        Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => {
            let mut there: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstatat(around, to.as_ptr(), &mut there, libc::AT_SYMLINK_NOFOLLOW) } == 0 {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            done(unsafe { libc::renameat(around, from.as_ptr(), around, to.as_ptr()) })
        }
        result => result,
    }
}

/// Opens something in an open folder, and never what a link leads to.
fn open_in(around: &File, name: &CString, how: i32) -> io::Result<File> {
    let opened = unsafe { libc::openat(around.as_raw_fd(), name.as_ptr(), how | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
    if opened < 0 { Err(io::Error::last_os_error()) } else { Ok(unsafe { File::from_raw_fd(opened) }) }
}

/// Makes a folder that only this person can use until everything is there.
fn make_folder(around: &File, name: &CString) -> io::Result<File> {
    done(unsafe { libc::mkdirat(around.as_raw_fd(), name.as_ptr(), 0o700) })?;
    open_in(around, name, libc::O_RDONLY | libc::O_DIRECTORY)
}

/// Copies everything into a new folder. `keep` gives it the same permissions.
fn copy(from: &Path, there: &File, part: &Path, files: &BTreeMap<PathBuf, Entry>, keep: bool, p: &Progress) -> Result<(), String> {
    let source = guard::open_folder(from).map_err(|e| format!("This folder can't be read, so nothing was moved. {e}"))?;
    let target = name_of(part).and_then(|name| make_folder(there, &name)).map_err(|_| "Can't write to that folder. Choose another.")?;
    let mut inside: HashMap<&Path, Vec<(&Path, Entry)>> = HashMap::new();
    for (path, entry) in files {
        inside.entry(path.parent().unwrap_or(path)).or_default().push((path, *entry));
    }
    // Several at once, which makes most difference with many small files.
    let threads = readers(&plain(from)).min(readers(&plain(part)));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).stack_size(16 << 20).build();
    let work = Work { inside, keep, p };
    let it = Path::new("it");
    pool.map_err(|e| e.to_string())?.install(|| work.folder(&source, &target, Path::new("")))?;
    work.details(&source, &target).map_err(|e| failed(it, e))?;
    // Until now some of it may only be in memory, and the original goes next.
    flush(&target).map_err(|e| failed(it, e))
}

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
            self.one(from, to, path, entry).map_err(|e| failed(path, e))?
        })
    }

    fn one(&self, from: &File, to: &File, path: &Path, entry: &Entry) -> io::Result<Result<(), String>> {
        let name = name_of(path)?;
        if entry.kind == Kind::Link {
            copy_link(from, to, &name)?;
            self.p.files.fetch_add(1, Relaxed);
            return Ok(Ok(()));
        }
        let folder = entry.kind == Kind::Folder;
        // Without waiting: somebody could have put something else there.
        let source = open_in(from, &name, libc::O_RDONLY | libc::O_NONBLOCK | if folder { libc::O_DIRECTORY } else { 0 })?;
        if Entry::of(&source.metadata()?) != *entry {
            return Ok(Err(format!("{} changed while it was being copied, so nothing was moved.", path.display())));
        }
        if folder {
            let target = make_folder(to, &name)?;
            if let Err(problem) = self.folder(&source, &target, path) {
                return Ok(Err(problem));
            }
            self.details(&source, &target)?;
            return Ok(Ok(()));
        }
        let target = open_in(to, &name, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL)?;
        if !same_contents(&source, &target, self.p)? {
            return Ok(stopped(self.p).and(Err(format!("The copy of {} didn't match, so nothing was moved.", path.display()))));
        }
        self.details(&source, &target)?;
        target.sync_data().or_else(|_| done(unsafe { libc::fsync(target.as_raw_fd()) }))?;
        self.p.files.fetch_add(1, Relaxed);
        self.p.bytes.fetch_add(entry.length, Relaxed);
        Ok(Ok(()))
    }

    /// What else belongs to a file or folder: notes that Finder and programs
    /// attach, who may use it, whether it is hidden, and its dates.
    fn details(&self, from: &File, to: &File) -> io::Result<()> {
        notes(from, to, self.keep)?;
        let meta = from.metadata()?;
        let state = null_mut();
        let rules = unsafe { libc::fcopyfile(from.as_raw_fd(), to.as_raw_fd(), state, libc::COPYFILE_ACL) };
        let mode = to.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777));
        if self.keep {
            done(rules)?;
            mode?;
            // Only a group that this person is in can be given away.
            unsafe { libc::fchown(to.as_raw_fd(), libc::uid_t::MAX, meta.gid()) };
        }
        unsafe { libc::fchflags(to.as_raw_fd(), meta.st_flags() & (libc::UF_HIDDEN | libc::UF_NODUMP)) };
        dates(&meta, to)
    }
}

fn copy_link(from: &File, to: &File, name: &CString) -> io::Result<()> {
    let mut target = vec![0u8; libc::PATH_MAX as usize + 1];
    let length = unsafe { libc::readlinkat(from.as_raw_fd(), name.as_ptr(), target.as_mut_ptr() as _, target.len()) };
    if length < 0 {
        return Err(io::Error::last_os_error());
    }
    target.truncate(length as usize);
    let target = bytes(Path::new(OsStr::from_bytes(&target)))?;
    done(unsafe { libc::symlinkat(target.as_ptr(), to.as_raw_fd(), name.as_ptr()) })
}

/// Copies what is in an open file to a new one and reads that back. Says
/// whether it is the same.
fn same_contents(from: &File, to: &File, p: &Progress) -> io::Result<bool> {
    thread_local!(static BLOCKS: RefCell<[Vec<u8>; 2]> = const { RefCell::new([vec![], vec![]]) });
    // Otherwise what is read back would only come from memory.
    unsafe { libc::fcntl(to.as_raw_fd(), libc::F_NOCACHE, 1) };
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
                match from.read_at(&mut block[length..], at + length as u64)? {
                    0 => break,
                    n => length += n,
                }
            }
            if length == 0 {
                return Ok(to.metadata()?.len() == at);
            }
            to.write_all_at(&block[..length], at)?;
            to.read_exact_at(&mut back[..length], at)?;
            if block[..length] != back[..length] {
                return Ok(false);
            }
            at += length as u64;
        }
    })
}

/// Where a file was downloaded from, for example, which has macOS warn about
/// it, or the colour somebody gave it in Finder.
fn notes(from: &File, to: &File, keep: bool) -> io::Result<()> {
    // macOS looks after these itself and lets nobody else write them.
    const ITS_OWN: [&str; 4] = ["com.apple.provenance", "com.apple.macl", "com.apple.rootless", "com.apple.system."];
    let (from, to) = (from.as_raw_fd(), to.as_raw_fd());
    let size = unsafe { libc::flistxattr(from, null_mut(), 0, 0) };
    if size <= 0 {
        return if size == 0 || !keep { Ok(()) } else { Err(io::Error::last_os_error()) };
    }
    let mut names = vec![0u8; size as usize];
    let size = unsafe { libc::flistxattr(from, names.as_mut_ptr() as _, names.len(), 0) };
    names.truncate(size.max(0) as usize);
    for name in names.split(|b| *b == 0).filter(|name| !name.is_empty()) {
        if ITS_OWN.iter().any(|own| name.starts_with(own.as_bytes())) {
            continue;
        }
        let name = CString::new(name)?;
        let copied = (|| unsafe {
            let size = libc::fgetxattr(from, name.as_ptr(), null_mut(), 0, 0, 0);
            let mut value = vec![0u8; size.max(0) as usize];
            let got = libc::fgetxattr(from, name.as_ptr(), value.as_mut_ptr() as _, value.len(), 0, 0);
            if size < 0 || got != size {
                return Err(io::Error::last_os_error());
            }
            let value = if value.is_empty() { null() } else { value.as_ptr() };
            done(libc::fsetxattr(to, name.as_ptr(), value as _, got as usize, 0, 0))
        })();
        // Drives of other kinds may have no place for them.
        if keep {
            copied?;
        }
    }
    Ok(())
}

/// When it was made, changed and last used.
fn dates(meta: &fs::Metadata, to: &File) -> io::Result<()> {
    let time = |seconds: i64, rest: i64| libc::timespec { tv_sec: seconds, tv_nsec: rest };
    let mut made = time(meta.st_birthtime(), meta.st_birthtime_nsec());
    let mut what: libc::attrlist = unsafe { std::mem::zeroed() };
    what.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    what.commonattr = libc::ATTR_CMN_CRTIME;
    // Not every kind of drive remembers this one.
    unsafe { libc::fsetattrlist(to.as_raw_fd(), &raw mut what as _, &raw mut made as _, size_of_val(&made), 0) };
    let times = [time(meta.atime(), meta.atime_nsec()), time(meta.mtime(), meta.mtime_nsec())];
    done(unsafe { libc::futimens(to.as_raw_fd(), times.as_ptr()) })
}

/// Has the drive write down everything that it only keeps in memory.
fn flush(folder: &File) -> io::Result<()> {
    if unsafe { libc::fcntl(folder.as_raw_fd(), libc::F_FULLFSYNC) } == 0 {
        return Ok(());
    }
    done(unsafe { libc::fsync(folder.as_raw_fd()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A folder to move and a place to put it. The tests stay on one drive,
    /// so they build the plan themselves instead of asking `plan`.
    fn set_up(name: &str) -> (PathBuf, Plan) {
        let dir = PathBuf::from(guard::home()).join(format!("Stowaway test {} {name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fill(&dir.join("from/game"));
        fs::create_dir_all(dir.join("to")).unwrap();
        let plan = Plan { from: dir.join("from/game"), to: dir.join("to/game") };
        (dir, plan)
    }

    fn fill(game: &Path) {
        fs::create_dir_all(game.join("empty")).unwrap();
        fs::create_dir_all(game.join("data")).unwrap();
        fs::write(game.join("a & %b% é.txt"), "hello").unwrap();
        fs::write(game.join("data/big.bin"), vec![7u8; 3 << 20]).unwrap();
        fs::write(game.join("data/closed.txt"), "keep me").unwrap();
        fs::set_permissions(game.join("data/closed.txt"), fs::Permissions::from_mode(0o400)).unwrap();
        // This one stays inside, so it goes along.
        symlink("data/big.bin", game.join("near")).unwrap();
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
        assert_eq!((done.files, done.link, done.leftover), (4, true, None));
        assert!(fs::symlink_metadata(&plan.from).unwrap().file_type().is_symlink());
        // Through the link and directly.
        for place in ["from", "to"] {
            assert_eq!(fs::read_to_string(dir.join(place).join("game/a & %b% é.txt")).unwrap(), "hello");
            assert_eq!(fs::read_to_string(dir.join(place).join("game/data/closed.txt")).unwrap(), "keep me");
            assert_eq!(fs::read(dir.join(place).join("game/near")).unwrap().len(), 3 << 20);
            assert!(dir.join(place).join("game/empty").is_dir());
        }
        assert_eq!(fs::read_dir(dir.join("from")).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// What Finder shows about a file, and what it doesn't.
    #[test]
    fn nothing_about_a_file_is_lost() {
        let (dir, plan) = set_up("extras");
        let from = |p: &str| dir.join("from/game").join(p);
        let to = |p: &str| dir.join("to/game").join(p);
        let did = |program: &str, args: &[&str], on: PathBuf| {
            let done = std::process::Command::new(program).args(args).arg(on).output().unwrap();
            assert!(done.status.success(), "{program}: {}", String::from_utf8_lossy(&done.stderr));
            String::from_utf8_lossy(&done.stdout).into_owned()
        };
        // Marked as downloaded, tagged, hidden, with rules and dates of its own.
        did("/usr/bin/xattr", &["-w", "com.apple.quarantine", "0081;5f000000;Safari;"], from("data/big.bin"));
        did("/usr/bin/xattr", &["-w", "note", "for the folder"], from("data"));
        did("/bin/chmod", &["+a", "everyone deny delete"], from("data/closed.txt"));
        did("/usr/bin/chflags", &["hidden"], from("data/big.bin"));
        did("/bin/chmod", &["750"], from("data"));
        did("/usr/bin/touch", &["-t", "201501020304.05"], from("data/big.bin"));
        did("/usr/bin/touch", &["-t", "201601020304.05"], from("data"));
        let about = |p: PathBuf| {
            let meta = fs::metadata(&p).unwrap();
            let notes = did("/usr/bin/xattr", &["-l"], p.clone());
            let notes: Vec<String> = notes.lines().filter(|line| !line.contains("com.apple.provenance")).map(String::from).collect();
            // The first line has the name in it, the rest are the rules.
            let rules: Vec<String> = did("/bin/ls", &["-lde"], p).lines().skip(1).map(String::from).collect();
            (meta.mode(), meta.gid(), meta.st_flags(), meta.mtime(), meta.st_birthtime(), notes, rules)
        };
        let parts = ["", "data", "data/big.bin", "data/closed.txt", "a & %b% é.txt"];
        let before = parts.map(|p| about(from(p)));
        assert!(before[2].5.iter().any(|note| note.contains("Safari")) && before[3].6[0].contains("deny delete"), "{before:?}");
        let done = run(&plan, false, &Progress::default()).unwrap();
        assert_eq!(parts.map(|p| about(to(p))), before);
        // Its own rule keeps the original of that one from being deleted, and
        // that is said.
        assert_eq!(done.leftover, Some(plain(&beside(&plan.from, ".stowaway-old"))));
        did("/bin/chmod", &["-R", "-N"], dir.clone());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Another program swaps the folder a move goes to for a link.
    #[test]
    fn a_swapped_destination_is_not_written_to() {
        let (dir, plan) = set_up("swapped");
        fs::create_dir(dir.join("precious")).unwrap();
        fs::rename(dir.join("to"), dir.join("aside")).unwrap();
        symlink(dir.join("precious"), dir.join("to")).unwrap();
        assert!(run(&plan, true, &Progress::default()).unwrap_err().contains("isn't where it was"));
        assert_eq!(fs::read_dir(dir.join("precious")).unwrap().count(), 0);
        fs::remove_file(dir.join("to")).unwrap();
        fs::rename(dir.join("aside"), dir.join("to")).unwrap();
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_in_use_stops_it() {
        let (dir, plan) = set_up("busy");
        let mut other = std::process::Command::new("/usr/bin/tail").arg("-f").arg(dir.join("from/game/data/big.bin")).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let done = run(&plan, true, &Progress::default());
        other.kill().unwrap();
        other.wait().unwrap();
        assert_eq!(done.unwrap_err(), "tail has something in this folder open. Close it and try again.");
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn knows_who_has_a_file_open() {
        let list = "p10\ncme\nn/Users/sam/Game/a\np11\ncEditor\nftxt\nn/usr/lib/x\nn/Users/sam/Games\nn/Users/sam/Game/b\n";
        assert_eq!(who_has(list, "/Users/sam/Game", 10).as_deref(), Some("Editor"));
        assert_eq!(who_has(list, "/Users/sam/Gam", 10), None);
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
    fn what_would_break_is_refused() {
        let (dir, plan) = set_up("inner");
        let inner = dir.join("from/game/inner");
        symlink("../../to", &inner).unwrap();
        assert!(run(&plan, true, &Progress::default()).unwrap_err().contains("a link to something outside it"));
        fs::remove_file(&inner).unwrap();
        let made = std::process::Command::new("/usr/bin/mkfifo").arg(&inner).status().unwrap();
        assert!(made.success() && run(&plan, true, &Progress::default()).unwrap_err().contains("ordinary file"));
        fs::remove_file(&inner).unwrap();
        untouched(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_sensible_moves_are_planned() {
        let (dir, ours) = set_up("plan");
        assert!(plan(&ours.from, dir.join("to").to_str().unwrap()).unwrap_err().contains("same drive"));
        let home = guard::home();
        for place in [format!("{home}/Documents"), format!("{home}/Library"), home, "/System/Library/Fonts".into(), "/".into(), "/Applications".into()] {
            assert!(check_source(&place).is_err(), "{place} was allowed");
        }
        assert!(check_source(dir.join("from/game").to_str().unwrap()).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// From one drive to another and back, with a drive that is only a file:
    /// STOWAWAY_DRIVE=/Volumes/Name cargo test to_another_drive -- --ignored
    #[test]
    #[ignore]
    fn to_another_drive() {
        let other = PathBuf::from(std::env::var("STOWAWAY_DRIVE").expect("which drive?"));
        let (dir, ours) = set_up("other");
        let there = plan(&check_source(ours.from.to_str().unwrap()).unwrap(), other.to_str().unwrap()).unwrap();
        assert_eq!(there.to, other.join("game"));
        println!("rules are kept: {}, a link can be left: {}", keeps_rules(&there), can_link(&there));
        let done = run(&there, true, &Progress::default()).unwrap();
        assert_eq!((done.files, done.link), (4, can_link(&there)));
        assert_eq!(fs::read(other.join("game/data/big.bin")).unwrap(), vec![7u8; 3 << 20]);
        if done.link {
            fs::remove_file(&ours.from).unwrap();
        }
        assert!(fs::symlink_metadata(&ours.from).is_err());

        let p = Progress::default();
        crate::scan::scan(other.to_str().unwrap(), &p);
        assert_eq!(p.index.lock().unwrap().tree().kids.iter().filter(|kid| kid.name == "game").count(), 1);

        let home = dir.join("from");
        let back = plan(&check_source(done.to.as_str()).unwrap(), home.to_str().unwrap()).unwrap();
        run(&back, false, &Progress::default()).unwrap();
        untouched(&dir);
        assert!(!other.join("game").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
