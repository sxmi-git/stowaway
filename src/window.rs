//! The window: where it is, what Windows tells it, and when it closes. What is
//! in it is up to `page`.

use crate::app::App;
use crate::page::{Page, Told, Windows};
use crate::scan::wide;
use crate::settings::Settings;
use crate::ui::colour::{Colour, Slate};
use crate::ui::gfx::Gfx;
use crate::ui::{Key, Mods, Pointer, Ui};
use crate::{guard, notice, once, startup, taskbar};
use raw_window_handle as rwh;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC, RDW_ERASE, RDW_ERASENOW, RDW_INVALIDATE, RedrawWindow, ScreenToClient, ValidateRect};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{
    APPCOMMAND_BROWSER_BACKWARD, GC_PAN, GC_PAN_WITH_GUTTER, GC_PAN_WITH_INERTIA, GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY, GC_PAN_WITH_SINGLE_FINGER_VERTICALLY,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::Ime::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::Touch::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// How large it is the first time, and how small it can be made, without its
/// frame.
const SIZE: (f32, f32) = (1200.0, 790.0);
const LEAST: (f32, f32) = (820.0, 560.0);

/// Somebody has left word.
const TOLD: u32 = WM_APP + 1;
/// Something happened to the icon of a notification.
const NOTICED: u32 = WM_APP + 2;
/// Keeps things moving while Windows moves or resizes the window.
const TIMER: usize = 1;
/// For a window that is open for days: asks for news, which GitHub gets to hear
/// at most once a day.
const NEWS: usize = 2;
const HOUR: u32 = 3_600_000;

/// What the rest of the program has to say to the window.
pub enum Tell {
    Page(String),
    /// A map, which is too much to put in words first.
    Map(Box<Told>),
    /// Brings the window to the front, for a folder or drive if there is one.
    Front(Option<String>),
    /// The same, to install a newer version.
    Update,
    /// There is a newer version, which nobody has heard about.
    Newer(String),
    /// Closes the window, the way its own button does.
    Close,
}

/// Reaches the window from anywhere.
#[derive(Clone)]
pub struct Line {
    to: Sender<Tell>,
    window: isize,
}

impl Line {
    /// Says whether there is still somebody to hear it.
    pub fn send(&self, what: Tell) -> bool {
        self.to.send(what).is_ok() && unsafe { PostMessageW(self.window as HWND, TOLD, 0, 0) } != 0
    }
}

/// Lets the folder box belong to the main window.
struct Parent(isize);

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

struct View {
    window: HWND,
    app: Arc<App>,
    page: Page,
    told: Receiver<Tell>,
    /// Where its place is kept.
    frame: Option<PathBuf>,
    began: Instant,
    /// In pixels.
    size: (u32, u32),
    scale: f32,
    /// What the title bar was painted for.
    /// The colours that the title bar was painted for.
    bar: Option<(bool, bool)>,
    /// Whether it filled the screen the last time.
    largest: bool,
    shown: bool,
    /// Whether anybody could see the last picture.
    seen: bool,
    /// The last press, to count those that belong together.
    last: (i32, i32, i32, u32),
    /// Whether the last key meant something, so that it isn't typed as well.
    ate: bool,
    /// The first half of a letter that comes in two.
    half: Option<u16>,
    /// Whether what is typed goes to a field.
    typing: bool,
    /// Where a finger was that moves the page.
    finger: i32,
    noticed: bool,
    taskbar: taskbar::Watch,
    /// What makes Windows call back here, so it has to wait until this is done.
    then: Vec<Box<dyn FnOnce(HWND)>>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

/// Does something with the window, unless something else is being done with it.
fn with<T>(what: impl FnOnce(&mut View) -> T) -> Option<T> {
    let (done, window, then) = VIEW.with(|view| {
        let mut view = view.try_borrow_mut().ok()?;
        let view = view.as_mut()?;
        let done = what(view);
        Some((done, view.window, std::mem::take(&mut view.then)))
    })?;
    then.into_iter().for_each(|then| then(window));
    Some(done)
}

/// What the window was opened for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Nothing,
    /// A folder or drive to look through right away.
    Place(String),
    Update,
}

/// Opens it and stays until it is closed. `door` is where a second copy of the
/// program leaves word.
pub fn open(data: Option<PathBuf>, settings: Settings, wanted: Wanted, door: Option<File>) {
    let window = unsafe { make() };
    if window.is_null() {
        return complain("Windows did not open a window for Stowaway. Try again.");
    }
    let frame = data.as_ref().map(|data| data.join("window.json"));
    let largest = frame.as_deref().and_then(Frame::load).is_some_and(|frame| frame.restore(window));

    let scale = scale_of(window);
    let size = size_of_inside(window);
    let ui = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).and_then(|gfx| Ui::new(Some(gfx), scale, inside(size, scale)));
    let ui = match ui {
        Ok(ui) => ui,
        Err(e) => return complain(&format!("Stowaway couldn't draw its window. Installing the newest driver of your graphics card can help.\n\n{e}")),
    };

    let (to, told) = channel();
    let line = Line { to, window: window as isize };
    let first = if let Wanted::Place(place) = &wanted { Some(place.clone()) } else { None };
    let app = Arc::new(App::new(line.clone(), window as isize, &settings, first.clone(), data));
    let ears = app.clone();
    let mut page = Page::new(ui, settings, look_at_windows(), first.is_some(), move |ask| ears.handle(ask));
    if wanted == Wanted::Update {
        page.update_now();
    }

    if let Some(door) = door {
        let app = app.clone();
        std::thread::spawn(move || {
            once::listen(door, |word| {
                let what = match word {
                    once::CLOSE => Tell::Close,
                    startup::UPDATE => Tell::Update,
                    _ => Tell::Front(startup::place(word)),
                };
                !app.closing() && line.send(what)
            })
        });
    }

    let view = View {
        window,
        app,
        page,
        told,
        frame,
        began: Instant::now(),
        size,
        scale,
        bar: None,
        largest,
        shown: false,
        seen: true,
        last: (0, 0, 0, 0),
        ate: false,
        half: None,
        typing: true,
        finger: 0,
        noticed: false,
        taskbar: Default::default(),
        then: vec![],
    };
    VIEW.set(Some(view));
    unsafe {
        DragAcceptFiles(window, 1);
        SetTimer(window, NEWS, HOUR, None);
        stay();
    }
}

