//! Looks for a newer version of this project on GitHub and installs it if asked
//! to. Together with `git.rs` the only part of Stowaway that uses the internet.
//!
//! Windows' own WinHTTP does the talking, or Git while the project is private.
//! Nothing about the PC is sent. The file has to come from this project, over
//! HTTPS, and be exactly what GitHub says was put there. It is kept in a folder that nobody can add
//! anything to and held open until it is done, so no other program can swap
//! it. Then the normal setup takes over, so Windows still asks for permission.

use crate::git::Git;
use crate::guard;
use crate::scan::{Progress, long, wide};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::Storage::FileSystem::*;

/// Held by whoever is using the folder for updates.
pub static FOLDER: Mutex<()> = Mutex::new(());

const NEWEST: &str = "https://api.github.com/repos/sxmi-git/stowaway/releases/latest";
const FILES: &str = "https://github.com/sxmi-git/stowaway/releases/download/";
/// Only set to build a copy that updating can be tried with, never for a
/// release: then both of the above are on this PC.
const TRY: Option<&str> = option_env!("STOWAWAY_TRY_UPDATES_FROM");

/// The setup is about 3 MB.
const LARGEST: u64 = 200 << 20;
const DAY: u64 = 86400;
const HOUR: u64 = 3600;
const SETUP: &str = "Stowaway Setup.exe";
const ASKED: &str = "updates.json";

pub type Version = [u32; 3];

/// Reads `1.2.3` or `v1.2.3`.
pub fn version(text: &str) -> Option<Version> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

pub fn written(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

pub fn mine() -> Version {
    version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// What its page says is new. Plain text as far as we are concerned.
    pub notes: String,
    pub size: u64,
    from: From,
    sum: [u8; 32],
}

/// Where a setup is.
#[derive(Debug, PartialEq)]
enum From {
    Page(String),
    /// Its name in the project.
    Git(String),
}

impl Release {
    pub fn by_git(version: Version, size: u64, sum: &str, name: &str) -> Option<Release> {
        let sum = read_sum(sum).filter(|_| (1..=LARGEST).contains(&size))?;
        Some(Release { version, notes: String::new(), size, from: From::Git(name.into()), sum })
    }

    #[cfg(test)]
    pub fn name(&self) -> Option<&str> {
        match &self.from {
            From::Git(name) => Some(name),
            From::Page(_) => None,
        }
    }
}

/// Asks what the newest version is. `ask` is for when somebody is waiting for
/// it: then Git may ask them to sign in.
pub fn newest(ask: bool) -> Result<Release, String> {
    let (page, files) = match TRY {
        Some(site) => (format!("{site}newest.json"), site.to_string()),
        None => (NEWEST.to_string(), FILES.to_string()),
    };
    let mut answer = vec![];
    let status = get(&page, 2 << 20, &AtomicBool::new(false), &mut |part| {
        answer.extend_from_slice(part);
        Ok(())
    })?;
    match status {
        200 => read(&answer, &files).ok_or_else(|| "The newest version has no setup file yet. Try again later.".into()),
        // Also what GitHub says about a private project.
        404 if guard::elevated() => Err("No version has been published for everybody yet. To look for one with Git, open Stowaway without administrator rights.".into()),
        404 => match Git::here() {
            Some(git) => git.newest(ask)?.ok_or_else(|| "No other version has been published yet.".into()),
            None => Err("No version has been published for everybody yet. If you can see this project on GitHub, install Git for Windows and sign in, and Stowaway updates with that.".into()),
        },
        403 | 429 => Err("GitHub has had too many questions from your connection. Try again in an hour.".into()),
        _ => Err(format!("GitHub can't answer right now ({status}). Try again later.")),
    }
}

/// Picks the setup out of what GitHub says about a release.
fn read(answer: &[u8], files: &str) -> Option<Release> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
        digest: Option<String>,
        browser_download_url: String,
    }
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        body: Option<String>,
        assets: Vec<Asset>,
    }
    let answer: Answer = serde_json::from_slice(answer).ok()?;
    let setup = answer.assets.into_iter().find(|a| {
        let name = a.name.to_lowercase();
        name.starts_with("stowaway") && name.contains("setup") && name.ends_with(".exe")
    })?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-%:".contains(c);
    let rest = setup.browser_download_url.strip_prefix(files)?;
    if !rest.chars().all(plain) || rest.contains("..") || !(1..=LARGEST).contains(&setup.size) {
        return None;
    }
    let sum = read_sum(setup.digest?.strip_prefix("sha256:")?)?;
    Some(Release {
        version: version(&answer.tag_name)?,
        notes: answer.body.unwrap_or_default().chars().take(2000).collect(),
        size: setup.size,
        from: From::Page(setup.browser_download_url),
        sum,
    })
}

