//! Deletes what the person using it picked, to the Trash or for good.
//!
//! It takes two steps. `Fence::check` says no to places that macOS or apps
//! depend on, and what it lets through is measured and shown first. Only then
//! does one of the other two get to work on it.
//!
//! Deleting for good goes through open folders and never through paths, so
//! nobody can swap a folder for a link halfway and have something else
//! deleted.

use crate::explain::{Explanation, Guide, Places, Verdict, split};
use crate::guard;
pub use crate::picked::{Tally, Target, Weight, weigh};
use crate::picked::{Why, named, together};
pub use crate::scan::plain;
use crate::scan::{self, Progress, about, bytes, drive_of, is_package, long, within};
use objc2_foundation::{NSError, NSFileManager, NSString, NSURL, NSUnderlyingErrorKey};
use rayon::prelude::*;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

/// Why something was left where it was.
pub fn why(problem: &io::Error) -> Why {
    match problem.raw_os_error() {
        Some(libc::EBUSY | libc::ETXTBSY) => Why::InUse,
        Some(libc::EPERM | libc::EACCES | libc::EROFS) => Why::Denied,
        // Already gone, which is what was wanted.
        Some(libc::ENOENT) => Why::Nothing,
        // Something in it was left, and that has been counted.
        Some(libc::ENOTEMPTY) => Why::Nothing,
        _ => Why::Other,
    }
}

/// The places that nothing may happen to. All in lower case.
pub struct Fence {
    home: String,
    /// Folders that have to stay, and so do the ones they are in.
    stay: Vec<String>,
    /// Where Stowaway itself is, and what it remembers.
    own: Vec<String>,
    /// Folders that are the same online and on other devices.
    online: Vec<String>,
}

const WHOLE: &str = "macOS and your apps expect this folder to be there. Open it and delete what is inside instead.";
const MACOS: &str = "This belongs to macOS, so it is off limits. Deleting it can stop the Mac starting.";
const KEPT: &str = "macOS and your apps keep their settings and records there, so it is off limits.";
const LOST: &str = "It isn't there any more, or it can't be opened.";

/// What is at the top of a drive that macOS is on.
const SYSTEM: [&str; 17] = [
    "system", "bin", "sbin", "usr", "private", "dev", "etc", "var", "tmp", "cores", "opt", "volumes", "network", "net", "home",
    "library", "macos install data",
];

/// Changed only by macOS: nobody else can, or it was locked in Finder.
const RESTRICTED: u32 = 0x0008_0000;
const LOCKED: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND;

impl Fence {
    pub fn of_this_pc(data: Option<&Path>) -> Self {
        let home = guard::home().to_lowercase();
        let mut online = vec![format!("{home}/library/mobile documents"), format!("{home}/library/cloudstorage")];
        // With this switched on, iCloud Drive has a link to each of them.
        for name in ["Desktop", "Documents"] {
            let link = format!("{}/Library/Mobile Documents/com~apple~CloudDocs/{name}", guard::home());
            if fs::symlink_metadata(link).is_ok() {
                online.push(format!("{home}/{}", name.to_lowercase()));
            }
        }
        const IN_HOME: [&str; 18] = [
            "desktop", "documents", "downloads", "library", "movies", "music", "pictures", "public", "applications",
            "library/application support", "library/caches", "library/logs", "library/developer", "library/containers",
            "library/group containers", "library/preferences", "library/mobile documents/com~apple~clouddocs", "library/cloudstorage",
        ];
        let mut stay: Vec<String> = IN_HOME.map(|name| format!("{home}/{name}")).into();
        stay.extend(["/users/shared", "/applications/utilities", "/usr/local", "/opt/homebrew", "/library/application support"].map(String::from));
        // Each service that is the same online has a folder of its own here.
        stay.extend(fs::read_dir(format!("{}/Library/CloudStorage", guard::home())).into_iter().flatten().flatten().map(|e| {
            format!("{home}/library/cloudstorage/{}", e.file_name().to_string_lossy().to_lowercase())
        }));
        stay.push(home.clone());
        Self { home, stay, own: me().into_iter().chain(data.map(Path::to_path_buf)).map(|p| plain(&p).to_lowercase()).collect(), online }
    }