unsafe fn make() -> HWND {
    unsafe {
        let name = wide("Stowaway");
        let me = GetModuleHandleW(null());
        let icon = |wide, high| LoadImageW(me, 1 as _, IMAGE_ICON, GetSystemMetrics(wide), GetSystemMetrics(high), 0) as HICON;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(hear),
            hInstance: me,
            hIcon: icon(SM_CXICON, SM_CYICON),
            hIconSm: icon(SM_CXSMICON, SM_CYSMICON),
            lpszClassName: name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&class);
        let (w, h) = around(SIZE, GetDpiForSystem());
        CreateWindowExW(0, name.as_ptr(), name.as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, w, h, null_mut(), null_mut(), me, null())
    }
}

/// Passes on what happens, and draws whenever something moves. In between it
/// waits, and takes no time at all.
unsafe fn stay() {
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        loop {
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    return;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let (due, ready) = with(|view| (view.due(), view.page.ui.gfx.as_ref().and_then(Gfx::ready))).unwrap_or_default();
            let (wait, ready) = match due {
                None => (INFINITE, None),
                Some(ms) if ms > 0.0 => (ms.ceil() as u32, None),
                // Not before the screen can show it.
                Some(_) => (100, ready.map(|ready| ready.0)),
            };
            let (many, list) = (ready.is_some() as u32, ready.as_ref().map_or(null(), |ready| ready as *const _));
            let woken = MsgWaitForMultipleObjectsEx(many, list, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if woken == WAIT_FAILED {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if woken != WAIT_OBJECT_0 + many {
                with(View::draw);
            }
        }
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match with(|view| view.hear(message, w, l)).flatten() {
        Some(done) => done,
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// The two halves of what comes with a message, for places on the screen.
fn halves(l: LPARAM) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

impl View {
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64() * 1000.0
    }

    /// How long until the next picture is needed.
    fn due(&self) -> Option<f64> {
        if self.shown && unsafe { IsIconic(self.window) != 0 || IsWindowVisible(self.window) == 0 } {
            return None;
        }
        if self.page.ui.gfx.is_none() {
            return Some(500.0);
        }
        self.page.ui.next().map(|ms| if self.seen { ms } else { ms.max(200.0) })
    }

    fn draw(&mut self) {
        if self.shown && unsafe { IsIconic(self.window) } != 0 {
            return;
        }
        let (size, scale) = (size_of_inside(self.window), scale_of(self.window));
        if self.page.ui.gfx.is_none() {
            // The graphics card was changed, or its driver started again.
            self.page.ui.gfx = Gfx::for_window(windows::Win32::Foundation::HWND(self.window), size, scale).ok();
            self.page.ui.see_through(self.page.ui.is_see_through());
        }
        if (size, scale) != (self.size, self.scale) && size.0 > 0 && size.1 > 0 {
            (self.size, self.scale) = (size, scale);
            if self.page.ui.gfx.as_mut().is_some_and(|gfx| gfx.resize(size, scale).is_err()) {
                self.page.ui.gfx = None;
            }
            self.page.resized(inside(size, scale), scale);
        }
        match self.page.frame(self.now()) {
            Ok(seen) => self.seen = seen,
            Err(_) => self.page.ui.gfx = None,
        }
        self.after_drawing();
    }

    fn after_drawing(&mut self) {
        let c = self.page.ui.c;
        if self.bar.replace((c.dark, c.glass)) != Some((c.dark, c.glass)) {
            let through = paint_title_bar(self.window, &c);
            self.page.ui.see_through(through);
            // What lies under the picture has to be in the new colour too.
            self.later(|window| unsafe {
                RedrawWindow(window, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW);
            });
        }
        let caret = self.page.ui.caret();
        if self.typing != caret.is_some() {
            self.typing = caret.is_some();
            // Without a field, letters are not for writing Japanese with.
            unsafe { ImmAssociateContextEx(self.window, null_mut(), if self.typing { IACE_DEFAULT } else { 0 }) };
        }
        if !self.shown && (self.page.is_filled() || self.now() > 500.0) {
            self.show();
        }
    }

    fn later(&mut self, what: impl FnOnce(HWND) + 'static) {
        self.then.push(Box::new(what));
    }

    fn show(&mut self) {
        if !std::mem::replace(&mut self.shown, true) {
            let how = if std::mem::take(&mut self.largest) { SW_SHOWMAXIMIZED } else { SW_SHOW };
            self.later(move |window| unsafe {
                ShowWindow(window, how);
            });
        }
    }

    fn come_forward(&mut self) {
        self.show();
        self.later(|window| unsafe {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        });
    }

    fn update_now(&mut self) {
        self.come_forward();
        self.page.update_now();
    }

    fn close(&mut self) {
        if self.app.closing() {
            return;
        }
        self.keep_place();
        self.forget_notice();
        self.later(|window| unsafe {
            ShowWindow(window, SW_HIDE);
        });
        self.app.close();
    }

    fn keep_place(&self) {
        if let Some(frame) = self.frame.as_ref().filter(|_| self.shown) {
            Frame::of(self.window).save(frame);
        }
    }

    fn told(&mut self) {
        while let Ok(what) = self.told.try_recv() {
            match what {
                Tell::Page(text) => match serde_json::from_str::<Told>(&text) {
                    Ok(told) => self.page.hear(told),
                    Err(e) => debug_assert!(false, "{e}: {text}"),
                },
                Tell::Map(told) => self.page.hear(*told),
                Tell::Close => self.close(),
                _ if self.app.closing() => {}
                Tell::Front(place) => {
                    self.come_forward();
                    if let Some(place) = place {
                        self.app.look_at(place);
                    }
                }
                Tell::Update => self.update_now(),
                // Whoever is looking at the window sees it there.
                Tell::Newer(version) if unsafe { GetForegroundWindow() } != self.window => {
                    self.noticed = notice::show(self.window, NOTICED, &format!("Stowaway {version} is out"), self.noticed);
                    notice::say_update(self.window, &version);
                }
                Tell::Newer(_) => {}
            }
        }
        let sign = self.taskbar.see(self.page.far(), self.now());
        if sign != taskbar::Sign::Leave {
            self.later(move |window| taskbar::mark(window as isize, sign));
        }
    }

    /// Folders or drives were let go of over the window. One is enough.
    fn dropped(&mut self, what: HDROP) {
        let mut path = [0u16; 32 << 10];
        let long = unsafe { DragQueryFileW(what, 0, path.as_mut_ptr(), path.len() as u32) } as usize;
        unsafe { DragFinish(what) };
        let path = String::from_utf16_lossy(&path[..long]);
        self.come_forward();
        match startup::place(&path) {
            Some(place) => self.app.look_at(place),
            None => self.page.say("Only a folder or drive on this PC can be looked through."),
        }
    }

    /// The icon is only there for as long as the notification.
    fn forget_notice(&mut self) {
        if std::mem::take(&mut self.noticed) {
            notice::hide(self.window);
        }
    }

    /// Where something is on the page.
    fn at(&self, (x, y): (i32, i32)) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    fn from_screen(&self, l: LPARAM) -> (f32, f32) {
        let (x, y) = halves(l);
        let mut at = POINT { x, y };
        unsafe { ScreenToClient(self.window, &mut at) };
        self.at((at.x, at.y))
    }

    /// How many presses belong together with this one.
    fn count(&mut self, (x, y): (i32, i32)) -> u32 {
        let (was_x, was_y, when, clicks) = self.last;
        let now = unsafe { GetMessageTime() };
        let near = |a: i32, b: i32, room| (a - b).abs() <= unsafe { GetSystemMetrics(room) } / 2;
        let soon = now.wrapping_sub(when) as u32 <= unsafe { GetDoubleClickTime() };
        let clicks = if clicks > 0 && soon && near(x, was_x, SM_CXDOUBLECLK) && near(y, was_y, SM_CYDOUBLECLK) { clicks + 1 } else { 1 };
        self.last = (x, y, now, clicks);
        clicks
    }

    fn set_pointer(&self) {
        let name = match self.page.ui.pointer {
            Pointer::Arrow => IDC_ARROW,
            Pointer::Hand => IDC_HAND,
            Pointer::Text => IDC_IBEAM,
            Pointer::Down => IDC_SIZENS,
            Pointer::Across => IDC_SIZEWE,
        };
        unsafe { SetCursor(LoadCursorW(null_mut(), name)) };
    }

    /// What to answer, or nothing to let Windows do what it always does.
    fn hear(&mut self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            TOLD => self.told(),
            NOTICED => match l as u32 & 0xFFFF {
                NIN_BALLOONUSERCLICK => {
                    self.forget_notice();
                    self.update_now();
                }
                WM_LBUTTONUP | NIN_SELECT | WM_CONTEXTMENU => self.come_forward(),
                // It stays in the list of notifications, for somebody who was
                // away. There it works only as long as the icon exists.
                _ => {}
            },
            WM_DROPFILES => self.dropped(w as HDROP),
            WM_TIMER if w == NEWS => self.page.ask_for_news(),
            WM_CLOSE => self.close(),
            // Windows is shutting down and doesn't wait for more.
            WM_ENDSESSION if w != 0 => self.keep_place(),

            // ---- What it looks like
            // What is seen of a window that is made larger, until it is drawn.
            WM_ERASEBKGND => unsafe {
                let mut all: RECT = std::mem::zeroed();
                GetClientRect(self.window, &mut all);
                // Black is what Windows puts its glass in place of.
                let colour = if self.page.ui.is_see_through() { 0 } else { number_of(self.page.ui.c.ground) };
                let brush = CreateSolidBrush(colour);
                FillRect(w as HDC, &all, brush);
                DeleteObject(brush);
                return Some(1);
            },
            WM_PAINT => {
                unsafe { ValidateRect(self.window, null()) };
                if self.shown {
                    self.page.ui.stale();
                    self.draw_in_time();
                }
            }
            WM_SIZE if self.shown && w != SIZE_MINIMIZED as usize => self.draw_in_time(),
            WM_ENTERSIZEMOVE => unsafe {
                SetTimer(self.window, TIMER, 10, None);
            },
            WM_EXITSIZEMOVE => unsafe {
                KillTimer(self.window, TIMER);
            },
            WM_TIMER if w == TIMER => {
                if self.due().is_some_and(|ms| ms <= 10.0) {
                    self.draw_in_time();
                }
            }
            WM_GETMINMAXINFO => {
                let (w, h) = unsafe { around(LEAST, GetDpiForWindow(self.window)) };
                // Windows gives the address of its own.
                unsafe { (*(l as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: w, y: h } };
            }
            WM_DPICHANGED => {
                let r = unsafe { *(l as *const RECT) };
                self.later(move |window| unsafe {
                    SetWindowPos(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                });
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.page.windows(look_at_windows());
                return None;
            }

            // ---- The pointer
            WM_SETCURSOR if l as u32 & 0xFFFF == HTCLIENT => {
                self.set_pointer();
                return Some(1);
            }
            WM_MOUSEMOVE => {
                let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.window, dwHoverTime: 0 };
                unsafe { TrackMouseEvent(&mut leave) };
                self.page.pointer_moves(Some(self.at(halves(l))));
                self.set_pointer();
            }
            WM_MOUSELEAVE => self.page.pointer_moves(None),
            WM_LBUTTONDOWN => {
                let clicks = self.count(halves(l));
                unsafe { SetCapture(self.window) };
                self.page.pointer_down(self.at(halves(l)), mods(), clicks);
            }
            WM_LBUTTONUP => {
                unsafe { ReleaseCapture() };
                self.page.pointer_up(self.at(halves(l)));
            }
            // Something else took the pointer in the middle of a press.
            WM_CAPTURECHANGED => self.page.let_go(),
            WM_RBUTTONUP => self.page.pointer_menu(self.at(halves(l))),
            // Windows makes this out of the back button of a mouse, and out of the
            // same key on a keyboard.
            WM_APPCOMMAND if (l >> 16) as u32 & 0xFFF == APPCOMMAND_BROWSER_BACKWARD => {
                self.page.back();
                return Some(1);
            }
            WM_MOUSEWHEEL => {
                let mut lines = 3;
                unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, &raw mut lines as _, 0) };
                // The same distance as in a browser.
                let far = if lines == u32::MAX { self.page.ui.size.1 * 0.85 } else { lines as f32 * 100.0 / 3.0 };
                let turned = (w >> 16) as i16 as f32 / WHEEL_DELTA as f32;
                self.page.wheel(self.from_screen(l), -turned * far);
            }
            WM_GESTURENOTIFY => {
                let how = GC_PAN | GC_PAN_WITH_SINGLE_FINGER_VERTICALLY | GC_PAN_WITH_INERTIA;
                let pan = GESTURECONFIG { dwID: GID_PAN, dwWant: how, dwBlock: GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY | GC_PAN_WITH_GUTTER };
                unsafe { SetGestureConfig(self.window, 0, 1, &pan, size_of::<GESTURECONFIG>() as u32) };
                return None;
            }
            WM_GESTURE => {
                let mut what = GESTUREINFO { cbSize: size_of::<GESTUREINFO>() as u32, ..unsafe { std::mem::zeroed() } };
                if unsafe { GetGestureInfo(l as _, &mut what) } == 0 || what.dwID != GID_PAN {
                    return None;
                }
                unsafe { CloseGestureInfoHandle(l as _) };
                let mut at = POINT { x: what.ptsLocation.x as i32, y: what.ptsLocation.y as i32 };
                unsafe { ScreenToClient(self.window, &mut at) };
                if what.dwFlags & GF_BEGIN == 0 {
                    self.page.wheel(self.at((at.x, at.y)), (self.finger - at.y) as f32 / self.scale);
                }
                self.finger = at.y;
            }

            // ---- The keyboard
            WM_SETFOCUS => {
                self.page.woke(true);
                // The page says it too.
                self.forget_notice();
            }
            WM_KILLFOCUS => self.page.woke(false),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.ate = key_of(w as u16).is_some_and(|key| self.page.key(key, mods()));
                if !self.ate {
                    return None;
                }
            }
            WM_CHAR => {
                if !std::mem::take(&mut self.ate) {
                    self.typed(w as u16);
                }
            }
            // Alt by itself would wait for a menu that isn't there. With Space
            // it opens the one of the window.
            WM_SYSCOMMAND if w & 0xFFF0 == SC_KEYMENU as usize && l != b' ' as LPARAM => {}
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                if let Some(r) = self.page.ui.caret() {
                    let at = POINT { x: (r.x * self.scale) as i32, y: (r.y * self.scale) as i32 };
                    let place = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, rcArea: unsafe { std::mem::zeroed() } };
                    unsafe {
                        let ime = ImmGetContext(self.window);
                        ImmSetCompositionWindow(ime, &place);
                        ImmReleaseContext(self.window, ime);
                    }
                }
                return None;
            }
            _ => return None,
        }
        Some(0)
    }

    /// While Windows moves or resizes the window it doesn't come back to
    /// `stay`, so this waits for the screen itself.
    fn draw_in_time(&mut self) {
        if let Some(ready) = self.page.ui.gfx.as_ref().and_then(Gfx::ready) {
            unsafe { WaitForSingleObject(ready.0, 50) };
        }
        self.draw();
    }

    fn typed(&mut self, letter: u16) {
        if (0xD800..0xDC00).contains(&letter) {
            self.half = Some(letter);
            return;
        }
        let text: String = char::decode_utf16(self.half.take().into_iter().chain([letter])).filter_map(Result::ok).filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            self.page.typed(&text);
        }
    }
}