fn read_sum(hex: &str) -> Option<[u8; 32]> {
    let mut sum = [0; 32];
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (i, byte) in sum.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(sum)
}

/// A setup that was downloaded and is what it should be. While this exists
/// nobody can change, move or replace the file.
pub struct Setup {
    path: PathBuf,
    /// The file and the folder it is in.
    _held: [File; 2],
}

/// Counts what arrives in `p.bytes`. `folder` is only used for this.
pub fn download(release: &Release, folder: &Path, p: &Progress) -> Result<Setup, String> {
    download_with(Git::here().as_ref(), release, folder, p)
}

pub fn download_with(git: Option<&Git>, release: &Release, folder: &Path, p: &Progress) -> Result<Setup, String> {
    let disk = |e: std::io::Error| format!("The update couldn't be saved. {e}");
    tidy(folder);
    let folder = &long(&folder.to_string_lossy());
    let (place, mut file) = begin(folder).map_err(disk)?;
    let status = match (&release.from, git) {
        (From::Page(url), _) => get(url, release.size, &p.stop, &mut |part| {
            p.bytes.fetch_add(part.len() as u64, Relaxed);
            file.write_all(part)
        }),
        (From::Git(name), Some(git)) => {
            // Beside it, because nothing else may ever be in the folder itself.
            let beside = PathBuf::from(format!("{} fetch", folder.to_string_lossy()));
            git.fetch(release, name, &beside, p, |part| file.write_all(part)).map(|()| 200)
        }
        (From::Git(_), None) => Err("Git isn't there any more, so the update can't be fetched.".into()),
    };
    if status.is_err() || p.stop.load(Relaxed) {
        drop((file, place));
        tidy(folder);
        return Err(status.err().unwrap_or_default());
    }
    let held = shut(folder, place, file, Duration::from_secs(30)).map_err(disk).inspect_err(|_| tidy(folder))?;
    if status != Ok(200) || sum(&held[0]).map_err(disk)? != release.sum {
        drop(held);
        tidy(folder);
        return Err("What arrived isn't what GitHub says it should be, so it was thrown away. Try again.".into());
    }
    let path = PathBuf::from(folder.join(SETUP).to_string_lossy().trim_start_matches(r"\\?\"));
    Ok(Setup { path, _held: held })
}

/// Makes the folder and an empty setup in it, and gives both, open. From then
/// on nobody can change the setup or put anything beside it: writing goes on
/// only through what is open here.
fn begin(folder: &Path) -> std::io::Result<(File, File)> {
    if let Some(around) = folder.parent() {
        fs::create_dir_all(around)?;
    }
    // Fails if anything is there already, so it is never somebody else's.
    guard::make_folder(folder, guard::BEING_FILLED)?;
    let place = guard::open(folder, FILE_LIST_DIRECTORY | READ_CONTROL | WRITE_DAC).and_then(guard::not_a_link)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .access_mode(FILE_GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
        .create_new(true)
        .share_mode(FILE_SHARE_READ)
        .open(folder.join(SETUP))?;
    // The setup first, and as the very file that was made. Windows hands the
    // folder's rules down, and then it is too late to change its own.
    guard::set_rules(&file, guard::FINISHED)?;
    guard::set_rules(&place, guard::FINISHED)?;
    Ok((place, file))
}

/// Holds both, once everything is there. `patience` is how long another
/// program may take to let go of them.
fn shut(folder: &Path, place: File, file: File, patience: Duration) -> std::io::Result<[File; 2]> {
    drop(file);
    let held = [guard::open_shared(&folder.join(SETUP), FILE_GENERIC_READ, FILE_SHARE_READ)?, place];
    // Whoever was quick enough to open one of them before it was locked could
    // still unlock it. Usually this is only the virus scanner having a look.
    let start = Instant::now();
    while held.iter().any(guard::others_have) {
        if start.elapsed() > patience {
            return Err(std::io::Error::other("Another program doesn't let go of it."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Windows looks for a program's libraries beside it first.
    if fs::read_dir(folder)?.count() != 1 {
        return Err(std::io::Error::other("Something else was put beside it."));
    }
    Ok(held)
}

impl Setup {
    /// Installs it. That closes Stowaway and opens the new one, so this only
    /// comes back if it is stopped or didn't work out.
    pub fn run(self, stop: &AtomicBool) -> Result<bool, String> {
        // Asks for permission here and now. Left to itself the setup would
        // first unpack a part of itself where any program can change it.
        let ask = !guard::elevated() && TRY.is_none();
        let arguments = "/SILENT /CLOSEAPPLICATIONS /NORESTART /UPDATE=yes";
        let setup = crate::system::start(&self.path.to_string_lossy(), arguments, ask)
            .map_err(|e| crate::system::why("The update wasn't installed", &e))?;
        while !stop.load(Relaxed) {
            if let Some(code) = setup.ended(50) {
                return Ok(code == 0);
            }
        }
        Ok(true)
    }
}

/// Takes away what an earlier update left behind.
pub fn tidy(folder: &Path) {
    if fs::symlink_metadata(folder).is_ok() {
        // A link itself, if somebody put one there, and never what it leads to.
        let _ = fs::remove_file(folder.join(SETUP));
        let _ = fs::remove_dir(folder).or_else(|_| fs::remove_dir_all(folder));
    }
}

/// When GitHub was last asked, and what it said.
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
#[serde(default)]
pub struct Asked {
    time: u64,
    /// When it last didn't work out.
    failed: u64,
    version: Version,
    /// The version that the person has heard about.
    told: Version,
}

impl Asked {
    pub fn load(data: &Path) -> Asked {
        guard::read(&data.join(ASKED), 4096).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    fn save(&self, data: &Path) {
        let _ = guard::as_user(|| guard::write(&data.join(ASKED), &serde_json::to_vec(self).unwrap_or_default()));
    }

    /// Without an answer, not again and again.
    fn long_ago(&self) -> bool {
        let now = crate::query::now();
        now.abs_diff(self.time) >= DAY && now.abs_diff(self.failed) >= HOUR
    }

    fn after(self, answer: &Result<Release, String>, now: bool) -> Asked {
        let time = crate::query::now();
        match answer {
            // Whoever asks sees the answer.
            Ok(release) => Asked { time, failed: 0, version: release.version, told: if now { release.version } else { self.told } },
            Err(_) => Asked { failed: time, ..self },
        }
    }

    pub fn newer(&self) -> Option<Version> {
        Some(self.version).filter(|v| *v > mine())
    }
}

/// Looks for a newer version and remembers the answer: at once if somebody is
/// waiting for it, and otherwise once a day. Nothing if it wasn't time yet.
pub fn look(data: &Path, now: bool) -> Option<Result<Release, String>> {
    let asked = Asked::load(data);
    if !now && !asked.long_ago() {
        return None;
    }
    let release = newest(now);
    // Again, because that can take a while.
    Asked::load(data).after(&release, now).save(data);
    Some(release)
}

/// A newer version that nobody has been told about, only once for each.
pub fn to_mention(data: &Path) -> Option<Version> {
    let asked = Asked::load(data);
    let version = asked.newer().filter(|version| *version != asked.told)?;
    Asked { told: version, ..asked }.save(data);
    Some(version)
}

/// For tests: the checksum of a file as it is written down.
#[cfg(test)]
pub fn sum_of(path: &Path) -> std::io::Result<String> {
    Ok(sum(&File::open(path)?)?.map(|b| format!("{b:02x}")).concat())
}

fn sum(mut file: &File) -> std::io::Result<[u8; 32]> {
    let refused = |status: i32| if status < 0 { Err(std::io::Error::other("Windows can't work out its checksum.")) } else { Ok(()) };
    let mut result = [0; 32];
    let mut hash = null_mut();
    refused(unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, null_mut(), 0, null(), 0, 0) })?;
    let mut all = || {
        let mut buffer = vec![0; 256 << 10];
        file.rewind()?;
        loop {
            let got = file.read(&mut buffer)?;
            if got == 0 {
                return refused(unsafe { BCryptFinishHash(hash, result.as_mut_ptr(), 32, 0) });
            }
            refused(unsafe { BCryptHashData(hash, buffer.as_ptr(), got as u32, 0) })?;
        }
    };
    let done = all();
    unsafe { BCryptDestroyHash(hash) };
    done.map(|()| result)
}

struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(handle: *mut core::ffi::c_void) -> Option<Handle> {
        (!handle.is_null()).then_some(Handle(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Gets a page or file, and gives how it was answered: 200 is as it should be.
/// Fails if there is more than `most`.
fn get(url: &str, most: u64, stop: &AtomicBool, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<u32, String> {
    let lost = || "GitHub can't be reached. Check your connection and try again.".to_string();
    let (secure, rest) = match url.split_once("://").ok_or_else(lost)? {
        ("https", rest) => (true, rest),
        ("http", rest) if TRY.is_some() => (false, rest),
        _ => return Err(lost()),
    };
    let (host, path) = rest.split_once('/').ok_or_else(lost)?;
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| lost())?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (agent, host, path, verb) = (wide("Stowaway"), wide(host), wide(&format!("/{path}")), wide("GET"));
    unsafe {
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0)).ok_or_else(lost)?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 20_000);
        let server = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0)).ok_or_else(lost)?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = Handle::new(WinHttpOpenRequest(server.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), flags)).ok_or_else(lost)?;
        // Never signs in anywhere with the name somebody uses for Windows.
        for (option, value) in [
            (WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION),
            (WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH),
        ] {
            if WinHttpSetOption(request.0, option, &value as *const u32 as _, 4) == 0 {
                return Err(lost());
            }
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(lost());
        }
        let (mut status, mut length) = (0u32, 4u32);
        let about = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(request.0, about, null(), &mut status as *mut u32 as _, &mut length, null_mut()) == 0 {
            return Err(lost());
        }
        if status != 200 {
            return Ok(status);
        }
        let mut buffer = vec![0u8; 64 << 10];
        let mut all = 0;
        while !stop.load(Relaxed) {
            let mut got = 0;
            if WinHttpReadData(request.0, buffer.as_mut_ptr() as _, buffer.len() as u32, &mut got) == 0 {
                return Err(lost());
            }
            if got == 0 {
                break;
            }
            all += got as u64;
            if all > most {
                return Err("GitHub sent more than it said it would, so that was thrown away.".into());
            }
            each(&buffer[..got as usize]).map_err(|e| format!("The update couldn't be saved. {e}"))?;
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn answer(tag: &str, name: &str, size: u64, digest: &str, url: &str) -> Vec<u8> {
        serde_json::json!({ "tag_name": tag, "body": "New things", "draft": false, "assets": [
            { "name": "notes.txt", "size": 1, "digest": null, "browser_download_url": "https://example.com" },
            { "name": name, "size": size, "digest": digest, "browser_download_url": url },
        ] })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(version("v1.2.3"), Some([1, 2, 3]));
        assert!(version("1.10.0") > version("1.9.9"));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "-1.2.3", "1.2.99999999999"] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert!(mine() >= [0, 3, 0]);
        assert_eq!(written(mine()), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn each_newer_version_is_mentioned_once() {
        let folder = std::env::temp_dir().join("stowaway-mention-test");
        std::fs::create_dir_all(&folder).unwrap();
        let hears = |version: Version| {
            Asked { version, ..Asked::load(&folder) }.save(&folder);
            to_mention(&folder)
        };
        let [a, b, c] = mine();
        assert_eq!(hears([a, b, c]), None);
        let (next, after) = ([a, b, c + 1], [a, b + 1, 0]);
        assert_eq!((hears(next), hears(next), to_mention(&folder)), (Some(next), None, None));
        assert_eq!((hears(after), hears(after)), (Some(after), None));
        // Once it is installed there is nothing to say.
        assert_eq!(hears(mine()), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failed_question_waits_an_hour() {
        let never = Asked::default();
        assert!(never.long_ago());
        let failed = Asked { version: [9, 0, 0], ..never }.after(&Err(String::new()), false);
        assert!(!failed.long_ago() && failed.version == [9, 0, 0]);
        assert!(Asked { failed: failed.failed - HOUR, ..failed }.long_ago());
        let release = Release::by_git([9, 1, 0], 1, &SUM[7..], "x").unwrap();
        let answered = failed.after(&Ok(release), false);
        assert!(!answered.long_ago() && answered.version == [9, 1, 0] && answered.told == [0; 3]);
        assert!(!Asked { time: answered.time - HOUR, ..answered }.long_ago());
        assert!(Asked { time: answered.time - DAY, ..answered }.long_ago());
        // From a version that didn't write that down.
        assert!(serde_json::from_str::<Asked>(r#"{"time":5,"version":[1,2,3],"told":[0,0,0]}"#).is_ok_and(|a| a.time == 5));
    }

    #[test]
    fn only_our_own_files_are_taken() {
        let name = "Stowaway.Setup.1.2.0.exe";
        let url = format!("{FILES}v1.2.0/{name}");
        let good = read(&answer("v1.2.0", name, 3 << 20, SUM, &url), FILES).unwrap();
        assert_eq!((good.version, good.notes.as_str(), good.size, good.sum[0], good.sum[31]), ([1, 2, 0], "New things", 3 << 20, 0xba, 0xad));
        for bad in [
            answer("v1.2.0", name, 3 << 20, SUM, "https://github.com/someone/else/releases/download/v1.2.0/a.exe"),
            answer("v1.2.0", name, 3 << 20, SUM, &format!("{FILES}../../../../else/a.exe")),
            answer("v1.2.0", name, 3 << 20, SUM, &format!("{url} /x")),
            answer("v1.2.0", name, 3 << 20, SUM, &url.replace("https", "http")),
            answer("v1.2.0", name, 0, SUM, &url),
            answer("v1.2.0", name, LARGEST + 1, SUM, &url),
            answer("v1.2.0", name, 3 << 20, "", &url),
            answer("v1.2.0", name, 3 << 20, "md5:1234", &url),
            answer("v1.2.0", name, 3 << 20, &SUM[..70], &url),
            answer("v1.2.0", name, 3 << 20, &SUM.replace("ba", "+1"), &url),
            answer("newest", name, 3 << 20, SUM, &url),
            answer("v1.2.0", "other.exe", 3 << 20, SUM, &url),
            b"<html>".to_vec(),
            b"{}".to_vec(),
        ] {
            assert_eq!(read(&bad, FILES), None, "{}", String::from_utf8_lossy(&bad));
        }
    }

    #[test]
    fn checksums_are_right() {
        let path = std::env::temp_dir().join("stowaway-checksum-test");
        fs::write(&path, "abc").unwrap();
        let sum = sum(&File::open(&path).unwrap()).unwrap();
        assert_eq!(format!("sha256:{}", sum.map(|b| format!("{b:02x}")).concat()), SUM);
        fs::remove_file(&path).unwrap();
    }

    /// Held, so nobody can swap it now or put anything beside it.
    fn nobody_gets_in(folder: &Path) {
        let setup = folder.join(SETUP);
        assert!(fs::write(folder.join("version.dll"), "x").is_err());
        assert!(fs::rename(folder, folder.with_extension("y")).is_err());
        assert!(fs::write(&setup, "x").is_err());
        assert!(fs::rename(&setup, folder.join("y")).is_err());
        assert!(fs::remove_file(&setup).is_err());
    }

    #[test]
    fn a_setup_is_shut_away_and_can_be_cleared_up() {
        let around = fs::canonicalize(std::env::temp_dir()).unwrap().join("stowaway-shut-test");
        let folder = around.join("Update");
        // Any small program will do.
        let program = fs::read(PathBuf::from(crate::system::windows_folder()).join(r"System32\hostname.exe")).unwrap();
        tidy(&folder);
        for held_by_another in [false, true] {
            let (place, mut file) = begin(&folder).unwrap();
            assert!(begin(&folder).is_err(), "used what was there already");
            // Locked from the start, while it is still being written.
            file.write_all(&program[..99]).unwrap();
            assert!(fs::write(folder.join("version.dll"), "x").is_err());
            assert!(fs::write(folder.join(SETUP), "x").is_err());
            for access in [WRITE_DAC, WRITE_OWNER] {
                assert!(guard::open(&folder, access).is_err() && guard::open(&folder.join(SETUP), access).is_err());
            }
            file.write_all(&program[99..]).unwrap();
            // A program holds on to the folder it was started in.
            let mut other = held_by_another.then(|| {
                guard::silently("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).current_dir(&folder).spawn().unwrap()
            });
            assert!(!held_by_another || guard::soon(|| guard::others_have(&place)));
            let held = shut(&folder, place, file, Duration::from_secs(if held_by_another { 1 } else { 30 }));
            assert_eq!(held.is_err(), held_by_another);
            if let Some(other) = &mut other {
                other.kill().unwrap();
                other.wait().unwrap();
            }
            if let Ok(held) = held {
                nobody_gets_in(&folder);
                assert_eq!(fs::read(folder.join(SETUP)).unwrap(), program);
                // It can still be started while it is held.
                let setup = folder.join(SETUP).to_string_lossy().trim_start_matches(r"\\?\").to_string();
                let hidden = windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
                let started = crate::system::launch(&setup, "", "open", hidden).unwrap();
                assert_eq!(started.ended(10_000), Some(0));
                drop(held);
                // Not even once Stowaway has let go of it.
                assert!(fs::write(folder.join(SETUP), "x").is_err());
                assert!(fs::write(folder.join("version.dll"), "x").is_err());
            }
            // Windows takes a moment to notice that the other one has ended.
            for _ in 0..50 {
                tidy(&folder);
                if !folder.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!folder.exists(), "left behind");
        }
        fs::remove_dir_all(&around).unwrap();
    }

    /// Uses the internet: a well-known project's release, which is answered
    /// in the same way. cargo test real_release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn a_real_release_arrives_whole() {
        let mut page = vec![];
        let never = AtomicBool::new(false);
        let project = "github.com/BurntSushi/ripgrep/releases";
        let status = get("https://api.github.com/repos/BurntSushi/ripgrep/releases/latest", 2 << 20, &never, &mut |b| {
            page.extend_from_slice(b);
            Ok(())
        });
        assert_eq!(status, Ok(200));
        let page: serde_json::Value = serde_json::from_slice(&page).unwrap();
        let file = page["assets"].as_array().unwrap().iter().filter(|a| a["digest"].is_string()).min_by_key(|a| a["size"].as_u64()).unwrap();
        let text = |key: &str| file[key].as_str().unwrap();
        let known = answer("v1.2.0", "stowaway setup.exe", file["size"].as_u64().unwrap(), text("digest"), text("browser_download_url"));
        let mut release = read(&known, &format!("https://{project}/download/")).unwrap();
        let folder = std::env::temp_dir().join("stowaway-update-test");
        let p = Progress::default();
        let setup = download(&release, &folder, &p).unwrap();
        println!("{} bytes of {}", p.bytes.load(Relaxed), release.size);
        assert_eq!(p.bytes.load(Relaxed), release.size);
        nobody_gets_in(&folder);
        drop(setup);
        release.sum[5] ^= 1;
        assert!(download(&release, &folder, &Progress::default()).is_err());
        assert!(!folder.exists());
        release.sum[5] ^= 1;
        release.size -= 1;
        assert!(download(&release, &folder, &Progress::default()).is_err());
        tidy(&folder);
        assert_eq!(get(&format!("https://{project}/download/nothing"), 9, &never, &mut |_| Ok(())), Ok(404));
        assert!(get("http://example.com/", 1 << 20, &never, &mut |_| Ok(())).is_err());
        assert!(get("https://stowaway.invalid/", 1 << 20, &never, &mut |_| Ok(())).is_err());
    }

    /// The same as pressing Update, up to where the setup would start:
    /// cargo test our_own_setup -- --ignored --nocapture
    #[test]
    #[ignore]
    fn our_own_setup_arrives_whole() {
        let release = newest(false).unwrap();
        println!("{} from {:?}", written(release.version), release.from);
        let folder = std::env::temp_dir().join("stowaway-own-update-test");
        let p = Progress::default();
        let setup = download(&release, &folder, &p).unwrap();
        assert_eq!(p.bytes.load(Relaxed), release.size);
        nobody_gets_in(&folder);
        println!("{} bytes arrived, and they are the right ones", release.size);
        drop(setup);
        tidy(&folder);
        assert!(!folder.exists());
    }
}
