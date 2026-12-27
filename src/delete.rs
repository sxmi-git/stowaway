//! Deletes what the person using it picked, to the Recycle Bin or for good.
//!
//! It takes two steps. `Fence::check` says no to places that Windows or
//! programs depend on, and what it lets through is measured and shown first.
//! Only then does one of the other two get to work on it.
//!
//! Deleting for good goes through open folders and never through paths, so
//! nobody can swap a folder for a link halfway and have something else
//! deleted. That matters most when this runs as an administrator. See `guard`.

use crate::guard;
use crate::explain::{Explanation, Guide, Places, Verdict, split};
use crate::index::Index;
use crate::scan::{self, Node, Progress, long, wide};
use rayon::prelude::*;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::UI::Shell::*;

/// Something that may be deleted.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The path as a scan or search found it.
    pub asked: String,
    /// The real one, with any links on the way to it followed.
    pub path: PathBuf,
    /// Only what is in it: programs expect to find the folder itself.
    pub contents: bool,
    /// What to know before deleting it.
    pub note: String,
    pub how: String,
}

#[derive(Default, Debug)]
pub struct Tally {
    pub in_use: AtomicU64,
    /// Needs an administrator, or belongs to somebody else.
    pub denied: AtomicU64,
    pub other: AtomicU64,
    /// Can't be put in the Recycle Bin: too large, or on a drive without one.
    pub no_bin: AtomicU64,
}

impl Tally {
    pub fn count(&self, which: fn(&Self) -> &AtomicU64) -> u64 {
        which(self).load(Relaxed)
    }

    fn left(&self, problem: &io::Error) {
        // Sharing violation, lock violation, running program, mapped file.
        let which = match problem.raw_os_error() {
            Some(32 | 33 | 1224) => &self.in_use,
            Some(5 | 1314) => &self.denied,
            // Already gone, which is what was wanted.
            Some(2 | 3) => return,
            // Something in it was left, and that has been counted.
            Some(145) => return,
            _ => &self.other,
        };
        which.fetch_add(1, Relaxed);
    }
}

