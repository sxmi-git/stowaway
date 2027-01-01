//! The Trash, Finder and a few other things that macOS does.

use crate::delete::{Target, for_good, weigh};
use crate::scan::{self, Progress};
use crate::{guard, window};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Status {
    pub bin_size: u64,
    pub bin_items: u64,
    /// macOS didn't let Stowaway look in the Trash.
    pub closed: bool,
}

impl Status {
    /// Why it isn't known what is in the bin.
    pub fn closed_bin(&self) -> Option<&'static str> {
        self.closed.then_some("macOS keeps the Trash closed to other apps until you allow Full Disk Access in Settings. You can always empty it in Finder.")
    }
}

/// Every drive has a Trash of its own, with a part for each person.
fn bins() -> Vec<PathBuf> {
    let own = unsafe { libc::getuid() };
    let others = scan::drives().into_iter().filter(|d| !d.letter.is_empty());
    let mut all = vec![PathBuf::from(guard::home()).join(".Trash")];
    all.extend(others.map(|d| Path::new(&d.letter).join(format!(".Trashes/{own}"))));
    all.retain(|bin| fs::symlink_metadata(bin).is_ok_and(|meta| meta.is_dir()));
    all
}

/// What is in a Trash. Finder keeps notes of its own in there.
fn inside(bin: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(fs::read_dir(bin)?.flatten().filter(|e| e.file_name() != ".DS_Store").map(|e| e.path()).collect())
}

pub fn status() -> Status {
    let mut status = Status::default();
    for bin in bins() {
        match inside(&bin) {
            Ok(things) => {
                status.bin_items += things.len() as u64;
                status.bin_size += things.iter().map(|path| weigh(path, &Progress::default()).bytes).sum::<u64>();
            }
            Err(_) => status.closed = true,
        }
    }
    status
}

pub fn empty_bin(window: isize) -> Result<(), String> {
    let status = status();
    let what = if status.bin_items == 1 { "the item".to_string() } else { format!("the {} items", status.bin_items) };
    let question = format!("Delete {what} in the Trash for good?");
    if !window::agreed(window, &question, "This can't be undone.", "Empty the Trash") {
        return Err("The Trash was not emptied.".into());
    }
    let mut targets = vec![];
    for path in bins().iter().flat_map(|bin| inside(bin).unwrap_or_default()) {
        targets.push(Target { asked: String::new(), path, contents: false, note: String::new(), how: String::new() });
    }
    let tally = for_good(&targets, &Progress::default());
    let left = tally.count(|t| &t.in_use) + tally.count(|t| &t.denied) + tally.count(|t| &t.other);
    if left == 0 { Ok(()) } else { Err("macOS didn't allow some of it to be deleted. Try emptying the Trash in Finder.".into()) }
}

fn place(path: &str) -> objc2::rc::Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&scan::long(path).to_string_lossy()))
}

/// Opens a file or folder the way a double press in Finder does.
pub fn open(path: &str) {
    let path = path.to_string();
    window::on_main(move || {
        NSWorkspace::sharedWorkspace().openURL(&place(&path));
    });
}

/// Shows where something is, in Finder.
pub fn show(path: &str) {
    let path = path.to_string();
    window::on_main(move || {
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[place(&path)]));
    });
}

/// Opens a page in the browser, or a part of System Settings.
pub fn open_page(address: &'static str) {
    window::on_main(move || {
        if let Some(address) = NSURL::URLWithString(&NSString::from_str(address)) {
            NSWorkspace::sharedWorkspace().openURL(&address);
        }
    });
}

/// Whether an app is open right now.
pub fn is_open(app: &Path) -> bool {
    let app = scan::plain(app).to_lowercase();
    objc2::rc::autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace().runningApplications().iter().any(|one| {
            let place = one.bundleURL().and_then(|place| place.path());
            place.is_some_and(|path| scan::plain(Path::new(&path.to_string())).to_lowercase() == app)
        })
    })
}

/// Free space on the drive the Mac starts from.
pub fn free() -> u64 {
    scan::drive("").map_or(0, |d| d.free)
}

/// Gives memory that isn't needed any more back to macOS.
pub fn give_back() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
    }
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

/// The day, month and year of a time in seconds since 1970, on the clock here.
pub fn day_of(time: u64) -> Option<(u32, u32, u32)> {
    let time = i64::try_from(time).ok()?;
    let mut day: libc::tm = unsafe { std::mem::zeroed() };
    let known = !unsafe { libc::localtime_r(&time, &mut day) }.is_null();
    known.then_some((day.tm_mday as u32, day.tm_mon as u32 + 1, u32::try_from(day.tm_year + 1900).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_day_it_was() {
        // Noon, so that it is the same day nearly everywhere.
        assert_eq!(day_of(1_700_049_600), Some((15, 11, 2023)));
        assert_eq!(day_of(u64::MAX), None);
    }

    #[test]
    fn knows_the_trash_and_what_is_free() {
        let status = status();
        assert!(status.closed || status.bin_size == 0 || status.bin_items > 0, "{status:?}");
        assert!(free() > 0);
        give_back();
    }
}
