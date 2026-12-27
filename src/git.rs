//! Gets newer versions through Git for Windows, for as long as this project is
//! private: then only somebody whose Git is signed in to GitHub can see it.
//!
//! Every setup is kept under a name of its own in the project, such as
//! `refs/setups/0.3.1/3482669/<checksum>`. So the list of names that GitHub
//! gives is all that has to be believed: whatever arrives after that has to
//! have this size and checksum, no matter where Git put it in the meantime.
//!
//! Stowaway never sees who is signed in or how; that stays between Git and
//! GitHub. Git's settings can name programs that it should run, and any program
//! can change those, so this isn't done as administrator. A folder can have
//! such settings as well, so Git never looks for any where Stowaway was started.

use crate::guard;
use crate::scan::Progress;
use crate::system;
use crate::update::{Release, version};
use std::fs;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const PROJECT: &str = "https://github.com/sxmi-git/stowaway.git";
const SETUPS: &str = "refs/setups/";
/// What the setup is called in there.
const SETUP: &str = "Stowaway-Setup.exe";

pub struct Git {
    /// Git's own folder.
    home: PathBuf,
    program: PathBuf,
    project: String,
    /// How it may be fetched.
    way: &'static str,
}

/// Ends Git with everything it has started, if it is still running.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Git {
    /// Git for Windows, if it was installed for everybody and only
    /// administrators can change it.
    pub fn here() -> Option<Git> {
        if guard::elevated() {
            return None;
        }
        let about = |name| system::words(r"SOFTWARE\GitForWindows", name);
        // Older ones don't know how to leave the person's own settings alone.
        if !leaves_settings_alone(&about("CurrentVersion")?) {
            return None;
        }
        let home = PathBuf::from(about("InstallPath")?);
        let program = ["mingw64", "clangarm64", "mingw32"].iter().map(|m| home.join(m).join(r"bin\git.exe")).find(|p| p.is_file())?;
        (!guard::unsafe_to_elevate(&program)).then(|| Git { home, program, project: PROJECT.into(), way: "https" })
    }

    /// `ask` allows Git to ask somebody to sign in. `place` is the project on
    /// this PC to work in, if there is one.
    fn command(&self, ask: bool, place: Option<&str>, arguments: &[&str]) -> Command {
        const NO_WINDOW: u32 = 0x0800_0000;
        let windows = system::windows_folder();
        let mut command = Command::new(&self.program);
        command.creation_flags(NO_WINDOW).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
        // Much of what Git does can be changed from outside, down to which
        // certificates it believes. It gets only what it can't do without.
        command.env_clear();
        const KEPT: [&str; 17] = [
            "SystemRoot", "SystemDrive", "windir", "USERPROFILE", "USERNAME", "USERDOMAIN", "HOMEDRIVE", "HOMEPATH", "APPDATA",
            "LOCALAPPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "TEMP", "TMP", "HTTPS_PROXY", "NO_PROXY",
        ];
        for name in KEPT {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let folders = [self.program.parent().unwrap_or(&self.home).to_path_buf(), self.home.join(r"usr\bin"), Path::new(&windows).join("System32"), (&windows).into()];
        command.env("PATH", std::env::join_paths(folders).unwrap_or_default());
        // Not the person's own settings, only those Git was installed with, and
        // not those of a project that happens to be around it.
        command.env("GIT_CONFIG_GLOBAL", "NUL").env("GIT_TERMINAL_PROMPT", "0");
        command.env("GIT_DIR", place.unwrap_or("NUL")).current_dir(Path::new(&windows).join("System32"));
        command.env("GCM_INTERACTIVE", if ask { "auto" } else { "never" });
        let way = format!("protocol.{}.allow=always", self.way);
        for setting in ["protocol.allow=never", &way, "core.hooksPath=NUL", "core.fsmonitor=false", "gc.auto=0", "maintenance.auto=false"] {
            command.args(["-c", setting]);
        }
        command.args(arguments);
        command
    }

    /// Runs Git and gives each part of its answer to `each`. Says whether it
    /// worked out. `watch` is called now and then while it runs.
    fn run(
        &self,
        mut command: Command,
        longest: Duration,
        stop: &AtomicBool,
        watch: impl Fn(),
        mut each: impl FnMut(&[u8]) -> io::Result<()> + Send,
    ) -> io::Result<bool> {
        let start = Instant::now();
        let mut child = Running(command.spawn()?);
        let mut answer = child.0.stdout.take().ok_or_else(|| io::Error::other("Git gives no answer."))?;
        std::thread::scope(|scope| {
            let reader = scope.spawn(move || {
                let mut buffer = vec![0; 64 << 10];
                loop {
                    match answer.read(&mut buffer)? {
                        0 => return Ok(()),
                        got => each(&buffer[..got])?,
                    }
                }
            });
            let done = loop {
                if let Some(status) = child.0.try_wait()? {
                    break status.success();
                }
                // When `each` gives up, nobody reads the rest.
                if stop.load(Relaxed) || start.elapsed() > longest || (reader.is_finished() && start.elapsed() > longest / 2) {
                    break false;
                }
                watch();
                std::thread::sleep(Duration::from_millis(40));
            };
            drop(child);
            let read: io::Result<()> = reader.join().unwrap_or_else(|_| Err(io::Error::other("Git's answer couldn't be read.")));
            read.map(|()| done)
        })
    }

    /// The newest setup there is. Nothing if there is none yet.
    pub fn newest(&self, ask: bool) -> Result<Option<Release>, String> {
        let mut names = vec![];
        let all = format!("{SETUPS}*");
        let command = self.command(ask, None, &["ls-remote", "--refs", &self.project, &all]);
        // Signing in takes somebody a while.
        let longest = Duration::from_secs(if ask { 300 } else { 40 });
        let done = self.run(command, longest, &AtomicBool::new(false), || (), |part| {
            names.extend_from_slice(part);
            if names.len() > 1 << 20 { Err(io::Error::other("That is too long.")) } else { Ok(()) }
        });
        match done {
            Ok(true) => Ok(names.split(|b| *b == b'\n').filter_map(|line| read(std::str::from_utf8(line).ok()?)).max_by_key(|r| r.version)),
            Ok(false) => Err("Git can't see this project on GitHub. Check your connection, and that Git is signed in to GitHub with an account that may see it.".into()),
            Err(e) => Err(format!("Git couldn't be asked. {e}")),
        }
    }

    /// Fetches a setup into `folder`, which it makes and clears up again, and
    /// gives it to `each` piece by piece. Counts what arrives in `p.bytes`.
    pub fn fetch(&self, release: &Release, name: &str, folder: &Path, p: &Progress, each: impl FnMut(&[u8]) -> io::Result<()> + Send) -> Result<(), String> {
        let _ = crate::delete::remove(folder);
        let result = self.fetch_into(release, name, folder, p, each);
        let _ = crate::delete::remove(folder);
        result
    }

    fn fetch_into(&self, release: &Release, name: &str, folder: &Path, p: &Progress, mut each: impl FnMut(&[u8]) -> io::Result<()> + Send) -> Result<(), String> {
        let disk = |e: io::Error| format!("The update couldn't be saved. {e}");
        let lost = || "The update didn't arrive. Check your connection and try again.".to_string();
        let place = folder.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        fs::create_dir_all(folder).map_err(disk)?;
        let nothing = |_: &[u8]| Ok(());
        let short = Duration::from_secs(60);
        let git = |arguments: &[&str]| self.command(false, Some(&place), arguments);
        if !self.run(git(&["init", "--quiet", "--bare", "--template="]), short, &p.stop, || (), nothing).map_err(disk)? {
            return Err(lost());
        }
        let from = format!("{name}:refs/setup");
        let fetch = ["fetch", "--quiet", "--depth=1", "--no-tags", "--no-write-fetch-head", "--no-recurse-submodules", &self.project, &from];
        let packs = folder.join(r"objects\pack");
        let watch = || {
            let here = fs::read_dir(&packs).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum::<u64>();
            p.bytes.store(here.min(release.size), Relaxed);
        };
        let arrived = self.run(git(&fetch), Duration::from_secs(1800), &p.stop, watch, nothing).map_err(disk)?;
        if p.stop.load(Relaxed) {
            return Err(String::new());
        }
        if !arrived {
            return Err(lost());
        }
        let mut left = release.size;
        let file = format!("refs/setup:{SETUP}");
        let show = git(&["cat-file", "blob", &file]);
        let whole = self.run(show, short, &p.stop, || (), |part| {
            left = left.checked_sub(part.len() as u64).ok_or_else(|| io::Error::other("It is longer than it should be."))?;
            each(part)
        });
        p.bytes.store(release.size, Relaxed);
        if whole.map_err(disk)? { Ok(()) } else { Err(lost()) }
    }
}