fn mods() -> Mods {
    let held = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
    let alt = held(VK_MENU);
    // Both together is how Windows passes on AltGr, which is for typing letters.
    Mods { ctrl: held(VK_CONTROL) && !alt, shift: held(VK_SHIFT), alt }
}

fn key_of(code: u16) -> Option<Key> {
    Some(match code {
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        VK_TAB => Key::Tab,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_INSERT => Key::Insert,
        VK_APPS => Key::Menu,
        VK_F1..=VK_F24 => Key::F((code - VK_F1 + 1) as u8),
        VK_A..=VK_Z => Key::Letter(code as u8 as char),
        _ => return None,
    })
}

fn scale_of(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

/// In pixels, without the frame.
fn size_of_inside(window: HWND) -> (u32, u32) {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(window, &mut r) };
    (r.right.max(0) as u32, r.bottom.max(0) as u32)
}

fn inside(size: (u32, u32), scale: f32) -> (f32, f32) {
    (size.0 as f32 / scale, size.1 as f32 / scale)
}

/// How large a window is with its frame, in pixels.
unsafe fn around((w, h): (f32, f32), dpi: u32) -> (i32, i32) {
    let scale = dpi.max(96) as f32 / 96.0;
    let mut r = RECT { left: 0, top: 0, right: (w * scale) as i32, bottom: (h * scale) as i32 };
    unsafe { AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, 0, dpi.max(96)) };
    (r.right - r.left, r.bottom - r.top)
}

