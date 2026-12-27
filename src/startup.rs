//! How Windows opens Stowaway: when it starts, and from the right-click menu
//! of folders. Both are in the part of the registry that belongs to the person
//! who is signed in, and only there if they asked for it.

use crate::scan::{self, wide};
use crate::{clock, guard};
use serde::{Deserialize, Serialize};
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::*;

/// Followed by the folder or drive to look through.
pub const LOOK: &str = "--look";
/// To install a newer version, after a press on its notification.
pub const UPDATE: &str = "--update";

const NAME: &str = "Stowaway";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What was switched off in Task Manager or in the settings of Windows.
const SWITCHED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const MENUS: [&str; 2] = [r"Software\Classes\Directory\shell\Stowaway", r"Software\Classes\Drive\shell\Stowaway"];

/// What happens when Windows starts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    Nothing,
    Clock,
    Window,
}

fn check(result: u32) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(result as i32)) }
}

/// The same, but it is fine if there was nothing to remove.
fn gone(result: u32) -> io::Result<()> {
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(result) }
}

/// Puts a text in the registry. Without a name it is what the key itself says.
fn write(key: &str, name: Option<&str>, text: &str) -> io::Result<()> {
    let (key, name, text) = (wide(key), name.map(wide), wide(text));
    let name = name.as_ref().map_or(null(), |n| n.as_ptr());
    check(unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name, REG_SZ, text.as_ptr() as _, size_of_val(&text[..]) as u32) })
}

fn text(key: &str, name: Option<&str>) -> Option<String> {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    let (key, name) = (wide(key), name.map(wide));
    let name = name.as_ref().map_or(null(), |n| n.as_ptr());
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name, RRF_RT_REG_SZ, null_mut(), buffer.as_mut_ptr() as _, &mut size) };
    (found == 0).then(|| String::from_utf16_lossy(&buffer[..size as usize / 2]).trim_end_matches('\0').to_string())
}

/// Windows puts an odd number first when something is switched off.
fn switched_off() -> bool {
    let mut what = [0u8; 64];
    let mut size = what.len() as u32;
    let (key, name) = (wide(SWITCHED), wide(NAME));
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_BINARY, null_mut(), what.as_mut_ptr() as _, &mut size)
    };
    found == 0 && what[0] & 1 == 1
}

fn me() -> io::Result<String> {
    Ok(std::env::current_exe()?.to_string_lossy().into_owned())
}

pub fn now() -> Start {
    match text(RUN, Some(NAME)) {
        Some(_) if switched_off() => Start::Nothing,
        Some(line) if line.contains(clock::FLAG) => Start::Clock,
        Some(_) => Start::Window,
        None => Start::Nothing,
    }
}

pub fn set(start: Start) -> io::Result<()> {
    let line = match start {
        Start::Nothing => None,
        Start::Clock => Some(format!("\"{}\" {}", me()?, clock::FLAG)),
        Start::Window => Some(format!("\"{}\"", me()?)),
    };
    let name = wide(NAME);
    match line {
        Some(line) => write(RUN, Some(NAME), &line)?,
        None => gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), name.as_ptr()) })?,
    }
    // Choosing it here counts for more than having switched it off before.
    gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(SWITCHED).as_ptr(), name.as_ptr()) })
}

/// A number that Windows keeps about the person who is signed in.
pub fn read_number(key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let (mut number, mut size) = (0u32, 4);
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), &raw mut number as _, &mut size) };
    (found == 0).then_some(number)
}

/// Whether folders have Stowaway in their right-click menu.
pub fn in_menu() -> bool {
    MENUS.iter().all(|key| text(&format!(r"{key}\command"), None).is_some())
}

pub fn set_menu(on: bool) -> io::Result<()> {
    let me = me()?;
    for key in MENUS {
        if on {
            write(key, None, "Look inside with Stowaway")?;
            write(key, Some("Icon"), &format!("\"{me}\""))?;
            write(&format!(r"{key}\command"), None, &format!("\"{me}\" {LOOK} \"%V\""))?;
        } else {
            gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) })?;
        }
    }
    Ok(())
}

/// Takes all of it away again, with only the person's own rights.
pub fn forget() {
    let _ = guard::as_user(|| {
        let _ = set(Start::Nothing);
        let _ = set_menu(false);
    });
}

/// Whether this was opened to install a newer version, from a notification.
pub fn to_update(mut words: impl Iterator<Item = String>) -> bool {
    words.any(|word| word == UPDATE)
}

/// The folder or drive that this was opened for.
pub fn wanted(mut words: impl Iterator<Item = String>) -> Option<String> {
    words.find(|word| word == LOOK)?;
    place(&words.next()?)
}

/// A folder or drive as a scan wants it, if it is there: `C:` or `C:\Users`.
pub fn place(text: &str) -> Option<String> {
    // Windows says `"C:\"` for a drive, and there `\"` stands for a quote.
    let text = text.trim_end_matches('"');
    let bytes = text.as_bytes();
    let on_a_drive = bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':') && matches!(bytes.get(2), None | Some(b'\\'));
    if !on_a_drive || text.contains(['\0', '"', '/']) {
        return None;
    }
    let whole = std::path::absolute(format!("{}\\", text.trim_end_matches('\\'))).ok()?;
    let whole = whole.to_str()?.trim_end_matches('\\');
    let place = format!("{}{}", whole.get(..1)?.to_uppercase(), whole.get(1..)?);
    scan::long(&place).is_dir().then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_folders_are_looked_through() {
        let windows = crate::system::windows_folder();
        let drive = windows[..2].to_uppercase();
        assert_eq!(place(&format!("{drive}\\\"")), Some(drive.clone()));
        assert_eq!(place(&drive.to_lowercase()), Some(drive.clone()));
        assert_eq!(place(&format!(r"{drive}\Windows\System32\..\")).map(|p| p.to_lowercase()), Some(windows.to_lowercase()));
        for wrong in ["", "C", ":", r"\\server\share", r"\\?\C:\", r"C:Windows", "relative", r"C:\not\there", "C:/Windows", r"\\.\pipe\x", "\u{e9}:"] {
            assert_eq!(place(wrong), None, "{wrong}");
        }
        // A file isn't one either.
        assert_eq!(place(&format!(r"{windows}\explorer.exe")), None);

        let line = |words: &[&str]| wanted(words.iter().map(|w| w.to_string()));
        assert_eq!(line(&["stowaway.exe", LOOK, &windows]).map(|p| p.to_lowercase()), Some(windows.to_lowercase()));
        assert_eq!(line(&["stowaway.exe", &windows]), None);
        assert_eq!(line(&["stowaway.exe", LOOK]), None);
        let update = |words: &[&str]| to_update(words.iter().map(|w| w.to_string()));
        assert!(update(&["stowaway.exe", UPDATE]) && !update(&["stowaway.exe"]) && !update(&["stowaway.exe", LOOK, "C:"]));
    }
}