pub fn plain(path: &Path) -> String {
    path.to_string_lossy().trim_start_matches(r"\\?\").to_string()
}

fn known(folder: &windows_sys::core::GUID) -> Option<String> {
    guard::known(folder).map(|path| path.to_lowercase())
}

/// The places that nothing may happen to. All in lower case.
pub struct Fence {
    windows: String,
    /// Folders that have to stay, and so do the ones they are in.
    stay: Vec<String>,
    /// Where everybody's own folders are, and which is ours.
    users: String,
    home: String,
    /// Where Stowaway itself is, and what it remembers.
    own: Vec<String>,
    /// Folders that are the same online and on other devices.
    online: Vec<String>,
}

const WHOLE: &str = "Windows and your programs expect this folder to be there. Open it and delete what is inside instead.";
const WINDOWS: &str = "This belongs to Windows, so it is off limits. Deleting it can stop the PC starting.";

/// Whether a path is a folder or something in it. Both in lower case.
pub fn within(inner: &str, outer: &str) -> bool {
    !outer.is_empty() && inner.starts_with(outer) && matches!(inner.as_bytes().get(outer.len()), None | Some(b'\\'))
}

impl Fence {
    pub fn of_this_pc(data: Option<&Path>) -> Self {
        let lower = |key: &str| std::env::var(key).unwrap_or_default().trim_end_matches('\\').to_lowercase();
        let home = known(&FOLDERID_Profile).unwrap_or_else(|| lower("USERPROFILE"));
        let mut online: Vec<String> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].map(lower).into();
        online.extend(known(&FOLDERID_SkyDrive));
        // Work and school accounts each have their own, and may be signed out.
        online.extend(fs::read_dir(&home).into_iter().flatten().flatten().filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            (name == "onedrive" || name.starts_with("onedrive - ")).then(|| format!("{home}\\{name}"))
        }));
        online.retain(|p| !p.is_empty());
        let mut stay: Vec<String> = [
            FOLDERID_UserProfiles, FOLDERID_Public, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
            FOLDERID_ProgramFilesX86, FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesCommonX86,
            FOLDERID_UserProgramFiles, FOLDERID_RoamingAppData, FOLDERID_LocalAppData,
            FOLDERID_LocalAppDataLow, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
            FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos, FOLDERID_SavedGames,
            FOLDERID_Screenshots, FOLDERID_CameraRoll, FOLDERID_Contacts, FOLDERID_Favorites,
            FOLDERID_Links, FOLDERID_SavedSearches, FOLDERID_StartMenu, FOLDERID_CommonStartMenu,
            FOLDERID_Startup, FOLDERID_CommonStartup, FOLDERID_SendTo, FOLDERID_Fonts,
            FOLDERID_PublicDesktop, FOLDERID_PublicDocuments, FOLDERID_PublicDownloads,
            FOLDERID_PublicMusic, FOLDERID_PublicPictures, FOLDERID_PublicVideos,
        ]
        .iter()
        .filter_map(known)
        .collect();
        stay.extend(["LOCALAPPDATA", "APPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "TEMP", "TMP"].map(lower));
        stay.push(home.clone());
        stay.extend(online.iter().cloned());
        stay.retain(|p| !p.is_empty());
        let me = std::env::current_exe().unwrap_or_default();
        Self {
            windows: crate::system::windows_folder().to_lowercase(),
            stay,
            users: home.rsplit_once('\\').map_or(String::new(), |(users, _)| users.to_string()),
            home,
            own: me.parent().into_iter().chain(data).map(|p| plain(p).to_lowercase()).collect(),
            online,
        }
    }

    /// Says whether these may be deleted, and if not, why. The paths are as
    /// they were found by a scan or search.
    pub fn check(&self, paths: &[String]) -> Result<Vec<Target>, String> {
        let mut guides: HashMap<String, Guide> = HashMap::new();
        let mut targets: Vec<Target> = vec![];
        for path in paths {
            let target = self.check_one(path, &mut guides).map_err(|problem| match paths.len() {
                1 => problem,
                _ => format!("{}: {problem}", path.rsplit('\\').next().unwrap_or(path)),
            })?;
            targets.push(target);
        }
        // Something in a folder that goes as well needs no turn of its own.
        targets.sort_by_key(|t| plain(&t.path).to_lowercase());
        let lower = |t: &Target| plain(&t.path).to_lowercase();
        let mut kept: Vec<Target> = vec![];
        for target in targets {
            if !kept.iter().any(|k| within(&lower(&target), &lower(k))) {
                kept.push(target);
            }
        }
        Ok(kept)
    }

    /// The same question about moving a folder somewhere else. `real` has to
    /// be free of links.
    pub fn may_move(&self, real: &Path) -> Result<(), String> {
        let text = plain(real).to_lowercase();
        let drive = plain(real).get(..2).unwrap_or_default().to_string();
        let meta = fs::symlink_metadata(real).map_err(|_| "That folder can't be opened.")?;
        let guide = Guide::new(&drive, &Places::of_this_pc(&drive));
        match self.look(real, &text, &meta, &guide) {
            Err(problem) if problem == WHOLE => Err("Windows and your programs expect this folder to be there. Choose one inside it.".into()),
            Err(problem) => Err(problem.replace("Open the folder and delete something smaller.", "Choose something smaller.")),
            Ok(_) => Ok(()),
        }
    }

    fn check_one(&self, path: &str, guides: &mut HashMap<String, Guide>) -> Result<Target, String> {
        const LOST: &str = "It isn't there any more, or it can't be opened.";
        let (around, name) = path.rsplit_once('\\').ok_or("Choose something inside the drive.")?;
        if name.is_empty() || name.contains(['/', ':']) || name.chars().all(|c| c == '.') {
            return Err("Choose something inside the drive.".into());
        }
        let place = fs::canonicalize(long(around)).map_err(|_| LOST)?;
        // The question shows the path as it was found, so it has to be that very
        // place. The letter of a drive may stand for a folder, though.
        let (drive, rest) = around.split_at_checked(2).ok_or(LOST)?;
        let top = fs::canonicalize(long(drive)).map_err(|_| LOST)?;
        let same = |a: &Path, b: &Path| plain(a).trim_end_matches('\\').to_lowercase() == plain(b).trim_end_matches('\\').to_lowercase();
        if !same(&place, &top.join(rest.trim_start_matches('\\'))) {
            return Err("A folder on the way there is a link now, so this would delete something somewhere else. Scan again first.".into());
        }
        let real = place.join(name);
        let meta = fs::symlink_metadata(&real).map_err(|_| LOST)?;
        let text = plain(&real).to_lowercase();
        if text.as_bytes().get(1) != Some(&b':') {
            return Err("Only things on a drive in this PC can be deleted here.".into());
        }
        let drive = plain(&real)[..2].to_string();
        let guide = guides.entry(drive).or_insert_with_key(|d| Guide::new(d, &Places::of_this_pc(d)));
        Ok(Target { asked: path.to_string(), ..self.look(&real, &text, &meta, guide)? })
    }

    fn look(&self, real: &Path, text: &str, meta: &fs::Metadata, guide: &Guide) -> Result<Target, String> {
        let parts = split(&text[2..]);
        let folder = meta.is_dir();
        let link = meta.file_type().is_symlink();
        let about = guide.about(&parts, !folder);
        let exactly = about.is_some_and(|(_, n)| n == parts.len());
        // What the explanations call safe, even where the rest is off limits.
        let safe = about.is_some_and(|(e, _)| e.verdict == Verdict::Safe);
        // Not because somebody had Windows look for their own folders in there.
        let known_safe = safe && about.is_some_and(|(e, _)| e.paths.iter().any(|p| p.starts_with("{windows}")));

        const FILES: [&str; 10] = [
            "pagefile.sys", "swapfile.sys", "hiberfil.sys", "bootmgr", "bootnxt", "bootsect.bak",
            "dumpstack.log", "dumpstack.log.tmp", "ntldr", "bootstat.dat",
        ];
        const FOLDERS: [&str; 7] = [
            "system volume information", "boot", "efi", "recovery", "windows.old", "config.msi", "documents and settings",
        ];
        let top = parts.first().map_or("", String::as_str);
        if top.starts_with("$recycle.bin") {
            return Err("This is the Recycle Bin. You can empty it in Free up space.".into());
        }
        if top == "windows.old" || top.starts_with("$windows.~") {
            return Err("Windows removes this itself: Settings > System > Storage > Temporary files.".into());
        }
        if top.starts_with('$') || FOLDERS.contains(&top) || (parts.len() == 1 && FILES.contains(&top)) {
            return Err(WINDOWS.into());
        }
        const HIDDEN_BY_WINDOWS: u32 = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
        if parts.len() == 1 && meta.file_attributes() & HIDDEN_BY_WINDOWS == HIDDEN_BY_WINDOWS {
            return Err(WINDOWS.into());
        }
        if within(text, &self.windows) && !known_safe || within(&self.windows, text) {
            return Err(WINDOWS.into());
        }
        if parts.iter().any(|p| p == "windowsapps") {
            return Err("Apps from the Microsoft Store are removed in Settings > Apps > Installed apps.".into());
        }
        if within(text, &self.users) && text != self.users {
            let whose = text[self.users.len() + 1..].split('\\').next().unwrap_or_default();
            if format!("{}\\{whose}", self.users) != self.home && whose != "public" {
                return Err("This belongs to somebody else who uses this PC.".into());
            }
        }
        if self.own.iter().any(|own| within(own, text)) {
            return Err("Stowaway is in there itself. To remove it, uninstall it in Settings > Apps.".into());
        }
        // A folder for temporary files is both: it stays, what is in it can go.
        let contents = folder && !link && safe && exactly;
        if self.stay.iter().any(|stay| within(stay, text)) && !contents {
            return Err(WHOLE.into());
        }
        if let Some((e, n)) = about.filter(|(e, _)| e.verdict == Verdict::Keep) {
            let name = named(e, &parts[..n]);
            let how = if e.how.is_empty() { String::new() } else { format!(" {}", e.how) };
            return Err(format!("{name} is best left alone. {}{how}", e.if_deleted));
        }
        if folder
            && !link
            && let Some(e) = guide.best_left(real, &parts)
        {
            return Err(format!("{} is inside, and that is best left alone. Open the folder and delete something smaller.", e.name));
        }

        let mut note = String::new();
        let mut how = String::new();
        if let Some((e, n)) = about {
            let place = format!("{}\\{}", &text[..2], parts[..n].join("\\"));
            if n == parts.len() {
                (note, how) = (e.if_deleted.clone(), e.how.clone());
            } else if e.each && !self.stay.contains(&place) {
                note = format!("This is part of {}. {}", named(e, &parts[..n]), e.if_deleted);
                how = e.how.clone();
            } else if safe {
                note = e.if_deleted.clone();
            }
        }
        if self.online.iter().any(|o| within(text, o)) {
            note = "This is in OneDrive, so it also goes from OneDrive online and from your other devices.".into();
        }
        Ok(Target { asked: String::new(), path: real.to_path_buf(), contents, note, how })
    }
}