    /// Says whether these may be deleted, and if not, why. The paths are as
    /// they were found by a scan or search.
    pub fn check(&self, paths: &[String]) -> Result<Vec<Target>, String> {
        let mut guides: HashMap<String, Guide> = HashMap::new();
        together(paths, |path| self.check_one(path, &mut guides))
    }

    /// The same question about moving a folder somewhere else. `real` has to
    /// be free of links.
    pub fn may_move(&self, real: &Path) -> Result<(), String> {
        let text = plain(real);
        let meta = fs::symlink_metadata(real).map_err(|_| "That folder can't be opened.")?;
        let drive = drive_of(&text);
        let guide = Guide::new(drive, &Places::of_this_pc(drive));
        match self.look(real, &text.to_lowercase(), &meta, &guide) {
            Err(problem) if problem == WHOLE => Err("macOS and your apps expect this folder to be there. Choose one inside it.".into()),
            Err(problem) => Err(problem.replace("Open the folder and delete something smaller.", "Choose something smaller.")),
            Ok(_) => Ok(()),
        }
    }

    fn check_one(&self, path: &str, guides: &mut HashMap<String, Guide>) -> Result<Target, String> {
        const INSIDE: &str = "Choose something inside the drive.";
        let (around, name) = path.rsplit_once('/').ok_or(INSIDE)?;
        if name.is_empty() || name == "." || name == ".." {
            return Err(INSIDE.into());
        }
        let place = fs::canonicalize(long(around)).map_err(|_| LOST)?;
        // The question shows the path as it was found, so it has to be that
        // very place.
        if plain(&place).to_lowercase() != plain(Path::new(around)).to_lowercase() {
            return Err("A folder on the way there is a link now, so this would delete something somewhere else. Scan again first.".into());
        }
        let real = place.join(name);
        let meta = fs::symlink_metadata(&real).map_err(|_| LOST)?;
        let text = plain(&real);
        let near = about(&place).is_some_and(|about| about.f_flags & libc::MNT_LOCAL as u32 != 0);
        if !near {
            return Err("Only things on a drive in this Mac can be deleted here.".into());
        }
        let guide = guides.entry(drive_of(&text).to_string()).or_insert_with_key(|d| Guide::new(d, &Places::of_this_pc(d)));
        Ok(Target { asked: path.to_string(), ..self.look(&real, &text.to_lowercase(), &meta, guide)? })
    }