/// Whether this version of Git is 2.32 or newer.
fn leaves_settings_alone(version: &str) -> bool {
    let mut parts = version.split('.').map_while(|n| n.parse::<u32>().ok());
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (2, 32)
}

/// Reads one line of what GitHub says there is.
fn read(line: &str) -> Option<Release> {
    let name = line.split_once('\t')?.1.trim_end();
    let mut parts = name.strip_prefix(SETUPS)?.split('/');
    let (number, size, sum) = (parts.next()?, parts.next()?, parts.next()?);
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/.".contains(&b);
    if parts.next().is_some() || !name.bytes().all(plain) {
        return None;
    }
    Release::by_git(version(number)?, size.parse().ok()?, sum, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn names_say_what_a_setup_is() {
        let line = format!("f104d384b0aca12ee54afa653470792b99e6ee2a\trefs/setups/0.3.1/3482669/{SUM}");
        let release = read(&line).unwrap();
        assert_eq!((release.version, release.size), ([0, 3, 1], 3_482_669));
        for bad in [
            line.replace("setups", "heads"),
            line.replace("0.3.1", "newest"),
            line.replace("3482669", "0"),
            line.replace("3482669", "99999999999"),
            line.replace("3482669", "-1"),
            line.replace("ba78", "zz78"),
            format!("{line}0"),
            format!("{line}/more"),
            line.replace("0.3.1", "0.3.1 --upload-pack=x"),
            line.replace('\t', " "),
            String::new(),
        ] {
            assert!(read(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn an_old_git_is_not_used() {
        for (version, enough) in [("2.47.1", true), ("2.32.0.2", true), ("3.0.0", true), ("2.31.9", false), ("1.99.0", false), ("", false), ("x", false)] {
            assert_eq!(leaves_settings_alone(version), enough, "{version}");
        }
    }

    /// With a project on this PC, so it needs Git but not the internet.
    #[test]
    fn a_setup_comes_through_git() {
        let Some(mut git) = Git::here() else { return println!("There is no Git here.") };
        let around = std::env::temp_dir().join(format!("stowaway-git-{}", std::process::id()));
        let clear = |at: &Path| fs::canonicalize(at).and_then(|at| crate::delete::remove(&at));
        let _ = clear(&around);
        let far = around.join("project.git");
        fs::create_dir_all(&far).unwrap();
        (git.project, git.way) = (far.to_string_lossy().into_owned(), "file");
        let program: Vec<u8> = (0..700_000u32).flat_map(|n| n.wrapping_mul(0x9E37_79B9).to_le_bytes()).collect();
        fs::write(around.join("program"), &program).unwrap();
        let run = |arguments: &[&str]| {
            let mut all = vec!["-c", "user.name=a", "-c", "user.email=a@example.com"];
            all.extend(arguments);
            let done = git.command(false, Some(&git.project), &all).output().unwrap();
            assert!(done.status.success(), "{arguments:?}");
            String::from_utf8(done.stdout).unwrap().trim().to_string()
        };
        run(&["init", "--quiet", "--bare"]);
        assert_eq!(git.newest(false), Ok(None));

        fs::write(around.join("sum"), &program).unwrap();
        let sum = crate::update::sum_of(&around.join("sum")).unwrap();
        let blob = run(&["hash-object", "-w", "--no-filters", &around.join("program").to_string_lossy()]);
        // The way a folder is written down in Git, made with an index.
        run(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{SETUP}")]);
        let tree = run(&["write-tree"]);
        let commit = run(&["commit-tree", &tree, "-m", "Setup"]);
        for number in ["0.9.0", "0.10.0"] {
            run(&["update-ref", &format!("{SETUPS}{number}/{}/{sum}", program.len()), &commit]);
        }

        let release = git.newest(false).unwrap().unwrap();
        assert_eq!((release.version, release.size), ([0, 10, 0], program.len() as u64));

        // Started in a folder with settings that send Git somewhere else.
        let trap = around.join("trap");
        fs::create_dir_all(&trap).unwrap();
        let place = trap.join(".git").to_string_lossy().into_owned();
        assert!(git.command(false, Some(&place), &["init", "--quiet"]).status().unwrap().success());
        assert!(git.command(false, Some(&place), &["config", "url.nowhere.insteadOf", &git.project]).status().unwrap().success());
        let mut ask = git.command(false, None, &["ls-remote", &git.project]);
        assert!(ask.current_dir(&trap).status().unwrap().success(), "obeyed the folder it was in");
        // It would have without this, so the test means something.
        assert!(!ask.env_remove("GIT_DIR").status().unwrap().success());

        let p = Progress::default();
        let folder = around.join("Update");
        let setup = crate::update::download_with(Some(&git), &release, &folder, &p).unwrap();
        assert_eq!(fs::read(folder.join("Stowaway Setup.exe")).unwrap(), program);
        assert_eq!(p.bytes.load(Relaxed), release.size);
        assert!(!around.join("Update fetch").exists(), "left behind");
        drop(setup);
        crate::update::tidy(&folder);

        // One that isn't what its name says, or is longer.
        let wrong = Release::by_git([0, 11, 0], release.size, SUM, release.name().unwrap()).unwrap();
        assert!(crate::update::download_with(Some(&git), &wrong, &folder, &Progress::default()).is_err());
        let long = Release::by_git([0, 11, 0], release.size - 1, &sum, release.name().unwrap()).unwrap();
        assert!(crate::update::download_with(Some(&git), &long, &folder, &Progress::default()).is_err());
        // One that was stopped.
        let p = Progress::default();
        p.stop.store(true, Relaxed);
        assert!(crate::update::download_with(Some(&git), &release, &folder, &p).is_err());
        assert!(!folder.exists() && !around.join("Update fetch").exists(), "left behind");
        clear(&around).unwrap();
    }
}