fn named(e: &Explanation, path: &[String]) -> String {
    e.name.replace("{folder}", path.last().map_or("", String::as_str))
}

/// How much something holds.
#[derive(Default)]
pub struct Weight {
    pub bytes: u64,
    pub files: u64,
    pub types: Vec<(String, u64, u64)>,
    /// None when it isn't there.
    pub node: Option<Node>,
}

pub fn weigh(path: &Path, p: &Progress) -> Weight {
    let Ok(meta) = fs::symlink_metadata(path) else { return Weight::default() };
    if meta.file_type().is_symlink() {
        return Weight { node: Some(Node { is_file: !meta.is_dir(), ..Default::default() }), ..Default::default() };
    }
    if meta.is_dir() {
        *p.index.lock().unwrap() = Index::new(&plain(path), false);
        scan::walk_into(path, 0, p);
        let mut index = std::mem::take(&mut *p.index.lock().unwrap());
        index.settle(1, &p.stop);
        let node = index.tree();
        return Weight { bytes: node.size, files: node.files, types: index.types(), node: Some(node) };
    }
    let bytes = scan::on_disk(path, meta.file_size(), meta.file_attributes());
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ending = name.rfind('.').filter(|at| *at > 0).map_or("", |at| &name[at + 1..]).to_string();
    let node = Node { size: bytes, files: 1, is_file: true, ..Default::default() };
    Weight { bytes, files: 1, types: vec![(ending, bytes, 1)], node: Some(node) }
}

/// The full length of everything in it, which is what the Recycle Bin counts.
pub fn length(path: &Path) -> u64 {
    fn inside(path: &Path, depth: usize) -> u64 {
        let (mut total, mut folders) = (0, vec![]);
        let _ = scan::look(path, &mut vec![], &mut |e| {
            if e.link || e.name == [b'.' as u16] || e.name == [b'.' as u16; 2] {
            } else if e.attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                total += e.size;
            } else if depth < scan::DEEPEST {
                folders.push(OsString::from_wide(e.name));
            }
        });
        total + folders.into_par_iter().map(|name| inside(&path.join(name), depth + 1)).sum::<u64>()
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => 0,
        Ok(meta) if meta.is_dir() => inside(path, 0),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    }
}