    fn look(&self, real: &Path, text: &str, meta: &fs::Metadata, guide: &Guide) -> Result<Target, String> {
        let drive = drive_of(text);
        let parts = split(&text[drive.len()..]);
        let (Some(top), Some(name)) = (parts.first().map(String::as_str), parts.last()) else {
            return Err("Choose something inside the drive.".into());
        };
        let folder = meta.is_dir();
        let link = meta.file_type().is_symlink();
        let about = guide.about(&parts, !folder);
        let exactly = about.is_some_and(|(_, n)| n == parts.len());
        let safe = about.is_some_and(|(e, _)| e.verdict == Verdict::Safe);
        // What the explanations say can go, even where the rest is off limits.
        // Only those that are about this very place.
        let known = about.is_some_and(|(e, _)| (safe || e.delete) && e.paths.iter().any(|p| !p.starts_with("**")));

        if parts.iter().any(|p| p == ".trash" || p == ".trashes") {
            return Err("This is in the Trash. You can empty it in Free up space.".into());
        }
        if is_backup(&parts) {
            return Err("This is a Time Machine backup. Time Machine removes old ones itself when it needs the room.".into());
        }
        if meta.st_flags() & RESTRICTED != 0 {
            return Err(MACOS.into());
        }
        let has_macos = drive.is_empty() || Path::new(drive).join("System/Library/CoreServices/SystemVersion.plist").exists();
        if !known {
            if top.starts_with('.') && (drive.is_empty() || parts.len() == 1 || ["spotlight", "documentrevisions", "fseventsd"].iter().any(|p| top[1..].starts_with(p))) {
                return Err(MACOS.into());
            }
            let local = top == "usr" && parts.get(1).is_some_and(|p| p == "local") || top == "opt" && parts.len() > 1;
            if has_macos && SYSTEM.contains(&top) && !local {
                return Err(if top == "library" { KEPT.into() } else { MACOS.into() });
            }
        }
        // An explanation of the whole app says nothing about its parts.
        if let Some(at) = parts[..parts.len() - 1].iter().rposition(|p| is_package(p))
            && !(known && about.is_some_and(|(_, n)| n > at + 1))
        {
            return Err(format!("This is a part of {}, which only works as a whole.", parts[at]));
        }
        if has_macos && top == "users" && parts.len() > 1 {
            let whose = format!("{drive}/users/{}", parts[1]);
            if whose != self.home && parts[1] != "shared" {
                return Err("This belongs to somebody else who uses this Mac.".into());
            }
        }
        if !known && self.is_kept(text) {
            return Err(KEPT.into());
        }
        if self.own.iter().any(|own| within(own, text)) {
            return Err("Stowaway is in there itself. To remove it, put Stowaway in the Trash in Finder.".into());
        }
        // A folder for temporary files is both: it stays, what is in it can go.
        let contents = folder && !link && safe && exactly && !is_package(name);
        let at_the_top = has_macos && parts.len() == 1 && ["applications", "users"].contains(&top);
        if (at_the_top || self.stay.iter().any(|stay| within(stay, text))) && !contents {
            return Err(WHOLE.into());
        }
        if meta.st_flags() & LOCKED != 0 {
            return Err("It is locked. Take the tick away in Finder first, in File > Get Info.".into());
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
        if name.ends_with(".app") && crate::system::is_open(real) {
            return Err("This app is open. Close it first.".into());
        }

        let (note, how) = self.notes(text, drive, &parts, about, safe);
        Ok(Target { asked: String::new(), path: real.to_path_buf(), contents, note, how })
    }

    /// What there is to know before deleting it, and a better way if there is
    /// one.
    fn notes(&self, text: &str, drive: &str, parts: &[String], about: Option<(&Explanation, usize)>, safe: bool) -> (String, String) {
        if self.online.iter().any(|o| within(text, o)) {
            return ("This is kept online as well, so it also goes from there and from your other devices.".into(), String::new());
        }
        let Some((e, n)) = about else { return Default::default() };
        let place = format!("{drive}/{}", parts[..n].join("/"));
        if n == parts.len() {
            (e.if_deleted.clone(), e.how.clone())
        } else if e.each && !self.stay.contains(&place) {
            (format!("This is part of {}. {}", named(e, &parts[..n]), e.if_deleted), e.how.clone())
        } else if safe {
            (e.if_deleted.clone(), String::new())
        } else {
            Default::default()
        }
    }

    /// Whether this is in the part of somebody's folder where macOS and apps
    /// keep things. New versions of macOS keep adding to that, so only a few
    /// places in it are open.
    fn is_kept(&self, text: &str) -> bool {
        const OPEN: [&str; 12] = [
            "application support", "caches", "logs", "developer", "mobile documents", "cloudstorage", "android", "pnpm", "python",
            "unity", "arduino15", "ollama",
        ];
        const APPLES: [&str; 16] = [
            "addressbook", "appstore", "animoji", "callhistorydb", "callhistorytransactions", "clouddocs", "cloudkit", "crashreporter",
            "dock", "facetime", "fileprovider", "icloud", "knowledge", "mobilesync", "networkserviceproxy", "syncservices",
        ];
        let library = format!("{}/library/", self.home);
        let Some(inside) = text.strip_prefix(&library) else { return false };
        let mut names = inside.split('/');
        let (first, second) = (names.next().unwrap_or_default(), names.next());
        match second {
            // Which of these have to stay is said elsewhere.
            _ if !OPEN.contains(&first) => !self.stay.contains(&text.to_string()),
            Some(second) if first == "application support" => second.starts_with("com.apple") || APPLES.contains(&second),
            // Where the things of other apps are that use iCloud.
            Some(second) if first == "mobile documents" => second != "com~apple~clouddocs",
            _ => false,
        }
    }
}

/// Where Stowaway is: the whole app, if it is in one.
fn me() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = me.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
    app.or(me.parent()).map(Path::to_path_buf)
}

