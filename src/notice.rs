//! Notifications, which Windows shows for whoever has an icon beside the clock.

use crate::scan::wide;
use std::ptr::null;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The icon of a window. What happens to it comes back as `message`.
pub fn about(window: HWND, message: u32) -> NOTIFYICONDATAW {
    let mut icon: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    (icon.hWnd, icon.uID, icon.uCallbackMessage) = (window, 1, message);
    icon
}

/// Shows the icon, or brings what it says up to date. Says whether it is there:
/// while Windows is starting there may be no place for it yet.
pub fn show(window: HWND, message: u32, tip: &str, there: bool) -> bool {
    static ICON: OnceLock<isize> = OnceLock::new();
    let picture = *ICON.get_or_init(|| unsafe {
        let (wide, high) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        // The program's own icon has number 1.
        LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, wide, high, 0) as isize
    });
    let mut icon = about(window, message);
    icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    icon.hIcon = picture as HICON;
    fill(&mut icon.szTip, tip);
    unsafe {
        if there && Shell_NotifyIconW(NIM_MODIFY, &icon) != 0 {
            return true;
        }
        let there = Shell_NotifyIconW(NIM_ADD, &icon) != 0;
        icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &icon);
        there
    }
}

pub fn hide(window: HWND) {
    unsafe { Shell_NotifyIconW(NIM_DELETE, &about(window, 0)) };
}

/// Says something with a notification. The icon has to be there.
pub fn say(window: HWND, title: &str, text: &str, warning: bool) {
    let mut icon = about(window, 0);
    icon.uFlags = NIF_INFO;
    icon.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_USER } | NIIF_RESPECT_QUIET_TIME;
    fill(&mut icon.szInfoTitle, title);
    fill(&mut icon.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &icon) };
}

/// The same words from the window and from beside the clock.
pub fn say_update(window: HWND, version: &str) {
    say(window, &format!("Stowaway {version} is out"), "Press here to install it. Windows asks for permission first.", false);
}

/// As much of a text as there is room for, and an end.
fn fill(room: &mut [u16], text: &str) {
    let most = room.len() - 1;
    let mut at = 0;
    for c in text.chars() {
        let mut two = [0; 2];
        let c = c.encode_utf16(&mut two);
        if at + c.len() > most {
            break;
        }
        room[at..at + c.len()].copy_from_slice(c);
        at += c.len();
    }
    room[at..].fill(0);
}

/// Sent to every window when File Explorer has started again and has forgotten
/// all icons.
pub fn forgotten() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_fit() {
        let mut room = [1u16; 4];
        fill(&mut room, "ab😀");
        assert_eq!(room, [b'a' as u16, b'b' as u16, 0, 0]);
        let mut room = [1u16; 128];
        fill(&mut room, &"x".repeat(300));
        assert_eq!((room[126], room[127]), (b'x' as u16, 0));
    }
}