/// Which colours Windows has, and whether it likes things to move.
fn look_at_windows() -> Windows {
    let themes = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let mut moves: i32 = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &raw mut moves as _, 0) };
    Windows { dark: startup::read_number(themes, "AppsUseLightTheme") == Some(0), still: moves == 0 }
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
        serde_json::from_slice(&guard::read(file, 4 << 10).ok()?).ok()
    }

    fn save(&self, file: &Path) {
        let text = serde_json::to_vec(self).unwrap_or_default();
        let _ = guard::as_user(|| guard::write(file, &text));
    }

    /// Its ordinary place, also while it fills the screen or is minimised.
    fn of(window: HWND) -> Frame {
        let mut now: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        now.length = size_of::<WINDOWPLACEMENT>() as u32;
        unsafe { GetWindowPlacement(window, &mut now) };
        let RECT { left, top, right, bottom } = now.rcNormalPosition;
        let minimised = now.showCmd == SW_SHOWMINIMIZED as u32;
        let largest = now.showCmd == SW_SHOWMAXIMIZED as u32 || (minimised && now.flags & WPF_RESTORETOMAXIMIZED != 0);
        Frame { left, top, right, bottom, largest }
    }

    /// Puts a window that isn't shown yet back there. Windows moves it to where
    /// it can be seen if that screen is gone. Says whether it filled the screen.
    fn restore(self, window: HWND) -> bool {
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
            unsafe { SetWindowPlacement(window, &place) };
        }
        largest
    }
}

