//! Listens for changes on a drive, so that search stays right without
//! scanning again. Only notes what changed; nothing is read until a search.

use crate::scan::{long, wide};
use std::collections::HashSet;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Storage::FileSystem::*;

/// More than this between two searches and a new scan is the better answer.
const MOST: usize = 100_000;

#[derive(Default)]
pub struct Watch {
    changed: Mutex<HashSet<String>>,
    missed: AtomicBool,
}

impl Watch {
    /// `None` for drives that can be pulled out: listening would stop Windows
    /// from ejecting them.
    pub fn start(base: &str) -> Option<Arc<Watch>> {
        const FIXED: u32 = 3;
        const LIST_FOLDER: u32 = 1;
        let root = wide(&format!("{}\\", base.get(..2)?));
        if unsafe { GetDriveTypeW(root.as_ptr()) } != FIXED {
            return None;
        }
        let folder = fs::OpenOptions::new()
            .access_mode(LIST_FOLDER)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(long(base))
            .ok()?;
        let watch = Arc::new(Watch::default());
        let (weak, base) = (Arc::downgrade(&watch), base.to_string());
        std::thread::spawn(move || {
            // Numbers rather than bytes, because Windows wants them aligned.
            let mut buffer = vec![0u32; 64 << 10];
            loop {
                let mut got = 0u32;
                let ok = unsafe {
                    ReadDirectoryChangesW(
                        folder.as_raw_handle() as _,
                        buffer.as_mut_ptr() as _,
                        (buffer.len() * 4) as u32,
                        1,
                        FILE_NOTIFY_CHANGE_FILE_NAME
                            | FILE_NOTIFY_CHANGE_DIR_NAME
                            | FILE_NOTIFY_CHANGE_SIZE
                            | FILE_NOTIFY_CHANGE_LAST_WRITE,
                        &mut got,
                        std::ptr::null_mut(),
                        None,
                    )
                };
                // Nobody needs this any more.
                let Some(watch) = weak.upgrade() else { return };
                if ok == 0 {
                    watch.missed.store(true, Relaxed);
                    return;
                }
                watch.note(&base, &buffer[..(got as usize).div_ceil(4)]);
            }
        });
        Some(watch)
    }

    fn note(&self, base: &str, records: &[u32]) {
        let mut changed = self.changed.lock().unwrap();
        // Windows sends nothing when there was more than it could hold.
        if records.is_empty() || changed.len() > MOST {
            self.missed.store(true, Relaxed);
            changed.clear();
            return;
        }
        for name in names(records) {
            changed.insert(format!("{base}\\{name}"));
        }
    }

    pub fn take(&self) -> HashSet<String> {
        let changed = std::mem::take(&mut *self.changed.lock().unwrap());
        changed.into_iter().map(whole_name).collect()
    }

    pub fn missed(&self) -> bool {
        self.missed.load(Relaxed)
    }
}

/// Reads FILE_NOTIFY_INFORMATION: where the next one starts, what happened,
/// the length of the name in bytes, and the name.
fn names(records: &[u32]) -> Vec<String> {
    let mut found = vec![];
    let mut at = 0;
    while let Some([next, _, length]) = records.get(at..at + 3) {
        let units = *length as usize / 2;
        let Some(text) = records.get(at + 3..at + 3 + units.div_ceil(2)) else { break };
        let text: Vec<u16> = text.iter().flat_map(|n| [*n as u16, (*n >> 16) as u16]).take(units).collect();
        found.push(String::from_utf16_lossy(&text));
        if *next < 12 {
            break;
        }
        at += *next as usize / 4;
    }
    found
}

/// Windows sometimes reports the short name old programs use, like PROGRA~1.
fn whole_name(path: String) -> String {
    if !path.contains('~') {
        return path;
    }
    let short = wide(&long(&path).to_string_lossy());
    let mut buffer = vec![0u16; 4096];
    let n = unsafe { GetLongPathNameW(short.as_ptr(), buffer.as_mut_ptr(), 4096) } as usize;
    if n == 0 || n > 4096 {
        return path;
    }
    String::from_utf16_lossy(&buffer[..n]).trim_start_matches(r"\\?\").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_records_are_survived() {
        assert_eq!(names(&[0, 1, 4, 0x0062_0061]), ["ab"]);
        assert!(names(&[0, 1, 400, 0]).is_empty());
        assert!(names(&[u32::MAX, 1]).is_empty());
        assert_eq!(names(&[u32::MAX, 1, 0, 0]).len(), 1);
    }

    #[test]
    fn hears_about_a_new_file() {
        let dir = std::env::temp_dir().join("stowaway-watch-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let base = dir.to_str().unwrap().replace('/', "\\");
        let watch = Watch::start(&base).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        fs::write(dir.join("hello there.txt"), "hi").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(watch.take().iter().any(|p| p.ends_with("hello there.txt")));
        assert!(!watch.missed());
        drop(watch);
        fs::remove_dir_all(&dir).unwrap();
    }
}
