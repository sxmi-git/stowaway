//! Who this Mac says is using it, and what Stowaway may look at.
//!
//! Here Stowaway never has more rights than the person who opened it. macOS
//! keeps some folders closed to every program until that person allows it in
//! System Settings, which it calls Full Disk Access.

pub use crate::files::{read, write};
use std::ffi::CStr;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Asked from macOS, because anybody can change an environment variable.
pub fn home() -> String {
    let mut about: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    let mut text = vec![0; 16 << 10];
    let folder = unsafe {
        let result = libc::getpwuid_r(libc::getuid(), &mut about, text.as_mut_ptr(), text.len(), &mut found);
        (result == 0 && !found.is_null() && !about.pw_dir.is_null()).then(|| CStr::from_ptr(about.pw_dir).to_string_lossy().into_owned())
    };
    let folder = folder.filter(|folder| folder.starts_with('/') && folder.len() > 1);
    folder.unwrap_or_else(|| "/var/empty".into()).trim_end_matches('/').to_string()
}

/// Whether this was opened as the one who may do everything.
pub fn elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn as_user<T>(job: impl FnOnce() -> T) -> io::Result<T> {
    Ok(job())
}

/// Whether macOS lets Stowaway look everywhere. There is no way to ask, but
/// this file only opens for those that may. Trying also puts Stowaway on the
/// list in System Settings.
pub fn sees_all() -> bool {
    const LIST: &str = "Library/Application Support/com.apple.TCC/TCC.db";
    [home(), String::new()].iter().any(|around| File::open(format!("{around}/{LIST}")).is_ok())
}

/// Opens a folder, unless there is a link anywhere on the way to it.
pub fn open_folder(path: &Path) -> io::Result<File> {
    fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY).open(path)
}

/// Whether something belongs to the person who is using this.
pub fn is_ours(meta: &fs::Metadata) -> bool {
    meta.uid() == unsafe { libc::getuid() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_whose_folder_it_is() {
        let home = home();
        assert!(fs::metadata(&home).is_ok_and(|meta| meta.is_dir() && is_ours(&meta)), "{home}");
        assert!(!is_ours(&fs::metadata("/System").unwrap()) || elevated());
    }

    #[test]
    fn follows_no_links() {
        let folder = std::env::temp_dir().canonicalize().unwrap().join(format!("stowaway-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("real/inside")).unwrap();
        std::os::unix::fs::symlink(folder.join("real"), folder.join("link")).unwrap();
        assert!(open_folder(&folder.join("real/inside")).is_ok());
        assert!(open_folder(&folder.join("link")).is_err() && open_folder(&folder.join("link/inside")).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