/// The way Windows writes down a colour.
fn number_of(c: Colour) -> u32 {
    let [r, g, b] = [c.r, c.g, c.b].map(|part| (part * 255.0).round() as u32);
    r | g << 8 | b << 16
}

/// Makes the title bar match the page, and asks Windows to blur what is behind
/// the window if the page is made of glass. Says whether it does: that began
/// with Windows 11, and Windows 10 ignores the colours too.
fn paint_title_bar(window: HWND, c: &Slate) -> bool {
    use windows_sys::Win32::Graphics::Dwm::*;
    use windows_sys::Win32::UI::Controls::MARGINS;
    let set = |what: i32, to: u32| unsafe { DwmSetWindowAttribute(window, what as u32, &raw const to as _, 4) >= 0 };
    let blurs = set(DWMWA_SYSTEMBACKDROP_TYPE, if c.glass { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE } as u32);
    let edge = if c.glass && blurs { -1 } else { 0 };
    let all = MARGINS { cxLeftWidth: edge, cxRightWidth: edge, cyTopHeight: edge, cyBottomHeight: edge };
    let through = unsafe { DwmExtendFrameIntoClientArea(window, &all) } >= 0 && edge < 0;
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, c.dark as u32);
    set(DWMWA_CAPTION_COLOR, if through { DWMWA_COLOR_DEFAULT } else { number_of(c.ground) });
    through
}