/// Whether the Recycle Bin would take this very thing. It goes by ordinary
/// paths, where dots and spaces at the end don't count: asked for `notes.` it
/// would take `notes`.
fn bin_finds(path: &Path) -> bool {
    let path = plain(path);
    std::path::absolute(&path).is_ok_and(|found| found.as_os_str() == path.as_str())
}

/// Whether the Recycle Bin has room for all of this. If not, Windows would
/// delete it for good, or push out what was there before.
pub fn fits_bin(targets: &[Target]) -> bool {
    if !targets.iter().all(|target| bin_finds(&target.path)) {
        return false;
    }
    let mut drives: HashMap<String, u64> = HashMap::new();
    for target in targets {
        *drives.entry(plain(&target.path)[..2].to_string()).or_default() += length(&target.path);
    }
    drives.iter().all(|(drive, bytes)| *bytes < crate::system::bin_room(drive))
}

// ---- For good --------------------------------------------------------------

/// Deletes an open file, link or empty folder.
fn erase(file: &File) -> io::Result<()> {
    fn set<T>(file: &File, what: i32, value: &T) -> io::Result<()> {
        let ok = unsafe {
            SetFileInformationByHandle(file.as_raw_handle() as _, what, value as *const T as _, size_of::<T>() as u32)
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
    let flags = FILE_DISPOSITION_FLAG_DELETE
        | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
        | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE;
    let result = set(file, FileDispositionInfoEx, &FILE_DISPOSITION_INFO_EX { Flags: flags });
    // USB sticks with another format only know the older way.
    if matches!(&result, Err(e) if matches!(e.raw_os_error(), Some(1 | 50 | 87))) {
        return set(file, FileDispositionInfo, &FILE_DISPOSITION_INFO { DeleteFile: true });
    }
    result
}

const ANYBODY: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// Deletes one thing of Stowaway's own for good, with everything in it.
pub fn remove(path: &Path) -> io::Result<()> {
    let target = Target { asked: plain(path), path: path.to_path_buf(), contents: false, note: String::new(), how: String::new() };
    for_good(&[target], &Progress::default());
    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::other("some of it couldn't be deleted")),
        Err(_) => Ok(()),
    }
}

/// Deletes for good, leaving out what is in use.
pub fn for_good(targets: &[Target], p: &Progress) -> Tally {
    let tally = Tally::default();
    for target in targets {
        if p.stop.load(Relaxed) {
            break;
        }
        let result = (|| {
            let meta = fs::symlink_metadata(&target.path)?;
            let folder = meta.is_dir() && !meta.file_type().is_symlink();
            let access = if target.contents { 0 } else { DELETE } | if folder { FILE_LIST_DIRECTORY } else { 0 };
            let file = guard::open(&target.path, access)?;
            if folder {
                clear(&file, &target.path, 0, &tally, p);
            }
            if target.contents || p.stop.load(Relaxed) {
                return Ok(());
            }
            erase(&file)?;
            if !folder {
                p.files.fetch_add(1, Relaxed);
                p.bytes.fetch_add(meta.file_size(), Relaxed);
            }
            Ok(())
        })();
        if let Err(problem) = result {
            tally.left(&problem);
        }
    }
    tally
}

/// Deletes everything in a folder. `path` is only for drives that can't list
/// an open one.
fn clear(folder: &File, path: &Path, depth: usize, tally: &Tally, p: &Progress) {
    struct Inside {
        name: Vec<u16>,
        folder: bool,
        size: u64,
    }
    let mut inside = vec![];
    let listed = scan::list(folder, path, &mut vec![], &mut |e| {
        if e.name != [b'.' as u16] && e.name != [b'.' as u16; 2] {
            let folder = e.attributes & FILE_ATTRIBUTE_DIRECTORY != 0 && !e.link;
            inside.push(Inside { name: e.name.to_vec(), folder, size: e.size });
        }
    });
    if let Err(problem) = listed {
        return tally.left(&problem);
    }
    // Deeper than anything real, and each level needs some memory.
    if depth > 2000 {
        return tally.left(&io::Error::other("too deep"));
    }
    inside.into_par_iter().for_each(|e| {
        if p.stop.load(Relaxed) {
            return;
        }
        let access = DELETE | if e.folder { FILE_LIST_DIRECTORY } else { 0 };
        let result = guard::open_in(folder, &e.name, access, ANYBODY).and_then(|file| {
            if e.folder {
                clear(&file, &path.join(OsString::from_wide(&e.name)), depth + 1, tally, p);
                if p.stop.load(Relaxed) {
                    return Ok(());
                }
            }
            erase(&file)?;
            if !e.folder {
                p.files.fetch_add(1, Relaxed);
                p.bytes.fetch_add(e.size, Relaxed);
            }
            Ok(())
        });
        if let Err(problem) = result {
            tally.left(&problem);
        }
    });
}

// ---- The Recycle Bin --------------------------------------------------------

/// What Windows calls while it works through a list.
#[windows::core::implement(windows::Win32::UI::Shell::IFileOperationProgressSink)]
struct Watcher {
    shared: std::rc::Rc<Seen>,
}

