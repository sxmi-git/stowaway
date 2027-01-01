//! Text on the clipboard.

use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// Says whether it worked.
pub fn copy(text: &str) -> bool {
    // Tests leave the real one alone.
    if cfg!(test) {
        return true;
    }
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
}

pub fn paste() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?;
    Some(text.to_string().chars().take(100_000).collect())
}