pub fn pick_folder(window: isize, title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).set_parent(&Parent(window)).pick_folder()
}

/// Asks where to put a table for a spreadsheet.
pub fn pick_table(window: isize, title: &str, name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).set_parent(&Parent(window)).set_file_name(name).add_filter("Table (CSV)", &["csv"]).save_file()
}

/// Whether this is the window that is being used.
pub fn in_front(window: isize) -> bool {
    unsafe { GetForegroundWindow() as isize == window }
}

/// For when there is no page to say it on.
pub fn complain(text: &str) {
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Stowaway").set_description(text).show();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Colour as Colours, Finish, Look};

    #[test]
    fn places_on_the_screen_can_be_left_of_the_first() {
        assert_eq!(halves(0x0010_0020), (32, 16));
        assert_eq!(halves(0xFFFF_FFFE), (-2, -1));
    }

    fn spare() -> Page {
        Page::new(Ui::new(None, 1.0, (820.0, 560.0)).unwrap(), Settings::default(), Windows::default(), false, |_| {})
    }

    /// Everything that belongs to a window, which has been shown already.
    fn view_of(window: HWND, page: Page) -> View {
        let (size, scale) = (size_of_inside(window), scale_of(window));
        let (to, told) = channel();
        let app = Arc::new(App::new(Line { to, window: window as isize }, window as isize, &Settings::default(), None, None));
        View {
            window, app, page, told, frame: None, began: Instant::now(), size, scale, bar: None, largest: false, shown: true, seen: true,
            last: (0, 0, 0, 0), ate: false, half: None, typing: true, finger: 0, noticed: false, taskbar: Default::default(), then: vec![],
        }
    }

    /// Draws with the graphics card, for a window that is never shown:
    /// cargo test --release the_real_way -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_real_way() {
        use crate::page::demo::Stage;
        let start = Instant::now();
        let window = unsafe { make() };
        let (size, scale) = (size_of_inside(window), scale_of(window));
        println!("a window of {size:?} at {scale}: {:.1?}", start.elapsed());
        let gfx = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).unwrap();
        println!("the graphics card: {:.1?}", start.elapsed());
        let mut s = Stage::on(Settings::default(), Ui::new(Some(gfx), scale, inside(size, scale)).unwrap(), 1_790_000_000);
        s.step(1.0);
        println!("the first picture: {:.1?}", start.elapsed());
        for size in [(1700, 1100), (820, 560), (1200, 790)] {
            s.page.ui.gfx.as_mut().unwrap().resize(size, 1.5).unwrap();
            s.page.resized(inside(size, 1.5), 1.5);
            s.run(50.0);
        }
        assert!(s.page.ui.gfx.is_some());
        unsafe { DestroyWindow(window) };
    }

    /// Whether the picture really arrives, and as often as the screen is drawn.
    /// Windows draws this window too, but shows it to nobody:
    /// STOWAWAY_PICTURES=folder cargo test --release arrives_on_the_screen -- --ignored --nocapture
    #[test]
    #[ignore]
    fn a_picture_arrives_on_the_screen() {
        use crate::page::demo::{Stage, png};
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        use windows_sys::Win32::Graphics::Gdi::*;
        use windows_sys::Win32::Storage::Xps::PrintWindow;
        let window = unsafe { make() };
        unsafe {
            let on = 1u32;
            assert!(DwmSetWindowAttribute(window, DWMWA_CLOAK as u32, &raw const on as _, 4) >= 0);
            SetWindowLongPtrW(window, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
            ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        let (size, scale) = (size_of_inside(window), scale_of(window));
        let gfx = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).unwrap();
        let mut s = Stage::on(Settings::default(), Ui::new(Some(gfx), scale, inside(size, scale)).unwrap(), 1_790_000_000);
        s.run(500.0);
        s.press("Windows (C:)");
        let (mut times, mut drawing, mut last) = (vec![], vec![], Instant::now());
        for _ in 0..900 {
            let ready = s.page.ui.gfx.as_ref().and_then(Gfx::ready).unwrap();
            assert_eq!(unsafe { WaitForSingleObject(ready.0, 500) }, WAIT_OBJECT_0, "the screen never came");
            let passed = last.elapsed().as_secs_f64() * 1000.0;
            last = Instant::now();
            times.push(passed);
            s.page.ui.stale();
            s.step(passed);
            drawing.push(last.elapsed().as_secs_f64() * 1000.0);
        }
        for (what, mut all) in [("from one to the next", times), ("drawing", drawing)] {
            all.drain(..20);
            all.sort_by(f64::total_cmp);
            let at = |part: f64| all[((all.len() - 1) as f64 * part) as usize];
            println!("{what}: half within {:.2} ms, 19 of 20 within {:.2}, all within {:.2}", at(0.5), at(0.95), at(1.0));
        }
        let (w, h) = (size.0 as i32, size.1 as i32);
        let look_at_it = |name: &str| unsafe {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let screen = GetDC(null_mut());
            let (dc, map) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, h));
            let was = SelectObject(dc, map);
            // Only what is inside its frame, and everything Windows has of it.
            assert!(PrintWindow(window, dc, 3) != 0);
            SelectObject(dc, was);
            let mut how: BITMAPINFO = std::mem::zeroed();
            how.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            GetDIBits(dc, map, 0, h as u32, pixels.as_mut_ptr() as _, &mut how, DIB_RGB_COLORS);
            DeleteObject(map);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            if let Ok(folder) = std::env::var("STOWAWAY_PICTURES") {
                std::fs::write(PathBuf::from(folder).join(name), png(size.0, size.1, &pixels)).unwrap();
            }
            [0, 1, 2].map(|part| pixels[pixels.len() - 4 * 4 + part])
        };
        let corner = look_at_it("window.png");
        let ground = s.page.ui.c.ground;
        let wanted = [ground.b, ground.g, ground.r].map(|part| (part * 255.0).round() as i32);
        assert!(corner.iter().zip(wanted).all(|(is, should)| (*is as i32 - should).abs() <= 1), "{corner:?} instead of {wanted:?}");
        drop(s);
        // Then it is made of glass. Windows 10 has none.
        for colour in [Colours::Dark, Colours::Light] {
            let gfx = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).unwrap();
            let settings = Settings { colour, finish: Finish::Frosted, ..Settings::default() };
            let mut s = Stage::on(settings, Ui::new(Some(gfx), scale, inside(size, scale)).unwrap(), 1_790_000_000);
            s.run(500.0);
            s.press("Windows (C:)");
            s.run(2800.0);
            VIEW.set(Some(view_of(window, std::mem::replace(&mut s.page, spare()))));
            for _ in 0..3 {
                with(View::draw).unwrap();
            }
            let (dark, through) = with(|view| (view.page.ui.c.dark, view.page.ui.is_see_through())).unwrap();
            let corner = look_at_it(if dark { "window-glass-dark.png" } else { "window-glass-light.png" });
            println!("dark {dark}, see-through {through}: {corner:?}");
            assert!(corner.iter().all(|part| if dark { *part < 100 } else { *part > 150 }), "{corner:?}");
            VIEW.set(None);
        }
        // The graphics card can go away, and everything is made again then.
        for _ in 0..3 {
            let mut gfx = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).unwrap();
            for size in [size, (300, 200), (2000, 1200)] {
                gfx.resize(size, scale).unwrap();
                gfx.begin(ground);
                assert!(!gfx.end().unwrap(), "nobody can see it");
            }
        }
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn whatever_happens_the_window_goes_on() {
        anything_happens(1);
    }

    #[test]
    fn whatever_happens_a_window_of_glass_goes_on() {
        anything_happens(2);
    }

    /// Everything a person can do, in any order, to a window that is never shown
    /// and a PC that isn't there. A round of its own, and a longer one, with
    /// STOWAWAY_ROUND=5 cargo test whatever_happens
    fn anything_happens(usual: u64) {
        use crate::page::demo::Stage;
        let window = unsafe { make() };
        let (size, scale) = (size_of_inside(window), scale_of(window));
        let gfx = Gfx::for_window(windows::Win32::Foundation::HWND(window), size, scale).unwrap();
        let round = std::env::var("STOWAWAY_ROUND").ok().and_then(|n| n.parse::<u64>().ok());
        let look = if round.unwrap_or(usual) % 2 == 0 { Look::Tree } else { Look::Explained };
        let finish = if usual == 2 { Finish::Frosted } else { Finish::Slate };
        let mut s = Stage::on(Settings { look, finish, ..Settings::default() }, Ui::new(Some(gfx), scale, inside(size, scale)).unwrap(), 1_790_000_000);
        s.run(300.0);
        // The window has the page, and gives it to the made-up PC for a moment.
        VIEW.set(Some(view_of(window, std::mem::replace(&mut s.page, spare()))));
        let mut turn = |ms: f64| {
            with(|view| std::mem::swap(&mut view.page, &mut s.page)).unwrap();
            s.step(ms);
            let at = |words: &str| s.page.ui.find_text(words).map(|r| r.middle());
            let found = (at("Windows (C:)"), at("Search"), s.page.ui.size);
            with(|view| std::mem::swap(&mut view.page, &mut s.page)).unwrap();
            found
        };
        let send = |message: u32, w: usize, l: isize| unsafe {
            SendMessageW(window, message, w, l);
        };
        let place = |(x, y): (f32, f32)| (((y * scale) as isize) << 16) | (x * scale) as isize;
        let press = |at: (f32, f32)| {
            send(WM_MOUSEMOVE, 0, place(at));
            send(WM_LBUTTONDOWN, 1, place(at));
            send(WM_LBUTTONUP, 0, place(at));
        };

        let scanned = || with(|view| view.page.ui.find_text("Scan again").is_some());
        let mut scan = || {
            press(turn(16.0).0.expect("no drive to press"));
            for _ in 0..90 {
                turn(40.0);
            }
        };
        scan();
        assert_eq!(scanned(), Some(true), "the press didn't arrive");
        // What a mouse sends. The rest is up to Windows.
        send(WM_XBUTTONUP, (XBUTTON1 as usize) << 16, place((600.0, 400.0)));
        scan();
        assert_eq!(scanned(), Some(true), "it didn't go back to the drives");
        press(turn(16.0).1.unwrap());
        for _ in 0..20 {
            turn(40.0);
        }
        "caf\u{e9} \u{1f5d1}".encode_utf16().for_each(|c| send(WM_CHAR, c as usize, 0));
        turn(40.0);
        assert_eq!(with(|view| view.page.ui.caret().is_some()), Some(true), "it can't be typed in");

        let mut dice = round.unwrap_or(usual);
        let mut any = |n: usize| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) as usize % n
        };
        for i in 0..if round.is_some() { 6000 } else { 250 } {
            let at = place((any(1300) as f32, any(850) as f32));
            match any(24) {
                0..=5 => send(WM_MOUSEMOVE, 0, at),
                6..=9 => press((any(1200) as f32, any(790) as f32)),
                10 => send(WM_LBUTTONDOWN, 1, at),
                11 => send(WM_LBUTTONUP, 0, at),
                12 => send(WM_RBUTTONUP, 0, at),
                13 | 14 => send(WM_MOUSEWHEEL, (if any(2) == 0 { 120usize } else { 0xFF88 }) << 16, at),
                15 | 16 => {
                    let keys = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_RETURN, VK_SPACE, VK_TAB, VK_ESCAPE, VK_BACK, VK_DELETE, VK_APPS, VK_F5, VK_A];
                    send(WM_KEYDOWN, keys[any(keys.len())] as usize, 0);
                }
                17 | 18 => send(WM_CHAR, [b'a' as usize, b'.' as usize, 32, 0xE9, 0xD83D, 0xDDD1, 13, 0x4E2D][any(8)], 0),
                19 => send([WM_KILLFOCUS, WM_SETFOCUS][any(2)], 0, 0),
                22 => send(WM_XBUTTONUP, (XBUTTON1 as usize) << 16, at),
                20 => send([WM_MOUSELEAVE, WM_CAPTURECHANGED, WM_SETTINGCHANGE, WM_PAINT][any(4)], 0, 0),
                21 if i % 5 == 0 => unsafe {
                    SetWindowPos(window, null_mut(), 0, 0, 840 + any(900) as i32, 600 + any(600) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                },
                _ => {}
            }
            turn([4.0, 16.0, 40.0, 300.0][any(4)]);
        }
        let (.., size) = turn(16.0);
        assert_eq!(size, inside(size_of_inside(window), scale));
        assert!(with(|view| view.page.ui.gfx.is_some()).unwrap());
        VIEW.set(None);
        unsafe { DestroyWindow(window) };
    }

    /// How long each picture takes, for the processor and for the graphics card:
    /// cargo test --release how_long -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_long_a_picture_takes() {
        use crate::page::demo::Stage;
        // In milliseconds. Whatever takes longer is late.
        const EACH: f64 = 4.0;
        for finish in [Finish::Slate, Finish::Frosted] {
            println!("{finish:?}");
            let size = (1800, 1185);
            let (gfx, settle) = Gfx::for_time(size, 1.5).unwrap();
            let mut s = Stage::on(Settings { finish, ..Settings::default() }, Ui::new(Some(gfx), 1.5, inside(size, 1.5)).unwrap(), 1_790_000_000);
            s.run(1000.0);
            settle();
            let mut slow = 0;
            let mut times = |s: &mut Stage, what: &str, ms: f64| {
                let (mut ours, mut both) = (vec![], vec![]);
                let end = s.now() + ms;
                while s.now() < end {
                    let start = Instant::now();
                    s.step(EACH);
                    ours.push(start.elapsed().as_secs_f64() * 1000.0);
                    settle();
                    both.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                let late = both.iter().filter(|t| **t > EACH).count();
                slow += late;
                let n = both.len();
                let [ours, both] = [ours, both].map(|mut all| {
                    all.sort_by(f64::total_cmp);
                    [0.5, 0.95, 1.0].map(|part| format!("{:.2}", all[((n - 1) as f64 * part) as usize])).join(" / ")
                });
                println!("{what:<16} {n} pictures, {late} late. Half, most and all within {ours} ms, with the card {both}");
            };
            s.press("Windows (C:)");
            times(&mut s, "a scan", 3000.0);
            s.press("Xbox games");
            times(&mut s, "a stack opens", 900.0);
            s.key(Key::Escape);
            times(&mut s, "and closes", 600.0);
            for name in ["Search", "Settings", "Free up space", "Storage", "Settings", "Storage", "Duplicates", "Changes", "Storage"] {
                s.press(name);
                times(&mut s, name, 500.0);
            }
            println!("{slow} late");
        }
    }

    #[test]
    fn keys_have_a_meaning() {
        assert_eq!(key_of(b'F' as u16), Some(Key::Letter('F')));
        assert_eq!(key_of(VK_F5), Some(Key::F(5)));
        assert_eq!(key_of(VK_SHIFT), None);
    }
}