#[derive(Default)]
struct Seen {
    stop: std::cell::Cell<bool>,
    /// Windows was about to delete something for good instead.
    no_bin: std::cell::Cell<bool>,
    problem: std::cell::Cell<Option<i32>>,
    /// Where in the bin things ended up.
    arrived: std::cell::RefCell<Vec<PathBuf>>,
}

mod bin {
    use super::{Seen, Watcher_Impl};
    use std::path::PathBuf;
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::UI::Shell::*;
    use windows::core::{HRESULT, PCWSTR, Ref, Result};

    type Item<'a> = Ref<'a, IShellItem>;

    impl Watcher_Impl {
        fn seen(&self) -> &Seen {
            &self.shared
        }
    }

    impl IFileOperationProgressSink_Impl for Watcher_Impl {
        /// Without this flag Windows won't even try to use the bin.
        fn PreDeleteItem(&self, flags: u32, _: Item) -> Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.seen().no_bin.set(true);
                return Err(E_ABORT.into());
            }
            if self.seen().stop.get() { Err(E_ABORT.into()) } else { Ok(()) }
        }
        fn PostDeleteItem(&self, _: u32, _: Item, result: HRESULT, new: Item) -> Result<()> {
            if result.is_err() {
                self.seen().problem.set(Some(result.0));
            }
            if let Some(new) = new.as_ref()
                && let Ok(name) = unsafe { new.GetDisplayName(SIGDN_FILESYSPATH) }
            {
                let text = unsafe { name.to_string() }.unwrap_or_default();
                unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as _)) };
                self.seen().arrived.borrow_mut().push(PathBuf::from(text));
            }
            Ok(())
        }
        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Item, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Result<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Result<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Item, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(&self, _: u32, _: Item, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Item) -> Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }
}

/// Moves things to the Recycle Bin. Returns where they ended up as well, which
/// only the tests need.
pub fn to_bin(targets: &[Target], p: &Progress) -> (Tally, Vec<PathBuf>) {
    use windows::Win32::System::Com::*;
    let tally = Tally::default();
    let mut arrived = vec![];
    if !fits_bin(targets) {
        tally.no_bin.fetch_add(targets.len() as u64, Relaxed);
        return (tally, arrived);
    }
    let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    for target in targets {
        // Held open while Windows works by path, so that it stays the same place.
        let around = if target.contents { Some(target.path.as_path()) } else { target.path.parent() };
        let held = match around.map(guard::open_folder) {
            Some(Ok(held)) => held,
            Some(Err(problem)) => {
                tally.left(&problem);
                continue;
            }
            None => continue,
        };
        let mut paths: Vec<PathBuf> = if target.contents {
            fs::read_dir(&target.path).into_iter().flatten().flatten().map(|e| e.path()).collect()
        } else {
            vec![target.path.clone()]
        };
        paths.retain(|path| {
            let finds = bin_finds(path);
            tally.other.fetch_add(!finds as u64, Relaxed);
            finds
        });
        for some in paths.chunks(64) {
            if some.len() > 1 {
                recycle(some, p, &mut arrived);
            }
            // One that can't go stops the rest of its batch, so whatever is
            // still there gets a turn of its own.
            for one in some {
                if p.stop.load(Relaxed) || fs::symlink_metadata(one).is_err() {
                    continue;
                }
                let (no_bin, problem) = recycle(std::slice::from_ref(one), p, &mut arrived);
                if fs::symlink_metadata(one).is_err() || p.stop.load(Relaxed) {
                    continue;
                }
                match (no_bin, problem) {
                    (true, _) => _ = tally.no_bin.fetch_add(1, Relaxed),
                    (_, Some(problem)) => tally.left(&problem),
                    _ => _ = tally.other.fetch_add(1, Relaxed),
                }
            }
            p.files.fetch_add(some.len() as u64, Relaxed);
        }
        drop(held);
    }
    if ready {
        unsafe { CoUninitialize() };
    }
    (tally, arrived)
}

