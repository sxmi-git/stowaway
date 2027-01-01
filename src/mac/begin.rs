//! How the program begins on a Mac.

use crate::settings::Settings;
use crate::window::{self, Wanted};
use crate::{disk, guard, make_threads, scan, startup};
use std::path::PathBuf;

pub fn begin() {
    if guard::elevated() {
        return window::complain("Open Stowaway without sudo. It never needs that.");
    }
    // Not the folder this was started in, which would be kept busy.
    let _ = std::env::set_current_dir("/");
    disk::stay_offline();
    let data = PathBuf::from(guard::home()).join("Library/Application Support/Stowaway");
    make_threads();
    let settings = Settings::load(&data);
    let words = std::env::args_os().map(|a| a.to_string_lossy().into_owned());
    let place = startup::wanted(words).or_else(|| startup::place(&scan::signed(settings.first?)));
    window::open(Some(data), settings, place.map_or(Wanted::Nothing, Wanted::Place));
}
