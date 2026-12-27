//! Waits beside the clock, for whoever wants Stowaway to be there from the
//! start. This is the program with nothing but an icon: a press opens the
//! window, and it can say when a drive is almost full or a newer version is
//! out. It never scans.

use crate::once::{self, Which};
use crate::scan::{self, Drive, wide};
use crate::settings::Settings;
use crate::{notice, startup, update};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const FLAG: &str = "--beside-clock";
/// The word that ends it.
const QUIT: &str = "quit";

const PRESSED: u32 = WM_APP + 1;
/// There is a newer version.
const NEWER: u32 = WM_APP + 2;
const OPEN: usize = 1;
const CLOSE: usize = 2;
const GB: u64 = 1 << 30;

/// What a notification can be about.
#[derive(Clone)]
enum Said {
    Full(String),
    Newer,
}

#[derive(Default)]
struct Clock {
    data: Option<PathBuf>,
    /// The drives it has mentioned.
    told: HashSet<String>,
    /// What the last notification was about.
    last: Option<Said>,
    shown: bool,
}

thread_local! {
    // Never held while Windows can call back.
    static CLOCK: RefCell<Clock> = RefCell::default();
}

/// Starts one, unless there is one already.
pub fn start() {
    if let Some(door) = once::door(Which::Clock) {
        drop(door);
        open_me(&[FLAG]);
    }
}

pub fn stop() {
    once::knock(Which::Clock, QUIT);
}

fn open_me(words: &[&str]) {
    if let Ok(me) = std::env::current_exe() {
        let _ = std::process::Command::new(me).args(words).spawn();
    }
}

/// Runs until somebody ends it.
pub fn run(data: Option<PathBuf>) {
    let Some(door) = once::door(Which::Clock) else { return };
    CLOCK.with_borrow_mut(|clock| clock.data = data);
    unsafe {
        let name = wide("Stowaway beside the clock");
        let me = GetModuleHandleW(null());
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(hear);
        (class.hInstance, class.lpszClassName) = (me, name.as_ptr());
        RegisterClassW(&class);
        let window = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), me, null());
        if window.is_null() {
            return;
        }
        let there = window as isize;
        std::thread::spawn(move || {
            once::listen(door, |word| word == QUIT && PostMessageW(there as HWND, WM_CLOSE, 0, 0) != 0)
        });
        look(window);
        // Windows is busy enough just after it has started.
        SetTimer(window, 1, 60_000, None);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        PRESSED => match l as u32 & 0xFFFF {
            NIN_SELECT | NIN_KEYSELECT => open(None),
            NIN_BALLOONUSERCLICK => open(CLOCK.with_borrow(|clock| clock.last.clone())),
            WM_CONTEXTMENU => menu(window, w as i16 as i32, (w >> 16) as i16 as i32),
            _ => {}
        },
        NEWER => {
            notice::say_update(window, &update::written([(w >> 16) as u32, w as u32 & 0xFFFF, l as u32]));
            CLOCK.with_borrow_mut(|clock| clock.last = Some(Said::Newer));
        }
        WM_TIMER => {
            look(window);
            mention(window);
            unsafe { SetTimer(window, 1, 600_000, None) };
        }
        WM_QUERYENDSESSION => return 1,
        WM_CLOSE => unsafe {
            DestroyWindow(window);
        },
        WM_ENDSESSION if w != 0 => unsafe {
            DestroyWindow(window);
        },
        WM_DESTROY => unsafe {
            notice::hide(window);
            PostQuitMessage(0);
        },
        _ if message == notice::forgotten() => {
            CLOCK.with_borrow_mut(|clock| clock.shown = false);
            look(window);
        }
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// Shows the icon, or brings what it says up to date. If there is no place for
/// it yet, the timer or the taskbar brings this back here.
fn look(window: HWND) {
    let shown = CLOCK.with_borrow(|clock| clock.shown);
    let shown = notice::show(window, PRESSED, &tip(&scan::drives()), shown);
    CLOCK.with_borrow_mut(|clock| clock.shown = shown);
}

fn tip(drives: &[Drive]) -> String {
    let free = drives.iter().filter(|d| d.fixed).map(|d| format!("\n{} {} free", d.letter, written(d.free)));
    format!("Stowaway{}", free.collect::<String>())
}

/// The same way the page writes it.
fn written(bytes: u64) -> String {
    let (n, unit) = if bytes >= 1000 * GB { (bytes as f64 / GB as f64 / 1024.0, "TB") } else { (bytes as f64 / GB as f64, "GB") };
    if n < 100.0 { format!("{n:.1} {unit}") } else { format!("{n:.0} {unit}") }
}

