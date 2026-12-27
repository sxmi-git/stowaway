//! Stowaway: what is taking up space on this PC, explained.
//!
//! The program can be started in four ways. Usually it opens its window. It can
//! also wait beside the clock (`clock.rs`), read drives as administrator for the
//! window (`reader.rs`), or remove what it kept when it is uninstalled.

#![windows_subsystem = "windows"]

mod app;
mod clock;
mod compress;
mod delete;
mod dupes;
mod explain;
mod found;
mod git;
mod guard;
mod history;
mod index;
mod memory;
mod mft;
mod moving;
mod once;
mod page;
mod query;
mod reader;
mod scan;
mod settings;
mod startup;
mod system;
mod tags;
mod update;
mod watch;
mod window;

use once::Which;
use settings::Settings;
use startup::Start;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    // Not from the folder this was started in, which could be anybody's.
    unsafe { windows_sys::Win32::System::LibraryLoader::SetDllDirectoryW(scan::wide("").as_ptr()) };
    let data = guard::known(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData).map(|p| PathBuf::from(p).join("Stowaway"));
    if std::env::args_os().any(|a| a == "--remove-data") {
        return remove_data(data);
    }
    // Names on the disk don't have to be proper text.
    let words = || std::env::args_os().map(|a| a.to_string_lossy().into_owned());
    if let Some(name) = words().skip_while(|a| a != reader::FLAG).nth(1) {
        make_threads();
        return reader::serve(&name);
    }
    // Edge gives up administrator rights, and any program could reach into
    // the window of one that has them. Only the reader needs them.
    if guard::raised() {
        let tried = std::env::args_os().any(|a| a == system::AGAIN);
        if tried || system::step_down().is_err() {
            window::complain(
                "Open Stowaway without administrator rights. It only needs those to scan the folders Windows \
                 keeps private, and asks for them when you choose to scan as administrator.",
            );
        }
        return;
    }
    if std::env::args_os().any(|a| a == clock::FLAG) {
        return clock::run(data);
    }
    let wanted = startup::wanted(words());
    // If there is one open, that one comes to the front instead.
    let mut door = None;
    for _ in 0..100 {
        door = once::door(Which::Window);
        if door.is_some() {
            break;
        }
        if once::knock(Which::Window, wanted.as_deref().unwrap_or_default()) {
            return;
        }
        // The one that is there is just closing.
        std::thread::sleep(Duration::from_millis(50));
    }
    make_threads();
    let settings = data.as_deref().map(Settings::load).unwrap_or_default();
    let first = wanted.or_else(|| startup::place(&format!("{}:", settings.first?)));

    if let Some(data) = &data {
        tidy(data.clone());
    }
    window::open(data, settings, first, door);
}

/// What other versions left behind, and what one of them may have ended.
fn tidy(data: PathBuf) {
    let folder = data.join("Update");
    update::tidy(&folder);
    // Just after an update its setup is still busy for a moment.
    std::thread::spawn(move || {
        // What earlier versions kept of running as administrator.
        let _ = std::fs::remove_dir_all(data.join("Administrator"));
        history::forget(&data.join("Sizes"), " admin");
        // It ends when a new version is installed.
        if startup::now() == Start::Clock {
            clock::start();
        }
        for wait in [5, 20, 60] {
            if !folder.exists() {
                break;
            }
            std::thread::sleep(Duration::from_secs(wait));
            // Not while a new one is being fetched, which tidies up as well.
            let Ok(_mine) = update::FOLDER.try_lock() else { break };
            update::tidy(&folder);
        }
    });
}

/// For everything that is done many at a time. Folders can be nested deeply, so
/// each gets plenty of stack.
fn make_threads() {
    let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();
}

/// Started by the uninstaller, as administrator: takes away everything that
/// Stowaway kept about this PC. The person's own folder is seen to with only
/// their rights, because they could have put a link there.
fn remove_data(data: Option<PathBuf>) {
    // Windows can't delete a program that is open.
    once::knock(Which::Window, once::CLOSE);
    clock::stop();
    for _ in 0..100 {
        if once::door(Which::Window).is_some() && once::door(Which::Clock).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    startup::forget();
    for _ in 0..20 {
        let gone = |folder: &PathBuf| std::fs::symlink_metadata(folder).is_err();
        let mine = data.as_ref().is_none_or(|data| {
            let _ = guard::as_user(|| std::fs::remove_dir_all(data).or_else(|_| std::fs::remove_dir(data)));
            gone(data)
        });
        let safe = !guard::elevated() || guard::forget_private();
        if mine && safe {
            return;
        }
        // The window's browser takes a moment to let go of its files.
        std::thread::sleep(Duration::from_millis(250));
    }
}