/// Backups are made of folders that share their files, so taking one apart
/// ruins more than it frees.
fn is_backup(parts: &[String]) -> bool {
    const ENDINGS: [&str; 4] = [".backup", ".previous", ".inprogress", ".interrupted"];
    let top = parts.first().map_or("", String::as_str);
    top == "backups.backupdb" || top.starts_with("20") && ENDINGS.iter().any(|ending| top.ends_with(ending))
}

/// Whether every one of these is on a drive that has a Trash.
pub fn fits_bin(targets: &[Target]) -> bool {
    targets.iter().all(|target| {
        let flags = about(target.path.parent().unwrap_or(&target.path)).map_or(0, |about| about.f_flags);
        flags & libc::MNT_LOCAL as u32 != 0 && flags & libc::MNT_RDONLY as u32 == 0
    })
}

// ---- For good --------------------------------------------------------------

fn done(result: i32) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Deletes something in an open folder. A folder has to be empty.
fn erase(around: &File, name: &CString, folder: bool) -> io::Result<()> {
    let how = if folder { libc::AT_REMOVEDIR } else { 0 };
    done(unsafe { libc::unlinkat(around.as_raw_fd(), name.as_ptr(), how) })
}

/// Opens a folder in an open one, and never what a link leads to.
fn open_in(around: &File, name: &CString) -> io::Result<File> {
    let how = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let opened = unsafe { libc::openat(around.as_raw_fd(), name.as_ptr(), how) };
    if opened < 0 { Err(io::Error::last_os_error()) } else { Ok(unsafe { File::from_raw_fd(opened) }) }
}

/// Deletes one thing of Stowaway's own for good, with everything in it.
pub fn remove(path: &Path) -> io::Result<()> {
    let target = Target { asked: plain(path), path: path.to_path_buf(), contents: false, note: String::new(), how: String::new() };
    for_good(&[target], &Progress::default());
    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::other("some of it couldn't be deleted")),
        Err(_) => Ok(()),
    }
}

