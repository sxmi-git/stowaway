//! Whether Stowaway opens when somebody logs in, and what it was asked to look
//! at. The first is a small file in the person's own folder, the way macOS has
//! for programs that do this, and only there if they asked for it.

use crate::{guard, scan};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Followed by the folder or drive to look through.
pub const LOOK: &str = "--look";

const NAME: &str = "io.github.sxmi-git.stowaway";

/// What happens when somebody logs in.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    Nothing,
    Window,
}

fn file() -> PathBuf {
    PathBuf::from(guard::home()).join(format!("Library/LaunchAgents/{NAME}.plist"))
}

pub fn now() -> Start {
    if file().is_file() { Start::Window } else { Start::Nothing }
}

pub fn set(start: Start) -> io::Result<()> {
    set_at(&file(), start)
}

fn set_at(file: &Path, start: Start) -> io::Result<()> {
    match start {
        Start::Window => {
            let me = std::env::current_exe()?;
            let me = me.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
            // From a disk image it would be gone by then.
            if me.starts_with("/Volumes/") || me.contains("/AppTranslocation/") {
                return Err(io::Error::other("Put Stowaway in your Applications folder first."));
            }
            guard::write(file, list(me).as_bytes())
        }
        Start::Nothing => match fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// The file that tells macOS about it.
fn list(me: &str) -> String {
    let me = me.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{NAME}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{me}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

/// Finder has no menu that a program can simply add itself to. A folder can be
/// dropped on Stowaway instead.
pub fn in_menu() -> bool {
    false
}

pub fn set_menu(_: bool) -> io::Result<()> {
    Ok(())
}

/// The folder or drive that this was opened for.
pub fn wanted(mut words: impl Iterator<Item = String>) -> Option<String> {
    words.find(|word| word == LOOK)?;
    place(&words.next()?)
}

/// A folder or drive as a scan wants it, if it is there: `` for the one the Mac
/// starts from, or `/Users`.
pub fn place(text: &str) -> Option<String> {
    if !(text.is_empty() || text.starts_with('/')) || text.contains('\0') {
        return None;
    }
    let real = scan::real(text);
    scan::long(&real).is_dir().then_some(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_takes_folders_that_are_there() {
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>().into_iter();
        assert_eq!(wanted(words(&["stowaway", LOOK, "/Users/"])).as_deref(), Some("/Users"));
        assert_eq!(wanted(words(&["stowaway", LOOK, "/"])).as_deref(), Some(""));
        for bad in ["Users", "/Users/nobody is called this", "/etc/hosts"] {
            assert_eq!(wanted(words(&["stowaway", LOOK, bad])), None, "{bad}");
        }
        assert_eq!(wanted(words(&["stowaway", "/Users"])), None);
    }

    #[test]
    fn is_remembered_and_forgotten() {
        let file = std::env::temp_dir().join(format!("stowaway-start-{}.plist", std::process::id()));
        set_at(&file, Start::Window).unwrap();
        let made = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(&file).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
        assert!(list("/Users/sam/A & B").contains("A &amp; B"));
        set_at(&file, Start::Nothing).unwrap();
        set_at(&file, Start::Nothing).unwrap();
        assert!(!file.exists());
    }
}
