//! The button on the taskbar, or in the Dock: it fills up while something takes a while, and
//! lights up when that is done and nobody is looking.

use crate::page::Far;
/// What is done sooner isn't worth showing, and what took longer than the
/// second is worth a sign. In milliseconds.
const SOON: f64 = 1000.0;
const LONG: f64 = 5000.0;

/// What there is to do about something that takes a while.
#[derive(Default)]
pub struct Watch {
    /// When it began.
    since: Option<f64>,
    shown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Leave,
    Fill(Far),
    /// Nothing more to show, and whether it took long enough to say so.
    Done(bool),
}

impl Watch {
    pub fn see(&mut self, far: Far, now: f64) -> Sign {
        if far == Far::Nothing {
            let Some(since) = self.since.take() else { return Sign::Leave };
            let long = now - since >= LONG;
            return if std::mem::take(&mut self.shown) || long { Sign::Done(long) } else { Sign::Leave };
        }
        if now - *self.since.get_or_insert(now) < SOON {
            return Sign::Leave;
        }
        self.shown = true;
        Sign::Fill(far)
    }
}

#[cfg(windows)]
mod bar {
    use super::Sign;
    use crate::page::Far;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL};
    use windows::core::GUID;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GetForegroundWindow};

    const TASKBAR: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);

    /// Has to be called where the window is. It can call back there.
    pub fn mark(window: isize, sign: Sign) {
        thread_local! {
            static BAR: Option<ITaskbarList3> = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                CoCreateInstance(&TASKBAR, None, CLSCTX_INPROC_SERVER).ok()
            };
        }
        let there = HWND(window as _);
        BAR.with(|bar| unsafe {
            let Some(bar) = bar else { return };
            // Without a taskbar there is nothing to show it on, and that is fine.
            let _ = match sign {
                Sign::Leave => Ok(()),
                Sign::Fill(Far::Part(part)) => bar.SetProgressState(there, TBPF_NORMAL).and_then(|_| bar.SetProgressValue(there, (part * 1000.0) as u64, 1000)),
                Sign::Fill(_) => bar.SetProgressState(there, TBPF_INDETERMINATE),
                Sign::Done(_) => bar.SetProgressState(there, TBPF_NOPROGRESS),
            };
        });
        if sign == Sign::Done(true) && unsafe { GetForegroundWindow() } as isize != window {
            let how = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: window as _, dwFlags: FLASHW_TRAY, uCount: 2, dwTimeout: 0 };
            unsafe { FlashWindowEx(&how) };
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "mac/dock.rs"]
mod bar;

pub use bar::mark;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_takes_a_while_is_shown() {
        let mut watch = Watch::default();
        assert_eq!(watch.see(Far::Nothing, 0.0), Sign::Leave);
        // A drive that is remembered.
        assert_eq!(watch.see(Far::Part(0.5), 100.0), Sign::Leave);
        assert_eq!(watch.see(Far::Nothing, 400.0), Sign::Leave);
        // A first scan.
        assert_eq!(watch.see(Far::Part(0.0), 1000.0), Sign::Leave);
        assert_eq!(watch.see(Far::Part(0.4), 2100.0), Sign::Fill(Far::Part(0.4)));
        assert_eq!(watch.see(Far::Nothing, 3000.0), Sign::Done(false));
        // A folder that moves.
        assert_eq!(watch.see(Far::Unknown, 10_000.0), Sign::Leave);
        assert_eq!(watch.see(Far::Unknown, 12_000.0), Sign::Fill(Far::Unknown));
        assert_eq!(watch.see(Far::Nothing, 90_000.0), Sign::Done(true));
        assert_eq!(watch.see(Far::Nothing, 91_000.0), Sign::Leave);
    }
}
