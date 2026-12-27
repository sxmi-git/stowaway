//! Text on the clipboard.

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

const TEXT: u32 = 13;

/// Another program can have it for a moment.
fn open() -> bool {
    (0..10).any(|n| {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        // Windows asks for the window that what is copied will belong to.
        unsafe { OpenClipboard(GetActiveWindow()) != 0 }
    })
}

/// Says whether it worked.
pub fn copy(text: &str) -> bool {
    // Tests leave the real one alone.
    if cfg!(test) {
        return true;
    }
    let letters: Vec<u16> = text.encode_utf16().chain([0]).collect();
    if !open() {
        return false;
    }
    unsafe {
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, letters.len() * 2);
        let to = if memory.is_null() { std::ptr::null_mut() } else { GlobalLock(memory) };
        let mut done = false;
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(letters.as_ptr(), to as *mut u16, letters.len());
            GlobalUnlock(memory);
            // From here on it belongs to Windows.
            done = !SetClipboardData(TEXT, memory as _).is_null();
            if !done {
                GlobalFree(memory);
            }
        }
        CloseClipboard();
        done
    }
}

pub fn paste() -> Option<String> {
    if cfg!(test) || !open() {
        return None;
    }
    unsafe {
        let memory = GetClipboardData(TEXT);
        let mut text = None;
        if !memory.is_null() {
            let from = GlobalLock(memory as _) as *const u16;
            if !from.is_null() {
                let letters = std::slice::from_raw_parts(from, (GlobalSize(memory as _) / 2).min(100_000));
                let end = letters.iter().position(|c| *c == 0).unwrap_or(letters.len());
                text = Some(String::from_utf16_lossy(&letters[..end]));
                GlobalUnlock(memory as _);
            }
        }
        CloseClipboard();
        text
    }
}