/// One request to Windows. Tells whether there was no bin to put it in, and
/// what else went wrong.
fn recycle(paths: &[PathBuf], p: &Progress, arrived: &mut Vec<PathBuf>) -> (bool, Option<io::Error>) {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::PCWSTR;
    let shared = std::rc::Rc::new(Seen::default());
    shared.stop.set(p.stop.load(Relaxed));
    let result = (|| -> windows::core::Result<()> {
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // The last one makes Windows ask, whatever else was agreed, before
            // it deletes something for good because the bin can't take it.
            work.SetOperationFlags(FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOF_NO_UI | FOF_WANTNUKEWARNING)?;
            let watcher: IFileOperationProgressSink = Watcher { shared: shared.clone() }.into();
            for path in paths {
                let name = wide(&plain(path));
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
                work.DeleteItem(&item, &watcher)?;
            }
            work.PerformOperations()
        }
    })();
    arrived.append(&mut shared.arrived.borrow_mut());
    // The shell has numbers of its own for the usual problems.
    let code = shared.problem.get().or(result.err().map(|e| e.code().0));
    let problem = code.map(|code| match windows::core::HRESULT(code) {
        COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => io::Error::from_raw_os_error(32),
        COPYENGINE_E_ACCESS_DENIED_SRC | COPYENGINE_E_REQUIRES_ELEVATION => io::Error::from_raw_os_error(5),
        COPYENGINE_E_PATH_NOT_FOUND_SRC => io::Error::from_raw_os_error(2),
        _ if code as u32 >> 16 == 0x8007 => io::Error::from_raw_os_error(code & 0xFFFF),
        _ => io::Error::other("it could not be moved"),
    });
    (shared.no_bin.get(), problem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::AtomicU32;

    /// A folder of its own for each test, gone when the test is over.
    struct Yard(PathBuf);

    impl Yard {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("stowaway-delete-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed));
            let folder = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
        fn file(&self, path: &str, bytes: usize) -> PathBuf {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, vec![7; bytes]).unwrap();
            file
        }
        fn target(&self, path: &str, contents: bool) -> Vec<Target> {
            let path = self.0.join(path);
            vec![Target { asked: plain(&path), path, contents, note: String::new(), how: String::new() }]
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn left(tally: &Tally) -> [u64; 4] {
        [&tally.in_use, &tally.denied, &tally.other, &tally.no_bin].map(|n| n.load(Relaxed))
    }

    fn junction(at: &Path, to: &Path) {
        let done = crate::guard::silently("cmd")
            .args(["/c", "mklink", "/J", &plain(at), &plain(to)])
            .output()
            .unwrap();
        assert!(done.status.success());
    }

    #[test]
    fn a_folder_goes_with_everything_in_it() {
        let yard = Yard::new();
        for i in 0..300 {
            yard.file(&format!(r"old\{}\{i}.txt", i % 7), 100);
        }
        yard.file(r"stays.txt", 5);
        // Read only, and a path longer than the usual limit.
        let locked = yard.file(r"old\read only.txt", 10);
        let mut rights = fs::metadata(&locked).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&locked, rights).unwrap();
        yard.file(&format!(r"old\{}\{}\deep.txt", "a".repeat(200), "b".repeat(200)), 10);
        let p = Progress::default();
        assert_eq!(left(&for_good(&yard.target("old", false), &p)), [0; 4]);
        assert!(!yard.0.join("old").exists());
        assert!(yard.0.join("stays.txt").exists());
        assert_eq!(p.files.load(Relaxed), 302);
        assert_eq!(p.bytes.load(Relaxed), 30_020);
    }

    #[test]
    fn one_file_and_an_emptied_folder() {
        let yard = Yard::new();
        yard.file(r"cache\a\1.bin", 10);
        yard.file(r"cache\2.bin", 10);
        yard.file("one.txt", 10);
        let p = Progress::default();
        assert_eq!(left(&for_good(&yard.target("one.txt", false), &p)), [0; 4]);
        assert_eq!(left(&for_good(&yard.target("cache", true), &p)), [0; 4]);
        assert!(!yard.0.join("one.txt").exists());
        assert_eq!(fs::read_dir(yard.0.join("cache")).unwrap().count(), 0);
        // Asked again, there is nothing to do and nothing goes wrong.
        assert_eq!(left(&for_good(&yard.target("one.txt", false), &p)), [0; 4]);
    }

    #[test]
    fn what_a_link_points_to_stays() {
        let yard = Yard::new();
        let precious = yard.file(r"precious\photo.jpg", 10);
        yard.file(r"old\a.txt", 10);
        junction(&yard.0.join(r"old\link"), &yard.0.join("precious"));
        junction(&yard.0.join("another"), &yard.0.join("precious"));
        let p = Progress::default();
        assert_eq!(left(&for_good(&yard.target("old", false), &p)), [0; 4]);
        assert_eq!(left(&for_good(&yard.target("another", false), &p)), [0; 4]);
        assert!(!yard.0.join("old").exists() && yard.0.join("another").symlink_metadata().is_err());
        assert!(precious.exists());
    }

    /// Somebody swaps a folder on the way for a link after it was checked.
    #[test]
    fn a_swapped_folder_is_not_followed() {
        let yard = Yard::new();
        let precious = yard.file(r"precious\sub\photo.jpg", 10);
        yard.file(r"mine\sub\a.txt", 10);
        let targets = yard.target(r"mine\sub", false);
        fs::rename(yard.0.join("mine"), yard.0.join("aside")).unwrap();
        junction(&yard.0.join("mine"), &yard.0.join("precious"));
        let p = Progress::default();
        assert_eq!(left(&for_good(&targets, &p)), [0, 0, 1, 0]);
        assert_eq!(left(&to_bin(&targets, &p).0), [0, 0, 1, 0]);
        assert!(precious.exists());
    }

    #[test]
    fn files_in_use_stay_and_the_rest_goes() {
        let yard = Yard::new();
        let busy = yard.file(r"cache\deep\busy.log", 10);
        yard.file(r"cache\deep\free.log", 10);
        yard.file(r"cache\other.log", 10);
        let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&busy).unwrap();
        assert_eq!(left(&for_good(&yard.target("cache", false), &Progress::default())), [1, 0, 0, 0]);
        assert!(busy.exists() && !yard.0.join(r"cache\deep\free.log").exists());
        assert!(!yard.0.join(r"cache\other.log").exists());
        drop(held);
    }

    #[test]
    fn a_stop_is_heard() {
        let yard = Yard::new();
        let file = yard.file(r"old\a.txt", 10);
        let p = Progress::default();
        p.stop.store(true, Relaxed);
        for_good(&yard.target("old", false), &p);
        to_bin(&yard.target("old", false), &p);
        assert!(file.exists());
    }

    fn fence() -> Fence {
        let list = |paths: &[&str]| paths.iter().map(|p| p.to_string()).collect();
        Fence {
            windows: r"c:\windows".into(),
            stay: list(&[
                r"c:\users", r"c:\users\public", r"c:\users\sam", r"c:\users\sam\appdata\local",
                r"c:\users\sam\appdata\roaming", r"c:\users\sam\appdata\local\temp", r"c:\programdata",
                r"c:\program files", r"c:\program files (x86)", r"d:\my files\documents",
                r"c:\users\sam\downloads", r"c:\users\sam\onedrive",
            ]),
            users: r"c:\users".into(),
            home: r"c:\users\sam".into(),
            own: list(&[r"c:\program files\stowaway", r"c:\users\sam\appdata\local\stowaway"]),
            online: list(&[r"c:\users\sam\onedrive"]),
        }
    }

    /// What the fence says about a made-up path.
    fn ask(path: &str) -> Result<Target, String> {
        let yard = Yard::new();
        let file = path.rsplit('\\').next().unwrap().contains('.') && !path.ends_with(".old");
        let real = if file { yard.file("a.txt", 1) } else { yard.0.clone() };
        let places = Places::made_up();
        fence().look(&real, &path.to_lowercase(), &fs::symlink_metadata(&real).unwrap(), &Guide::new(&path[..2], &places))
    }

    #[test]
    fn what_windows_and_programs_need_is_off_limits() {
        for path in [
            r"C:\Windows", r"C:\Windows\System32", r"C:\Windows\explorer.exe", r"C:\Windows\WinSxS\x",
            r"C:\pagefile.sys", r"C:\hiberfil.sys", r"C:\$Recycle.Bin", r"C:\$Recycle.Bin\S-1-5\$R1.txt",
            r"C:\System Volume Information", r"C:\Windows.old", r"C:\$WINDOWS.~BT\Sources", r"C:\Recovery",
            r"D:\$RECYCLE.BIN", r"D:\System Volume Information", r"C:\$Extend",
            r"C:\Program Files", r"C:\Program Files (x86)", r"C:\ProgramData", r"C:\Users", r"C:\Users\Public",
            r"C:\Program Files\WindowsApps\Game", r"D:\WindowsApps\Game", r"C:\Program Files\Common Files\x",
            r"C:\Program Files (x86)\Microsoft\Edge", r"C:\ProgramData\Package Cache\{1}",
            r"C:\ProgramData\Microsoft\Windows Defender",
            r"C:\Users\sam", r"C:\Users\sam\AppData", r"C:\Users\sam\AppData\Local", r"C:\Users\sam\Downloads",
            r"C:\Users\sam\OneDrive", r"D:\My files\Documents", r"D:\My files",
            r"C:\Users\alex", r"C:\Users\alex\Documents\diary.txt",
            r"C:\Program Files\Stowaway", r"C:\Users\sam\AppData\Local\Stowaway",
            r"C:\Users\sam\AppData\Local\Google\Chrome\User Data", r"C:\Users\sam\AppData\Local\Packages\App",
            r"C:\Users\sam\AppData\Local\Google\Chrome\User Data\Default\Bookmarks",
        ] {
            assert!(ask(path).is_err(), "{path} could be deleted");
        }
    }

    #[test]
    fn what_is_yours_can_go() {
        for path in [
            r"C:\Users\sam\Downloads\setup.exe", r"C:\Users\sam\Downloads\Holiday", r"D:\Games\Old", r"D:\film.mkv",
            r"C:\Users\Public\Videos\a.mp4", r"C:\ProgramData\Leftover", r"C:\Users\sam\AppData\Local\Leftover",
            r"C:\Windows\MEMORY.DMP", r"C:\Windows\Temp\setup.log", r"C:\Program Files\Old Program",
            r"C:\WindowsOld", r"C:\Users\sam\AppData\Local\Google\Chrome\User Data\Default\Cache\f.1",
        ] {
            let target = ask(path);
            assert!(target.as_ref().is_ok_and(|t| !t.contents), "{path}: {target:?}");
        }
        // The folder itself stays.
        for path in [
            r"C:\Users\sam\AppData\Local\Temp", r"C:\Windows\Temp", r"C:\Windows\SoftwareDistribution\Download",
            r"C:\Users\sam\AppData\Local\Google\Chrome\User Data\Default\Cache", r"C:\Users\sam\AppData\Local\npm-cache",
        ] {
            assert!(ask(path).unwrap().contents, "{path}");
        }
        assert!(ask(r"C:\Users\sam\OneDrive\a.txt").unwrap().note.contains("other devices"));
        assert!(ask(r"C:\Program Files\Editor\bin\x.dll").unwrap().note.starts_with("This is part of editor"));
        assert!(ask(r"C:\Users\sam\Downloads\setup.exe").unwrap().note.is_empty());
    }

    #[test]
    fn this_pc_has_its_own_fence() {
        let fence = Fence::of_this_pc(None);
        let home = std::env::var("USERPROFILE").unwrap();
        for place in ["Desktop", "Documents", "Downloads", "AppData"] {
            let path = format!(r"{home}\{place}");
            if Path::new(&path).exists() {
                assert!(fence.check(std::slice::from_ref(&path)).is_err(), "{path} could be deleted");
            }
        }
        for path in [r"C:\", r"C:", "C:\\Windows\\", r"C:\Windows\..\Windows", r"C:\Windows\notepad.exe", r"\\server\share\x", ""] {
            assert!(fence.check(&[path.into()]).is_err(), "{path} could be deleted");
        }
        assert!(fence.check(&[std::env::current_exe().unwrap().parent().unwrap().to_string_lossy().into()]).is_err());
        let yard = Yard::new();
        yard.file(r"a\b.txt", 1);
        let path = |p: &str| plain(&yard.0.join(p));
        // A file in a folder that goes too.
        let targets = fence.check(&[path(r"a\b.txt"), path("a").to_uppercase()]).unwrap();
        assert_eq!(targets.iter().map(|t| t.path.clone()).collect::<Vec<_>>().len(), 1);
        // The question would show another path than the one that goes.
        junction(&yard.0.join("link"), &yard.0.join("a"));
        assert!(fence.check(&[path(r"link\b.txt")]).unwrap_err().contains("is a link now"));
        assert!(fence.check(&[path("link")]).is_ok(), "the link itself can go");
    }

    /// Windows' ordinary paths leave out dots and spaces at the end.
    #[test]
    fn a_neighbour_is_not_taken_for_it() {
        let yard = Yard::new();
        let neighbour = yard.file(r"some\notes", 10);
        for name in [r"some\notes.", r"some\notes ", r"some\notes. ."] {
            let odd = yard.file(name, 10);
            assert!(!bin_finds(&odd) && !fits_bin(&yard.target(name, false)), "{name:?}");
            to_bin(&yard.target(name, false), &Progress::default());
            assert!(neighbour.exists() && odd.exists(), "{name:?}");
        }
        // For good goes by the exact name.
        assert_eq!(left(&for_good(&yard.target(r"some\notes.", false), &Progress::default())), [0; 4]);
        assert!(neighbour.exists() && !yard.0.join(r"some\notes.").exists());
        assert!(bin_finds(&neighbour) && bin_finds(&yard.0.join("Grüße, a & b.txt")));
        // Also when only what is in a folder goes, which leaves these two there.
        fs::remove_file(&neighbour).unwrap();
        assert_eq!(left(&to_bin(&yard.target("some", true), &Progress::default()).0), [0, 0, 2, 0]);
    }

    /// Puts something in the real Recycle Bin and takes just that out again.
    /// Run with: cargo test -- --ignored recycle_bin
    #[test]
    #[ignore]
    fn recycle_bin() {
        let yard = Yard::new();
        for i in 0..150 {
            yard.file(&format!(r"many\{i}.txt"), 10);
        }
        yard.file(r"folder\inside\a.txt", 10);
        let busy = yard.file(r"busy\a.txt", 10);
        yard.file(r"busy\b.txt", 10);
        let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&busy).unwrap();
        let p = Progress::default();
        let (many, mut arrived) = to_bin(&yard.target("many", true), &p);
        assert_eq!((left(&many), arrived.len()), ([0; 4], 150));
        assert_eq!(fs::read_dir(yard.0.join("many")).unwrap().count(), 0);
        let (folder, more) = to_bin(&yard.target("folder", false), &p);
        assert_eq!((left(&folder), more.len()), ([0; 4], 1));
        assert!(more[0].join(r"inside\a.txt").exists());
        arrived.extend(more);
        let (busy, more) = to_bin(&yard.target("busy", false), &p);
        assert_eq!((left(&busy), more.len()), ([1, 0, 0, 0], 0));
        assert_eq!(fs::read_dir(yard.0.join("busy")).unwrap().count(), 2);
        drop(held);
        // Longer than any bin has room for, though it takes up nothing.
        let huge = yard.file("huge.bin", 1);
        let made = crate::guard::silently("fsutil").args(["sparse", "setflag", &plain(&huge)]).output().unwrap();
        assert!(made.status.success());
        fs::OpenOptions::new().write(true).open(&huge).unwrap().set_len(8 << 40).unwrap();
        let (huge_left, more) = to_bin(&yard.target("huge.bin", false), &p);
        assert_eq!((left(&huge_left), more.len()), ([0, 0, 0, 1], 0));
        assert!(huge.exists());
        if std::env::var_os("STOWAWAY_ASK").is_some() {
            // Without the check beforehand, Windows has to ask.
            recycle(std::slice::from_ref(&huge), &p, &mut vec![]);
            assert!(huge.exists());
        }
        for path in arrived {
            // $R… is the thing itself, $I… says where it came from.
            assert!(plain(&path).to_lowercase().contains(r":\$recycle.bin\"));
            let name = path.file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1);
            let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path));
            fs::remove_file(path.with_file_name(name)).unwrap();
        }
    }
}
