//! Listens for changes on a drive, so that search stays right without
//! scanning again. Only notes what changed; nothing is read until a search.

use crate::scan::{drive_of, long, plain};
use dispatch2::DispatchQueue;
use objc2_core_foundation::{CFArray, CFString};
use objc2_core_services::*;
use std::collections::HashSet;
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// More than this between two searches and a new scan is the better answer.
const MOST: usize = 100_000;
/// macOS gathers what happens for so many seconds.
const GATHER: f64 = 0.5;

pub struct Watch {
    changed: Mutex<HashSet<String>>,
    missed: AtomicBool,
    /// What was asked for, and the drive that it is on.
    base: String,
    drive: String,
    stream: Mutex<Option<Stream>>,
}

struct Stream(FSEventStreamRef);
/// Nothing is done with it but ending it, which can be done from anywhere.
unsafe impl Send for Stream {}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            FSEventStreamStop(self.0);
            FSEventStreamInvalidate(self.0);
            FSEventStreamRelease(self.0);
        }
    }
}

impl Watch {
    /// Listening doesn't keep a drive from being ejected here.
    pub fn start(base: &str) -> Option<Arc<Watch>> {
        let watch = Arc::new(Watch {
            changed: Mutex::default(),
            missed: AtomicBool::new(false),
            base: base.to_string(),
            drive: drive_of(base).to_string(),
            stream: Mutex::default(),
        });
        let place = CFString::from_str(&long(base).to_string_lossy());
        let places = CFArray::from_retained_objects(&[place]);
        // Kept alive by the stream itself, for as long as that may call.
        let weak = Box::into_raw(Box::new(Arc::downgrade(&watch)));
        unsafe extern "C-unwind" fn forget(weak: *const c_void) {
            drop(unsafe { Box::from_raw(weak as *mut std::sync::Weak<Watch>) });
        }
        let mut about = FSEventStreamContext { version: 0, info: weak as *mut c_void, retain: None, release: Some(forget), copyDescription: None };
        let how = kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagWatchRoot;
        let stream = unsafe { FSEventStreamCreate(None, Some(hear), &mut about, places.as_opaque(), kFSEventStreamEventIdSinceNow, GATHER, how) };
        if stream.is_null() {
            return None;
        }
        let stream = Stream(stream);
        let started = unsafe {
            FSEventStreamSetDispatchQueue(stream.0, Some(&DispatchQueue::new("changes", None)));
            FSEventStreamStart(stream.0)
        };
        if !started {
            return None;
        }
        *watch.stream.lock().unwrap() = Some(stream);
        Some(watch)
    }

    fn note(&self, path: &str, flags: u32) {
        let lost = kFSEventStreamEventFlagMustScanSubDirs | kFSEventStreamEventFlagRootChanged | kFSEventStreamEventFlagUnmount;
        let mut changed = self.changed.lock().unwrap();
        if flags & lost != 0 || changed.len() > MOST {
            self.missed.store(true, Relaxed);
            changed.clear();
            return;
        }
        // Other drives are under this one, and they count for themselves.
        let path = plain(Path::new(path));
        if drive_of(&path) == self.drive && path.len() > self.base.len() {
            changed.insert(path);
        }
    }

    pub fn take(&self) -> HashSet<String> {
        std::mem::take(&mut *self.changed.lock().unwrap())
    }

    pub fn missed(&self) -> bool {
        self.missed.load(Relaxed)
    }
}

unsafe extern "C-unwind" fn hear(
    _: ConstFSEventStreamRef,
    weak: *mut c_void,
    count: usize,
    paths: NonNull<c_void>,
    flags: NonNull<FSEventStreamEventFlags>,
    _: NonNull<FSEventStreamEventId>,
) {
    let weak = unsafe { &*(weak as *const std::sync::Weak<Watch>) };
    // Nobody needs this any more.
    let Some(watch) = weak.upgrade() else { return };
    let paths = unsafe { std::slice::from_raw_parts(paths.as_ptr() as *const *const c_char, count) };
    let flags = unsafe { std::slice::from_raw_parts(flags.as_ptr(), count) };
    for (path, flags) in paths.iter().zip(flags) {
        watch.note(&unsafe { CStr::from_ptr(*path) }.to_string_lossy(), *flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn hears_what_changes() {
        let folder = std::env::temp_dir().canonicalize().unwrap().join(format!("stowaway-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("inside")).unwrap();
        let watch = Watch::start(&plain(&folder)).unwrap();
        let mut heard = HashSet::new();
        // macOS takes a moment to begin.
        for n in 0..60 {
            fs::write(folder.join("inside/new.txt"), format!("{n}")).unwrap();
            std::thread::sleep(Duration::from_millis(250));
            heard.extend(watch.take());
            if !heard.is_empty() {
                break;
            }
        }
        assert!(heard.contains(&plain(&folder.join("inside/new.txt"))), "{heard:?}");
        assert!(!watch.missed());
        fs::remove_dir_all(&folder).unwrap();
    }
}
