//! Moves a folder to another drive.
//!
//! The order matters: copy, compare every byte, step aside, and only then
//! delete. If anything goes wrong or the PC loses power, there is always one
//! complete copy, and the original stays where it was until the new one has
//! been checked.

use crate::compress::allowed;
use crate::scan::{Progress, drive, long, readers};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// Room left on the other drive once everything is there.
const SPARE: u64 = 1 << 30;

#[derive(Clone, Debug)]
pub struct Plan {
    pub from: PathBuf,
    /// The full path the folder will have.
    pub to: PathBuf,
}

#[derive(serde::Serialize, Debug, PartialEq)]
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
    let text = plain(&real).to_lowercase();
    let home = std::env::var("USERPROFILE").unwrap_or_default().to_lowercase();
    let known = ["desktop", "documents", "downloads", "music", "pictures", "videos", "onedrive"];
    if known.iter().any(|name| text == format!("{home}\\{name}")) {
        return Err("Windows has its own way to move this one: right-click the folder in File \
                    Explorer, then Properties > Location. Folders inside it can be moved here."
            .into());
    }
    let me = std::env::current_exe().unwrap_or_default().to_string_lossy().to_lowercase();
    if me.starts_with(&format!("{text}\\")) {
        return Err("Stowaway is running from inside that folder.".into());
    }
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
    Ok(Plan { from: long(&source), to })
}

/// Links only make sense to a drive that is always there.
pub fn can_link(plan: &Plan) -> bool {
    let root: Vec<u16> =
        format!("{}\\", &plain(&plan.to)[..2]).encode_utf16().chain([0]).collect();
    const FIXED: u32 = 3;
    let from = plain(&plan.from);
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == FIXED && crate::scan::volume(&from[..2]).1 == "NTFS"
}

#[derive(PartialEq, Debug, Clone, Copy)]
struct Entry {
    folder: bool,
    length: u64,
    written: u64,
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
            if meta.is_dir() {
                waiting.push(path.clone());
            }
            let (length, written) =
                if meta.is_dir() { (0, 0) } else { (meta.file_size(), meta.last_write_time()) };
            found.insert(path, Entry { folder: meta.is_dir(), length, written });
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

    if let Err(problem) = copy(from, &part, &files, p) {
        // Only the unfinished copy, which this made itself.
        let _ = fs::remove_dir_all(&part);
        return Err(problem);
    }
    let give_up = |problem: &str| {
        let _ = fs::remove_dir_all(&part);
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
            let _ = fs::remove_dir_all(to);
            return Err("The link couldn't be made, so nothing was moved.".into());
        }
        return Err(format!("The link couldn't be made. Both copies are safe: {} and {}.", plain(&old), plain(to)));
    }
    let leftover = fs::remove_dir_all(&old).is_err().then(|| plain(&old));
    Ok(Moved {
        files: files.values().filter(|e| !e.folder).count() as u64,
        bytes,
        to: plain(to),
        link,
        leftover,
    })
}

fn copy(from: &Path, part: &Path, files: &BTreeMap<PathBuf, Entry>, p: &Progress) -> Result<(), String> {
    fs::create_dir(part).map_err(|_| "Can't write to that folder. Choose another.".to_string())?;
    let failed = |path: &Path, e: io::Error| format!("Couldn't copy {}, so nothing was moved. {e}", path.display());
    // In order of path, so a folder always comes before what is in it.
    for (path, _) in files.iter().filter(|(_, e)| e.folder) {
        fs::create_dir(part.join(path)).map_err(|e| failed(path, e))?;
    }
    // Several at once, which makes most difference with many small files.
    let threads = readers(&from.to_string_lossy()).min(readers(&part.to_string_lossy()));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    let files: Vec<_> = files.iter().filter(|(_, e)| !e.folder).collect();
    pool.install(|| {
        files.into_par_iter().try_for_each(|(path, entry)| {
            stopped(p)?;
            let (source, target) = (from.join(path), part.join(path));
            // Keeps dates and attributes as well as contents.
            fs::copy(&source, &target).map_err(|e| failed(path, e))?;
            if !same(&source, &target, p).map_err(|e| failed(path, e))? {
                stopped(p)?;
                return Err(format!("The copy of {} didn't match, so nothing was moved.", path.display()));
            }
            p.files.fetch_add(1, Relaxed);
            p.bytes.fetch_add(entry.length, Relaxed);
            Ok(())
        })
    })
}

fn same(a: &Path, b: &Path, p: &Progress) -> io::Result<bool> {
    const BLOCK: u64 = 1 << 20;
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut x, mut y) = (Vec::new(), Vec::new());
    loop {
        x.clear();
        y.clear();
        a.by_ref().take(BLOCK).read_to_end(&mut x)?;
        b.by_ref().take(BLOCK).read_to_end(&mut y)?;
        if x != y || p.stop.load(Relaxed) {
            return Ok(false);
        }
        if x.is_empty() {
            return Ok(true);
        }
    }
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