/// Deletes for good, leaving out what can't be.
pub fn for_good(targets: &[Target], p: &Progress) -> Tally {
    let tally = Tally::default();
    for target in targets {
        if p.stop.load(Relaxed) {
            break;
        }
        let result = (|| {
            let meta = fs::symlink_metadata(&target.path)?;
            let (Some(around), Some(name)) = (target.path.parent(), target.path.file_name()) else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            let around = guard::open_folder(around)?;
            let name = bytes(Path::new(name))?;
            if meta.is_dir() {
                clear(&open_in(&around, &name)?, &target.path, 0, &tally, p);
            }
            if target.contents || p.stop.load(Relaxed) {
                return Ok(());
            }
            erase(&around, &name, meta.is_dir())?;
            if !meta.is_dir() {
                p.files.fetch_add(1, Relaxed);
                p.bytes.fetch_add(meta.blocks() * 512, Relaxed);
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
    let meta = match folder.metadata() {
        Ok(meta) => meta,
        Err(problem) => return tally.left(&problem),
    };
    let dev = meta.dev();
    // Some programs make folders that they can't change by accident either.
    // Whoever owns one may change that.
    if meta.mode() & 0o300 != 0o300 && guard::is_ours(&meta) {
        let _ = folder.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777 | 0o700));
    }
    let mut inside: Vec<(CString, bool, u64)> = vec![];
    let listed = scan::list(folder, path, &mut vec![], &mut |e| {
        if let Ok(name) = CString::new(e.name) {
            inside.push((name, e.folder && !e.link, e.entry().map_or(0, |entry| entry.size)));
        }
    });
    if let Err(problem) = listed {
        return tally.left(&problem);
    }
    // Deeper than anything real, and each level needs some memory.
    if depth > 2000 {
        return tally.left(&io::Error::other("too deep"));
    }
    inside.into_par_iter().for_each(|(name, is_folder, size)| {
        if p.stop.load(Relaxed) {
            return;
        }
        let result = (|| {
            if is_folder {
                let there = path.join(name.to_string_lossy().as_ref());
                let next = open_in(folder, &name)?;
                // Another drive can be shown in a folder. That one stays whole.
                if next.metadata()?.dev() != dev {
                    return Err(io::Error::from_raw_os_error(libc::EBUSY));
                }
                clear(&next, &there, depth + 1, tally, p);
                if p.stop.load(Relaxed) {
                    return Ok(());
                }
            }
            erase(folder, &name, is_folder)?;
            if !is_folder {
                p.files.fetch_add(1, Relaxed);
                p.bytes.fetch_add(size, Relaxed);
            }
            Ok(())
        })();
        if let Err(problem) = result {
            tally.left(&problem);
        }
    });
}

// ---- The Trash --------------------------------------------------------------

/// Moves things to the Trash. Returns where they ended up as well, which only
/// the tests need.
pub fn to_bin(targets: &[Target], p: &Progress) -> (Tally, Vec<PathBuf>) {
    let tally = Tally::default();
    let mut arrived = vec![];
    for target in targets {
        // It has to be the same place still, without a link on the way.
        let around = if target.contents { Some(target.path.as_path()) } else { target.path.parent() };
        if let Some(Err(problem)) = around.map(guard::open_folder) {
            tally.left(&problem);
            continue;
        }
        let paths: Vec<PathBuf> = if target.contents {
            fs::read_dir(&target.path).into_iter().flatten().flatten().map(|e| e.path()).collect()
        } else {
            vec![target.path.clone()]
        };
        for path in paths {
            if p.stop.load(Relaxed) {
                break;
            }
            match recycle(&path) {
                Ok(there) => arrived.extend(there),
                Err(Trouble::NoBin) => _ = tally.no_bin.fetch_add(1, Relaxed),
                Err(Trouble::Other(problem)) => tally.left(&problem),
            }
            p.files.fetch_add(1, Relaxed);
        }
    }
    (tally, arrived)
}

enum Trouble {
    NoBin,
    Other(io::Error),
}

fn recycle(path: &Path) -> Result<Option<PathBuf>, Trouble> {
    objc2::rc::autoreleasepool(|_| {
        let meta = fs::symlink_metadata(path).map_err(Trouble::Other)?;
        // The other way to make one only takes names that are proper text.
        let Some(text) = path.to_str() else { return Err(Trouble::Other(io::ErrorKind::InvalidFilename.into())) };
        let place = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(text), meta.is_dir());
        let mut there = None;
        let result = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&place, Some(&mut there));
        result.map_err(|problem| trouble(&problem))?;
        Ok(there.and_then(|there| there.path()).map(|path| PathBuf::from(path.to_string())))
    })
}

