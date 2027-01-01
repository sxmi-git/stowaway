//! The icon in the Dock: it says how far something is, and jumps once when that
//! is done and nobody is looking.

use super::Sign;
use crate::page::Far;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
use objc2_foundation::NSString;

/// Has to be called where the window is.
pub fn mark(_: isize, sign: Sign) {
    let Some(here) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(here);
    let label = match sign {
        Sign::Leave => return,
        Sign::Fill(Far::Part(part)) => Some(format!("{:.0}%", part * 100.0)),
        Sign::Fill(_) => Some("…".to_string()),
        Sign::Done(_) => None,
    };
    app.dockTile().setBadgeLabel(label.map(|label| NSString::from_str(&label)).as_deref());
    if sign == Sign::Done(true) && !app.isActive() {
        app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}
