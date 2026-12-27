//! The window: where it is, what is in it and when it closes.

use crate::app::App;
use crate::settings::Settings;
use crate::{guard, once, page, startup};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SetWindowPlacement, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};
use wry::http::Request;
use wry::raw_window_handle as rwh;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// What the rest of the program has to say to the window.
pub enum Tell {
    Page(String),
    Look(bool),
    /// Shows the window even if the page hasn't reported in.
    Show,
    /// Brings the window to the front, for a folder or drive if there is one.
    Front(Option<String>),
    /// Closes the window, the way its own button does.
    Close,
}

/// Lets the folder box belong to the main window.
pub struct Parent(pub isize);

impl rwh::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let handle = std::num::NonZeroIsize::new(self.0).ok_or(rwh::HandleError::Unavailable)?;
        let raw = rwh::RawWindowHandle::Win32(rwh::Win32WindowHandle::new(handle));
        Ok(unsafe { rwh::WindowHandle::borrow_raw(raw) })
    }
}

impl rwh::HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::windows())
    }
}

/// Opens it and stays until it is closed. `first` is what to look through right
/// away, and `door` is where a second copy of the program leaves word.
pub fn open(data: Option<PathBuf>, settings: Settings, first: Option<String>, door: Option<File>) {
    let events = EventLoopBuilder::<Tell>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Stowaway")
        .with_inner_size(LogicalSize::new(1200.0, 790.0))
        .with_min_inner_size(LogicalSize::new(820.0, 560.0))
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_visible(false)
        .build(&events)
        .expect("Windows did not open a window");
    let handle = window.hwnd();
    let frame = data.as_ref().map(|data| data.join("window.json"));
    let mut largest = frame.as_deref().and_then(Frame::load).is_some_and(|frame| frame.restore(handle));

    let app = Arc::new(App::new(events.create_proxy(), handle, &settings, first.clone(), data.clone()));

    let mut context = WebContext::new(data);
    let known = json!({ "settings": settings, "version": env!("CARGO_PKG_VERSION"), "first": first });
    let ears = app.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_initialization_script(format!("window.known = {known};"))
        .with_custom_protocol("stowaway".into(), |_, request| page::serve(&request))
        .with_ipc_handler(move |request: Request<String>| {
            if !request.uri().to_string().starts_with(page::HOME) {
                return;
            }
            if let Ok(ask) = serde_json::from_str(request.body()) {
                ears.handle(ask);
            }
        })
        // The page never leaves the program and never opens another window.
        .with_navigation_handler(|url| url.starts_with(page::HOME) || url.starts_with("stowaway://localhost"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_devtools(false)
        .with_general_autofill_enabled(false)
        .with_background_color((29, 35, 41, 255))
        .with_url("stowaway://localhost/")
        .build(&window);
    let view = match view {
        Ok(view) => view,
        Err(e) => {
            return complain(&format!(
                "Stowaway needs the Microsoft Edge WebView2 Runtime, which normally comes with \
                 Windows. Install it from Microsoft's website and try again.\n\n{e}"
            ));
        }
    };

    if let Some(door) = door {
        let (app, front) = (app.clone(), Mutex::new(events.create_proxy()));
        std::thread::spawn(move || {
            once::listen(door, |word| {
                let what = if word == once::CLOSE { Tell::Close } else { Tell::Front(startup::place(word)) };
                !app.closing() && front.lock().unwrap().send_event(what).is_ok()
            })
        });
    }
    let show = events.create_proxy();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let _ = show.send_event(Tell::Show);
    });

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &context;
        let closing = app.closing();
        match event {
            Event::UserEvent(Tell::Page(message)) => {
                let _ = view.evaluate_script(&format!("receive({message})"));
            }
            Event::UserEvent(Tell::Look(dark)) => {
                paint_title_bar(handle, dark);
                show_window(&window, &mut largest, closing);
            }
            Event::UserEvent(Tell::Show) => show_window(&window, &mut largest, closing),
            Event::UserEvent(Tell::Front(place)) if !closing => {
                if window.is_minimized() {
                    window.set_minimized(false);
                }
                show_window(&window, &mut largest, closing);
                window.set_focus();
                if let Some(place) = place {
                    app.look_at(place);
                }
            }
            Event::UserEvent(Tell::Close) | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } if !closing => {
                if let Some(frame) = &frame {
                    Frame::of(handle).save(frame);
                }
                window.set_visible(false);
                app.close();
            }
            _ => {}
        }
    });
}

/// `largest` is whether it filled the screen the last time.
fn show_window(window: &Window, largest: &mut bool, closing: bool) {
    if !closing {
        if std::mem::take(largest) {
            window.set_maximized(true);
        }
        window.set_visible(true);
    }
}

/// Where the window was when it was closed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
struct Frame {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    largest: bool,
}

impl Frame {
    fn load(file: &Path) -> Option<Frame> {
        serde_json::from_slice(&guard::read(file, 4 << 10)?).ok()
    }

    fn save(&self, file: &Path) {
        let text = serde_json::to_vec(self).unwrap_or_default();
        let _ = guard::as_user(|| guard::write(file, &text));
    }

    /// Its ordinary place, also while it fills the screen or is minimised.
    fn of(window: isize) -> Frame {
        let mut now: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        now.length = size_of::<WINDOWPLACEMENT>() as u32;
        unsafe { GetWindowPlacement(window as _, &mut now) };
        let RECT { left, top, right, bottom } = now.rcNormalPosition;
        let minimised = now.showCmd == SW_SHOWMINIMIZED as u32;
        let largest = now.showCmd == SW_SHOWMAXIMIZED as u32 || (minimised && now.flags & WPF_RESTORETOMAXIMIZED != 0);
        Frame { left, top, right, bottom, largest }
    }

    /// Puts a window that isn't shown yet back there. Windows moves it to where
    /// it can be seen if that screen is gone. Says whether it filled the screen.
    fn restore(self, window: isize) -> bool {
        let Frame { left, top, right, bottom, largest } = self;
        let sizes = [right.saturating_sub(left), bottom.saturating_sub(top)];
        if sizes.iter().any(|size| !(200..=20_000).contains(size)) {
            return false;
        }
        let mut place: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        place.length = size_of::<WINDOWPLACEMENT>() as u32;
        place.showCmd = SW_HIDE as u32;
        place.rcNormalPosition = RECT { left, top, right, bottom };
        // Arriving on a screen with another scale changes its size once.
        for _ in 0..2 {
            unsafe { SetWindowPlacement(window as _, &place) };
        }
        largest
    }
}

/// Colours the title bar to match the page. Windows 10 ignores this.
fn paint_title_bar(window: isize, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let colour: u32 = if dark { 0x0029_231D } else { 0x00E4_DFDA };
    let dark = dark as u32;
    unsafe {
        for (what, value) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, &dark), (DWMWA_CAPTION_COLOR, &colour)] {
            DwmSetWindowAttribute(window as _, what as u32, value as *const u32 as _, 4);
        }
    }
}

/// For when there is no page to say it on.
pub fn complain(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Stowaway")
        .set_description(text)
        .show();
}
