//! Stowaway: what is taking up space on this PC or Mac, explained.
//!
//! Most of it is the same on Windows and on a Mac. What each system has its own
//! way of doing is in a file of the same name in `mac/`, and in `mac/without.rs`
//! is what a Mac has no use for.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[macro_use]
mod words;
mod app;
#[cfg_attr(target_os = "macos", path = "mac/begin.rs")]
mod begin;
#[cfg(windows)]
mod clock;
#[cfg(windows)]
mod compress;
#[cfg_attr(target_os = "macos", path = "mac/delete.rs")]
mod delete;
#[cfg_attr(target_os = "macos", path = "mac/disk.rs")]
mod disk;
mod dupes;
mod explain;
mod files;
mod found;
#[cfg(windows)]
mod git;
#[cfg_attr(target_os = "macos", path = "mac/guard.rs")]
mod guard;
mod history;
mod index;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod mft;
#[cfg_attr(target_os = "macos", path = "mac/moving.rs")]
mod moving;
#[cfg(windows)]
mod notice;
#[cfg(windows)]
mod once;
mod page;
mod picked;
mod query;
#[cfg(windows)]
mod reader;
mod releases;
mod scan;
mod settings;
#[cfg_attr(target_os = "macos", path = "mac/startup.rs")]
mod startup;
#[cfg_attr(target_os = "macos", path = "mac/system.rs")]
mod system;
mod tags;
mod taskbar;
mod ui;
#[cfg_attr(target_os = "macos", path = "mac/update.rs")]
mod update;
#[cfg_attr(target_os = "macos", path = "mac/watch.rs")]
mod watch;
#[cfg_attr(target_os = "macos", path = "mac/window.rs")]
mod window;
#[cfg(target_os = "macos")]
#[path = "mac/without.rs"]
mod without;

#[cfg(target_os = "macos")]
use without::{compress, memory, reader};

fn main() {
    begin::begin();
}

/// For everything that is done many at a time. Folders can be nested deeply, so
/// each gets plenty of stack.
fn make_threads() {
    let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();
}