/// A tenth, but on a large drive 20 GB is still plenty.
fn too_little(total: u64) -> u64 {
    (total / 10).min(20 * GB)
}

/// A drive to mention now. Each only once, until it has had some room again.
fn news(told: &mut HashSet<String>, drives: Vec<Drive>) -> Option<Drive> {
    told.retain(|letter| drives.iter().all(|d| d.letter != *letter || d.free < too_little(d.total) / 4 * 5));
    drives.into_iter().filter(|d| d.fixed && d.free < too_little(d.total)).find(|d| told.insert(d.letter.clone()))
}

/// Says that a drive is almost full, or that there is a newer version, if the
/// person wants to hear that.
fn mention(window: HWND) {
    let data = CLOCK.with_borrow(|clock| clock.data.clone());
    let settings = data.as_deref().map(Settings::load).unwrap_or_default();
    let full = settings.full.then(|| CLOCK.with_borrow_mut(|clock| news(&mut clock.told, scan::drives()))).flatten();
    if let Some(drive) = full {
        let text = format!("There is {} left. Press here to see what can go.", written(drive.free));
        notice::say(window, &format!("{} is almost full", drive.letter), &text, true);
        CLOCK.with_borrow_mut(|clock| clock.last = Some(Said::Full(drive.letter)));
        // One at a time.
        return;
    }
    let Some(data) = data.filter(|_| settings.updates && settings.notify) else { return };
    let there = window as isize;
    // GitHub can take a while to answer, and the icon must not.
    std::thread::spawn(move || {
        let _ = update::look(&data, false);
        if let Some([a, b, c]) = update::to_mention(&data) {
            unsafe { PostMessageW(there as HWND, NEWER, (a as usize) << 16 | b as usize, c as isize) };
        }
    });
}

fn open(said: Option<Said>) {
    // Windows let this one come to the front because it was pressed. That goes
    // on to the window, whichever program that turns out to be.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    match &said {
        Some(Said::Full(drive)) => open_me(&[startup::LOOK, drive]),
        Some(Said::Newer) => open_me(&[startup::UPDATE]),
        None => open_me(&[]),
    }
}

fn menu(window: HWND, x: i32, y: i32) {
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, OPEN, wide("Open Stowaway").as_ptr());
        AppendMenuW(menu, MF_STRING, CLOSE, wide("Quit for now").as_ptr());
        SetMenuDefaultItem(menu, OPEN as u32, 0);
        // Without this it stays when somebody presses beside it.
        SetForegroundWindow(window);
        let chosen = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as usize
    };
    match chosen {
        OPEN => open(None),
        CLOSE => unsafe {
            PostMessageW(window, WM_CLOSE, 0, 0);
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(letter: &str, total: u64, free: u64, fixed: bool) -> Drive {
        Drive { letter: letter.into(), label: String::new(), total: total * GB, free: free * GB, fixed }
    }

    #[test]
    fn a_full_drive_is_mentioned_once() {
        let mut told = HashSet::new();
        let mut say = |drives: &[Drive]| news(&mut told, drives.to_vec()).map(|d| d.letter);
        let (small, large) = (drive("C:", 120, 11, true), drive("D:", 4000, 19, true));
        assert_eq!(say(&[drive("C:", 120, 13, true), drive("D:", 4000, 25, true), drive("E:", 32, 0, false)]), None);
        // One at a time.
        assert_eq!(say(&[small.clone(), large.clone()]).as_deref(), Some("C:"));
        assert_eq!(say(&[small.clone(), large.clone()]).as_deref(), Some("D:"));
        assert_eq!(say(&[small.clone(), large.clone()]), None);
        // Around the limit it keeps quiet, and after real room it speaks again.
        assert_eq!(say(&[drive("C:", 120, 14, true)]), None);
        assert_eq!(say(std::slice::from_ref(&small)), None);
        assert_eq!(say(&[drive("C:", 120, 30, true)]), None);
        assert_eq!(say(&[small]).as_deref(), Some("C:"));
    }

    #[test]
    fn says_how_much_is_free() {
        let all: Vec<Drive> = (b'A'..=b'Z').map(|l| drive(&format!("{}:", l as char), 4000, 1024, true)).collect();
        let text = tip(&all);
        assert!(text.starts_with("Stowaway\nA: 1.0 TB free\nB:"), "{text}");
        assert_eq!((written(8 * GB + GB / 4), written(331 * GB)), ("8.2 GB".into(), "331 GB".into()));
    }
}