/// Cocoa has numbers of its own for the usual problems.
fn trouble(problem: &NSError) -> Trouble {
    const NO_TRASH: isize = 3328;
    const GONE: isize = 4;
    const NOT_ALLOWED: [isize; 2] = [257, 513];
    let code = problem.code();
    if problem.domain().to_string() == "NSPOSIXErrorDomain" {
        return Trouble::Other(io::Error::from_raw_os_error(code as i32));
    }
    let below = unsafe { problem.userInfo().objectForKey(NSUnderlyingErrorKey) };
    match code {
        NO_TRASH => Trouble::NoBin,
        GONE => Trouble::Other(io::Error::from_raw_os_error(libc::ENOENT)),
        _ if NOT_ALLOWED.contains(&code) => Trouble::Other(io::Error::from_raw_os_error(libc::EPERM)),
        _ => match below.and_then(|below| below.downcast::<NSError>().ok()) {
            Some(below) if below.domain().to_string() == "NSPOSIXErrorDomain" => trouble(&below),
            _ => Trouble::Other(io::Error::other(problem.localizedDescription().to_string())),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::AtomicU32;

    /// A folder of its own for each test, gone when the test is over. Not among
    /// the temporary ones, which are off limits.
    struct Yard(PathBuf);

    impl Yard {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("Stowaway test {} {}", std::process::id(), NEXT.fetch_add(1, Relaxed));
            let folder = PathBuf::from(guard::home()).join(name);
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

    #[test]
    fn a_folder_goes_with_everything_in_it() {
        let yard = Yard::new();
        for i in 0..300 {
            yard.file(&format!("old/{}/{i}.txt", i % 7), 100);
        }
        yard.file("stays.txt", 5);
        // Closed to changes, as Go keeps its libraries.
        yard.file("old/closed/a.txt", 10);
        fs::set_permissions(yard.0.join("old/closed"), fs::Permissions::from_mode(0o500)).unwrap();
        yard.file(&format!("old/{}/{}/deep é.txt", "a".repeat(200), "b".repeat(200)), 10);
        let p = Progress::default();
        assert_eq!(left(&for_good(&yard.target("old", false), &p)), [0; 4]);
        assert!(!yard.0.join("old").exists());
        assert!(yard.0.join("stays.txt").exists());
        assert_eq!(p.files.load(Relaxed), 302);
        assert_eq!(p.bytes.load(Relaxed), 302 * 4096);
    }

    #[test]
    fn one_file_and_an_emptied_folder() {
        let yard = Yard::new();
        yard.file("cache/a/1.bin", 10);
        yard.file("cache/2.bin", 10);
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
        let precious = yard.file("precious/photo.jpg", 10);
        yard.file("old/a.txt", 10);
        for link in ["old/link", "another"] {
            symlink(yard.0.join("precious"), yard.0.join(link)).unwrap();
        }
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
        let precious = yard.file("precious/sub/photo.jpg", 10);
        yard.file("mine/sub/a.txt", 10);
        let targets = yard.target("mine/sub", false);
        fs::rename(yard.0.join("mine"), yard.0.join("aside")).unwrap();
        symlink(yard.0.join("precious"), yard.0.join("mine")).unwrap();
        let p = Progress::default();
        assert_eq!(left(&for_good(&targets, &p)), [0, 0, 1, 0]);
        assert_eq!(left(&to_bin(&targets, &p).0), [0, 0, 1, 0]);
        assert!(precious.exists());
    }

    #[test]
    fn what_is_locked_stays_and_the_rest_goes() {
        let yard = Yard::new();
        let locked = yard.file("cache/deep/locked.log", 10);
        yard.file("cache/deep/free.log", 10);
        yard.file("cache/other.log", 10);
        let flags = |flags: u32| assert_eq!(unsafe { libc::chflags(bytes(&locked).unwrap().as_ptr(), flags) }, 0);
        flags(libc::UF_IMMUTABLE);
        let found = for_good(&yard.target("cache", false), &Progress::default());
        let fence = Fence::of_this_pc(None).check(&[plain(&locked)]);
        flags(0);
        assert_eq!(left(&found), [0, 1, 0, 0]);
        assert!(locked.exists() && !yard.0.join("cache/deep/free.log").exists() && !yard.0.join("cache/other.log").exists());
        assert!(fence.unwrap_err().contains("locked"));
    }

    #[test]
    fn a_stop_is_heard() {
        let yard = Yard::new();
        let file = yard.file("old/a.txt", 10);
        let p = Progress::default();
        p.stop.store(true, Relaxed);
        for_good(&yard.target("old", false), &p);
        to_bin(&yard.target("old", false), &p);
        assert!(file.exists());
    }

    fn fence() -> Fence {
        let list = |paths: &[&str]| paths.iter().map(|p| p.to_string()).collect();
        let real = Fence::of_this_pc(None);
        let home = guard::home().to_lowercase();
        Fence {
            home: "/users/sam".into(),
            stay: real.stay.iter().map(|path| path.replacen(&home, "/users/sam", 1)).collect(),
            own: list(&["/applications/stowaway.app", "/users/sam/library/application support/stowaway"]),
            online: list(&["/users/sam/library/mobile documents", "/users/sam/library/cloudstorage"]),
        }
    }

    /// What the fence says about a made-up path.
    fn ask(path: &str) -> Result<Target, String> {
        let yard = Yard::new();
        let name = path.rsplit('/').next().unwrap();
        let folder = !name.contains('.') || is_package(name) || name.starts_with('.');
        let real = if folder { yard.0.clone() } else { yard.file("a.txt", 1) };
        let text = path.to_lowercase();
        let guide = Guide::new(drive_of(&text), &Places::made_up());
        fence().look(&real, &text, &fs::symlink_metadata(&real).unwrap(), &guide)
    }

    #[test]
    fn what_macos_and_apps_need_is_off_limits() {
        for path in [
            "/System", "/System/Library/Fonts/a.ttc", "/usr", "/usr/bin/ls.txt", "/bin", "/sbin", "/private", "/private/var",
            "/private/var/folders/zz/T", "/private/var/vm/sleepimage", "/private/etc/hosts", "/etc", "/tmp", "/dev", "/cores",
            "/Volumes", "/.Spotlight-V100", "/.DocumentRevisions-V100", "/.fseventsd", "/macOS Install Data",
            "/Library", "/Library/Preferences/a.plist", "/Library/Application Support", "/Library/Application Support/Maker",
            "/Applications", "/Applications/Utilities", "/Applications/Editor.app/Contents/MacOS/Editor",
            "/Applications/Install macOS Tahoe.app/Contents/SharedSupport/SharedSupport.dmg", "/Applications/Xcode.app/Contents/Developer",
            "/Users", "/Users/Shared", "/Users/sam", "/Users/alex", "/Users/alex/Documents/diary.txt",
            "/Users/sam/Desktop", "/Users/sam/Documents", "/Users/sam/Downloads", "/Users/sam/Library", "/Users/sam/Movies",
            "/Users/sam/Library/Application Support", "/Users/sam/Library/Preferences", "/Users/sam/Library/Keychains",
            "/Users/sam/Library/Keychains/login.keychain-db", "/Users/sam/Library/Containers/com.apple.Notes", "/Users/sam/Library/Mail/V10",
            "/Users/sam/Library/Group Containers/group.com.apple.notes", "/Users/sam/Library/Messages/chat.db",
            "/Users/sam/Library/Application Support/com.apple.TCC", "/Users/sam/Library/Application Support/AddressBook",
            "/Users/sam/Library/Application Support/Google/Chrome", "/Users/sam/Library/Application Support/Google/Chrome/Default/Bookmarks.txt",
            "/Users/sam/Library/Mobile Documents", "/Users/sam/Library/Mobile Documents/com~apple~CloudDocs", "/Users/sam/Library/Mobile Documents/com~apple~Pages",
            "/Users/sam/Library/CloudStorage", "/Users/sam/.Trash", "/Users/sam/.Trash/old.txt",
            "/Users/sam/Pictures/Photos Library.photoslibrary/originals/a.jpg",
            "/Applications/Stowaway.app", "/Users/sam/Library/Application Support/Stowaway",
            "/opt", "/opt/homebrew", "/opt/homebrew/Cellar/thing", "/usr/local", "/usr/local/Cellar/thing",
            "/Volumes/Backup/Backups.backupdb/Mac", "/Volumes/Backup/2026-05-01-120000.backup/a.txt", "/Volumes/Archive/.Trashes/501/a.txt",
            "/Volumes/Archive/.Spotlight-V100", "/Volumes/Archive",
        ] {
            assert!(ask(path).is_err(), "{path} could be deleted");
        }
    }

    #[test]
    fn what_is_yours_can_go() {
        for path in [
            "/Users/sam/Downloads/setup.dmg", "/Users/sam/Downloads/Holiday", "/Users/Shared/Epic Games/Racing", "/Volumes/Archive/Games/Old", "/Volumes/Archive/film.mkv",
            "/Users/sam/Library/Application Support/Leftover", "/Users/sam/Library/Caches/Leftover", "/Users/sam/Library/Developer/Xcode/Archives",
            "/Users/sam/Library/Application Support/MobileSync/Backup/one", "/Users/sam/code/site/node_modules", "/Users/sam/.cache/thing", "/usr/local/thing",
            "/Users/sam/Pictures/Photos Library.photoslibrary", "/Applications/Editor.app", "/Applications/Install macOS Tahoe.app",
            "/Users/sam/Library/Caches/Google/Chrome/Default/Cache/f.1",
        ] {
            let target = ask(path);
            assert!(target.as_ref().is_ok_and(|t| !t.contents), "{path}: {target:?}");
        }
        // The folder itself stays.
        for path in [
            "/Users/sam/Library/Caches", "/Users/sam/Library/Logs", "/Users/sam/Library/Developer/Xcode/DerivedData", "/Users/sam/.npm/_cacache",
            "/Users/sam/Library/Caches/Homebrew", "/Users/sam/Library/Containers/com.apple.mail/Data/Library/Mail Downloads",
        ] {
            assert!(ask(path).unwrap().contents, "{path}");
        }
        for path in ["/Users/sam/Library/Mobile Documents/com~apple~CloudDocs/a.txt", "/Users/sam/Library/CloudStorage/Dropbox/a.txt"] {
            assert!(ask(path).unwrap().note.contains("other devices"), "{path}");
        }
        assert!(ask("/Users/Shared/Epic Games/Racing/data/x.pak").unwrap().note.starts_with("This is part of racing"));
        assert!(ask("/Users/sam/Downloads/setup.dmg").unwrap().note.is_empty());
    }

    #[test]
    fn this_mac_has_its_own_fence() {
        let fence = Fence::of_this_pc(None);
        let home = guard::home();
        for place in ["Desktop", "Documents", "Downloads", "Library", "Library/Preferences"] {
            let path = format!("{home}/{place}");
            if Path::new(&path).exists() {
                assert!(fence.check(std::slice::from_ref(&path)).is_err(), "{path} could be deleted");
            }
        }
        for path in ["/", "", "/System/", "/System/../System", "/System/Library/CoreServices", "/System/Volumes/Data/Users", "/bin/ls", &home, "/dev/null"] {
            assert!(fence.check(&[path.into()]).is_err(), "{path} could be deleted");
        }
        assert!(fence.check(&[std::env::current_exe().unwrap().parent().unwrap().to_string_lossy().into()]).is_err());
        let yard = Yard::new();
        yard.file("a/b.txt", 1);
        let path = |p: &str| plain(&yard.0.join(p));
        // A file in a folder that goes too.
        let targets = fence.check(&[path("a/b.txt"), path("a")]).unwrap();
        assert_eq!(targets.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), [yard.0.join("a")]);
        // The question would show another path than the one that goes.
        symlink(yard.0.join("a"), yard.0.join("link")).unwrap();
        assert!(fence.check(&[path("link/b.txt")]).unwrap_err().contains("is a link now"));
        assert!(fence.check(&[path("link")]).is_ok(), "the link itself can go");
        assert!(fence.may_move(&yard.0.join("a")).is_ok() && fence.may_move(Path::new(&home)).is_err());
    }

    /// Puts something in the real Trash and takes just that out again.
    /// Run with: cargo test -- --ignored the_trash
    #[test]
    #[ignore]
    fn the_trash() {
        let yard = Yard::new();
        for i in 0..20 {
            yard.file(&format!("many/{i}.txt"), 10);
        }
        yard.file("folder/inside/a é.txt", 10);
        let p = Progress::default();
        assert!(fits_bin(&yard.target("many", true)));
        let (many, mut arrived) = to_bin(&yard.target("many", true), &p);
        assert_eq!((left(&many), arrived.len()), ([0; 4], 20));
        assert_eq!(fs::read_dir(yard.0.join("many")).unwrap().count(), 0);
        let (folder, more) = to_bin(&yard.target("folder", false), &p);
        assert_eq!((left(&folder), more.len()), ([0; 4], 1));
        assert!(!yard.0.join("folder").exists() && more[0].join("inside/a é.txt").exists());
        arrived.extend(more);
        for path in arrived {
            assert!(plain(&path).contains("/.Trash/"), "{path:?}");
            remove(&path).unwrap();
        }
    }
}
