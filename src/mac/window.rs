//! The window: where it is, what macOS tells it, and when it closes. What is
//! in it is up to `page`.
//!
//! All of this happens on the first thread, as macOS wants it. Much of what a
//! window is asked to do makes it call back right away, so that has to wait
//! until whatever is being done with it is over. See `with`.

use crate::app::App;
use crate::page::{Page, Told, Windows};
use crate::settings::Settings;
use crate::ui::colour::Slate;
use crate::ui::gfx::Gfx;
use crate::ui::{Key, Mods, Pointer, Ui};
use crate::{startup, taskbar};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes};
use objc2_foundation::*;
use objc2_quartz_core::{CADisplayLink, CALayer, kCAGravityTopLeft};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// How large it is the first time, and how small it can be made, without its
/// frame.
const SIZE: NSSize = NSSize::new(1200.0, 790.0);
const LEAST: NSSize = NSSize::new(820.0, 560.0);
/// For a window that is open for days: asks for news, which GitHub gets to hear
/// at most once a day. In seconds.
const HOUR: f64 = 3600.0;
/// Sooner than this, in milliseconds, the next picture is one of a row.
const NEXT: f64 = 20.0;

/// Whether somebody is looking at it.
static IN_FRONT: AtomicBool = AtomicBool::new(false);

/// What the rest of the program has to say to the window.
pub enum Tell {
    Page(String),
    /// A map, which is too much to put in words first.
    Map(Box<Told>),
}

/// Reaches the window from anywhere.
#[derive(Clone)]
pub struct Line {
    to: Sender<Tell>,
}

impl Line {
    /// Says whether there is still somebody to hear it.
    pub fn send(&self, what: Tell) -> bool {
        let there = self.to.send(what).is_ok();
        on_main(|| _ = with(View::told));
        there
    }
}

/// Does something on the first thread, soon. Also while a menu is open.
pub fn on_main(what: impl FnOnce() + Send + 'static) {
    let what = std::sync::Mutex::new(Some(what));
    let block = RcBlock::new(move || {
        let what = what.lock().unwrap().take();
        if let Some(what) = what {
            what()
        }
    });
    let Some(main) = CFRunLoop::main() else { return };
    unsafe { main.perform_block(kCFRunLoopCommonModes.map(|mode| mode.as_ref()), Some(&block)) };
    main.wake_up();
}

/// What the window was opened for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Nothing,
    /// A folder or drive to look through right away.
    Place(String),
}

struct View {
    window: Retained<NSWindow>,
    paper: Retained<Paper>,
    app: Arc<App>,
    page: Page,
    told: Receiver<Tell>,
    began: Instant,
    /// In pixels.
    size: (u32, u32),
    scale: f32,
    /// The colours that the title bar was painted for.
    bar: Option<(bool, bool)>,
    shown: bool,
    /// How many letters are in the field that aren't sure yet, while somebody
    /// writes Japanese or puts an accent on one.
    unsure: usize,
    /// Which way fingers moved, once they have moved far enough.
    taskbar: taskbar::Watch,
    /// Comes back each time the screen can show something new.
    beat: Option<Retained<CADisplayLink>>,
    /// Comes back once, and when that is.
    timer: Option<(Retained<NSTimer>, f64)>,
    /// What makes macOS call back here, so it has to wait until this is done.
    then: Vec<Box<dyn FnOnce(&NSWindow)>>,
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
        view.plan();
        Some((done, view.window.clone(), std::mem::take(&mut view.then)))
    })?;
    then.into_iter().for_each(|then| then(&window));
    Some(done)
}

/// Opens it and stays until it is closed.
pub fn open(data: Option<PathBuf>, settings: Settings, wanted: Wanted) {
    let Some(here) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(here);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate = Delegate::new(here);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&menu(here)));

    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
    let place = NSRect::new(NSPoint::ZERO, SIZE);
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(here), place, style, NSBackingStoreType::Buffered, false);
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str("Stowaway"));
    window.setContentMinSize(LEAST);
    window.setTitlebarAppearsTransparent(true);
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    window.center();
    // From now on macOS remembers where it is, and puts it back there.
    window.setFrameAutosaveName(&NSString::from_str("Stowaway"));
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let layer = CALayer::new();
    let paper = Paper::new(here, &layer);
    // Blurs what is behind the window, where the page lets that shine through.
    let glass = NSVisualEffectView::new(here);
    glass.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
    glass.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    glass.setState(NSVisualEffectState::Inactive);
    window.setContentView(Some(&glass));
    paper.setFrame(glass.bounds());
    paper.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    glass.addSubview(&paper);
    window.makeFirstResponder(Some(&paper));

    let scale = window.backingScaleFactor() as f32;
    let size = paper.bounds().size;
    layer.setContentsScale(scale as f64);
    let gfx = Gfx::for_window(layer, pixels(size, scale), scale);
    let ui = match gfx.and_then(|gfx| Ui::new(Some(gfx), scale, inside(size))) {
        Ok(ui) => ui,
        Err(_) => return complain("Stowaway couldn't draw its window. Restarting the Mac can help."),
    };

    let (to, told) = channel();
    let first = if let Wanted::Place(place) = wanted { Some(place) } else { None };
    let asked = first.is_some();
    let program = Arc::new(App::new(Line { to }, 0, &settings, first, data));
    let ears = program.clone();
    let page = Page::new(ui, settings, look_at_macos(&app), asked, move |ask| ears.handle(ask));

    // Only newer versions of macOS have one.
    let beat = paper.respondsToSelector(sel!(displayLinkWithTarget:selector:)).then(|| unsafe {
        let beat = paper.displayLinkWithTarget_selector(&paper, sel!(tick:));
        beat.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
        beat.setPaused(true);
        beat
    });
    let news = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(HOUR, &paper, sel!(news:), None, true) };
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&news, NSRunLoopCommonModes) };

    let view = View {
        window,
        paper,
        app: program,
        page,
        told,
        began: Instant::now(),
        size: pixels(size, scale),
        scale,
        bar: None,
        shown: false,
        unsure: 0,
        taskbar: Default::default(),
        beat,
        timer: None,
        then: vec![],
    };
    VIEW.set(Some(view));
    with(View::draw);
    app.run();
}

/// What is at the top of the screen. The page has everything else.
fn menu(here: MainThreadMarker) -> Retained<NSMenu> {
    let text = NSString::from_str;
    let bar = NSMenu::new(here);
    let add = |title: &str, items: &[(&str, Option<Sel>, &str)]| {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(here), &text(title));
        for (name, action, key) in items {
            if name.is_empty() {
                menu.addItem(&NSMenuItem::separatorItem(here));
            } else {
                unsafe { menu.addItemWithTitle_action_keyEquivalent(&text(name), *action, &text(key)) };
            }
        }
        let item = NSMenuItem::new(here);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    };
    add("Stowaway", &[
        ("About Stowaway", Some(sel!(orderFrontStandardAboutPanel:)), ""),
        ("", None, ""),
        ("Hide Stowaway", Some(sel!(hide:)), "h"),
        ("Show All", Some(sel!(unhideAllApplications:)), ""),
        ("", None, ""),
        ("Quit Stowaway", Some(sel!(terminate:)), "q"),
    ]);
    add("Window", &[
        ("Minimize", Some(sel!(performMiniaturize:)), "m"),
        ("Zoom", Some(sel!(performZoom:)), ""),
        ("Close", Some(sel!(performClose:)), "w"),
    ]);
    bar
}

fn pixels(size: NSSize, scale: f32) -> (u32, u32) {
    let whole = |v: f64| (v * scale as f64).round().max(1.0) as u32;
    (whole(size.width), whole(size.height))
}

fn inside(size: NSSize) -> (f32, f32) {
    (size.width as f32, size.height as f32)
}

/// Which colours macOS has, and whether it likes things to move.
fn look_at_macos(app: &NSApplication) -> Windows {
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let nearest = app.effectiveAppearance().bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]));
    let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    Windows { dark: nearest.is_some_and(|name| *name == *dark), still }
}

impl View {
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64() * 1000.0
    }

    /// How long until the next picture is needed.
    fn due(&self) -> Option<f64> {
        if self.shown && (self.window.isMiniaturized() || !self.window.isVisible()) {
            return None;
        }
        if self.page.ui.gfx.is_none() {
            return Some(500.0);
        }
        // Nobody can see it behind other windows.
        let seen = !self.shown || self.window.occlusionState().contains(NSWindowOcclusionState::Visible);
        self.page.ui.next().map(|ms| if seen { ms } else { ms.max(200.0) })
    }

    /// Has macOS come back when the next picture is needed, and not before.
    fn plan(&mut self) {
        let due = self.due();
        let flows = self.shown && due.is_some_and(|ms| ms < NEXT);
        if let Some(beat) = &self.beat
            && beat.isPaused() == flows
        {
            beat.setPaused(!flows);
        }
        let now = self.now();
        let when = due.filter(|_| !flows || self.beat.is_none()).map(|ms| now + ms.max(if flows { 1000.0 / 60.0 } else { 1.0 }));
        // Leaving it be is quicker than starting again.
        if let (Some((_, planned)), Some(when)) = (&self.timer, when)
            && *planned > now
            && (planned - when).abs() < 2.0
        {
            return;
        }
        if let Some((timer, _)) = self.timer.take() {
            timer.invalidate();
        }
        if let Some(when) = when {
            let wait = (when - now) / 1000.0;
            let timer = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(wait, &self.paper, sel!(tick:), None, false) };
            unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            self.timer = Some((timer, when));
        }
    }

    fn draw(&mut self) {
        let (bounds, scale) = (self.paper.bounds().size, self.window.backingScaleFactor() as f32);
        let size = pixels(bounds, scale);
        if (size, scale) != (self.size, self.scale) {
            (self.size, self.scale) = (size, scale);
            if let Some(layer) = self.paper.layer() {
                layer.setContentsScale(scale as f64);
            }
            if self.page.ui.gfx.as_mut().is_some_and(|gfx| gfx.resize(size, scale).is_err()) {
                self.page.ui.gfx = None;
            }
            self.page.resized(inside(bounds), scale);
        }
        if self.page.ui.gfx.is_none() {
            self.page.ui.gfx = self.paper.layer().and_then(|layer| Gfx::for_window(layer, size, scale).ok());
            self.page.ui.see_through(self.page.ui.is_see_through());
        }
        if self.page.frame(self.now()).is_err() {
            self.page.ui.gfx = None;
        }
        self.after_drawing();
    }

    fn after_drawing(&mut self) {
        let c = self.page.ui.c;
        if self.bar.replace((c.dark, c.glass)) != Some((c.dark, c.glass)) {
            self.page.ui.see_through(c.glass);
            if let Some(layer) = self.paper.layer() {
                layer.setOpaque(!c.glass);
            }
            self.later(move |window| paint_title_bar(window, &c));
        }
        if self.unsure > 0 && self.page.ui.caret().is_none() {
            self.unsure = 0;
            self.later(|_| forget_unsure());
        }
        if !self.shown && (self.page.is_filled() || self.now() > 500.0) {
            self.shown = true;
            self.later(come_forward);
        }
    }

    fn later(&mut self, what: impl FnOnce(&NSWindow) + 'static) {
        self.then.push(Box::new(what));
    }

    fn close(&mut self) {
        if self.app.closing() {
            return;
        }
        self.later(|window| window.orderOut(None));
        self.app.close();
    }

    fn told(&mut self) {
        while let Ok(what) = self.told.try_recv() {
            match what {
                Tell::Page(text) => match serde_json::from_str::<Told>(&text) {
                    Ok(told) => self.page.hear(told),
                    Err(e) => debug_assert!(false, "{e}: {text}"),
                },
                Tell::Map(told) => self.page.hear(*told),
            }
        }
        let sign = self.taskbar.see(self.page.far(), self.now());
        if sign != taskbar::Sign::Leave {
            self.later(move |_| taskbar::mark(0, sign));
        }
    }

    /// A folder or drive was let go of over the window or the icon in the Dock.
    fn dropped(&mut self, path: Option<String>) {
        self.later(come_forward);
        match path.and_then(|path| startup::place(&path)) {
            Some(place) => self.app.look_at(place),
            None => self.page.say("Only a folder or drive on this Mac can be looked through."),
        }
    }

    fn set_pointer(&self) {
        let pointer = match self.page.ui.pointer {
            Pointer::Arrow => NSCursor::arrowCursor(),
            Pointer::Hand => NSCursor::pointingHandCursor(),
            Pointer::Text => NSCursor::IBeamCursor(),
            #[allow(deprecated)]
            Pointer::Down => NSCursor::resizeUpDownCursor(),
            #[allow(deprecated)]
            Pointer::Across => NSCursor::resizeLeftRightCursor(),
        };
        pointer.set();
    }

    /// Says whether the key meant anything to the page.
    fn key(&mut self, code: u16, held: NSEventModifierFlags) -> bool {
        // Keys that somebody chooses a word with aren't for the page.
        if self.unsure > 0 {
            return false;
        }
        let writes = self.page.ui.caret().is_some();
        let command = held.contains(NSEventModifierFlags::Command);
        let option = held.contains(NSEventModifierFlags::Option);
        if command && !writes && matches!(code, BRACKET | LEFT) {
            self.page.back();
            return true;
        }
        let Some((key, mods)) = meant(code, mods(held), writes, option) else { return false };
        self.page.key(key, mods)
    }

    /// Puts letters in the field, in place of those that weren't sure.
    fn typed(&mut self, text: &str) {
        for _ in 0..std::mem::take(&mut self.unsure) {
            self.page.key(Key::Backspace, Mods::default());
        }
        let text: String = text.chars().filter(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c)).collect();
        if !text.is_empty() {
            self.page.typed(&text);
        }
    }
}

fn come_forward(window: &NSWindow) {
    if window.isMiniaturized() {
        window.deminiaturize(None);
    }
    window.makeKeyAndOrderFront(None);
    if let Some(here) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(here).activateIgnoringOtherApps(true);
    }
}

fn forget_unsure() {
    if let Some(here) = MainThreadMarker::new()
        && let Some(context) = NSTextInputContext::currentInputContext(here)
    {
        context.discardMarkedText();
    }
}

/// In the colour of the page, with a title that can be read. Over a page of
/// glass macOS has glass of its own for it.
fn paint_title_bar(window: &NSWindow, c: &Slate) {
    let [r, g, b] = [c.ground.r, c.ground.g, c.ground.b].map(f64::from);
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, if c.glass { 0.0 } else { 1.0 })));
    window.setOpaque(!c.glass);
    window.setTitlebarAppearsTransparent(!c.glass);
    let name = unsafe { if c.dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
    window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    if let Some(glass) = window.contentView().and_then(|view| view.downcast::<NSVisualEffectView>().ok()) {
        glass.setState(if c.glass { NSVisualEffectState::FollowsWindowActiveState } else { NSVisualEffectState::Inactive });
    }
}

// ---- The keyboard -------------------------------------------------------------

/// The key left of Return with a bracket on it, which goes back everywhere on a
/// Mac.
const BRACKET: u16 = 33;
const LEFT: u16 = 123;

/// Command does here what Ctrl does on Windows.
fn mods(held: NSEventModifierFlags) -> Mods {
    Mods {
        ctrl: held.contains(NSEventModifierFlags::Command),
        shift: held.contains(NSEventModifierFlags::Shift),
        alt: held.contains(NSEventModifierFlags::Option),
    }
}

/// What a key means to the page. `writes` is for when there is a field, where
/// Option goes by words and Command by lines.
fn meant(code: u16, held: Mods, writes: bool, option: bool) -> Option<(Key, Mods)> {
    let key = key_of(code)?;
    let far = held.ctrl;
    let plain = Mods { ctrl: false, alt: false, ..held };
    Some(match key {
        Key::Letter('R') if far => (Key::F(5), plain),
        Key::Left if writes && far => (Key::Home, plain),
        Key::Right if writes && far => (Key::End, plain),
        Key::Left | Key::Right | Key::Backspace | Key::Delete if writes && option => (key, Mods { ctrl: true, ..plain }),
        // The way Finder does it.
        Key::Backspace if !writes && far => (Key::Delete, plain),
        // Option makes other letters of these.
        Key::Letter(_) | Key::Space if writes && option && !far => return None,
        _ => (key, held),
    })
}

/// Keys by where they are, except for letters. See `letter_of`.
fn key_of(code: u16) -> Option<Key> {
    Some(match code {
        LEFT => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        115 => Key::Home,
        119 => Key::End,
        116 => Key::PageUp,
        121 => Key::PageDown,
        36 | 76 => Key::Enter,
        49 => Key::Space,
        48 => Key::Tab,
        53 => Key::Escape,
        51 => Key::Backspace,
        117 => Key::Delete,
        110 => Key::Menu,
        96 => Key::F(5),
        // The same place on every kind of Mac keyboard.
        0 => Key::Letter('A'),
        3 => Key::Letter('F'),
        6 => Key::Letter('Z'),
        7 => Key::Letter('X'),
        8 => Key::Letter('C'),
        9 => Key::Letter('V'),
        15 => Key::Letter('R'),
        16 => Key::Letter('Y'),
        _ => return None,
    })
}

/// The key as the keyboard that somebody has calls it: on a French one A is
/// where others have Q.
fn code_of(event: &NSEvent) -> u16 {
    let letters = event.charactersIgnoringModifiers().map(|text| text.to_string().to_lowercase()).unwrap_or_default();
    match letters.as_str() {
        "a" => 0,
        "f" => 3,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "r" => 15,
        "y" => 16,
        "[" => BRACKET,
        // Some other letter on this keyboard.
        _ if matches!(event.keyCode(), 0 | 3 | 6 | 7 | 8 | 9 | 15 | 16 | BRACKET) && letters.is_ascii() => u16::MAX,
        _ => event.keyCode(),
    }
}

// ---- What is in the window ------------------------------------------------------

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "StowawayPaper"]
    struct Paper;

    unsafe impl NSObjectProtocol for Paper {}

    impl Paper {
        #[unsafe(method(tick:))]
        fn tick(&self, _: &AnyObject) {
            with(View::draw);
        }

        #[unsafe(method(news:))]
        fn news(&self, _: &AnyObject) {
            with(|view| view.page.ask_for_news());
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            self.layer().is_none_or(|layer| layer.isOpaque())
        }

        /// Drawn along with it, so that nothing trembles while it is resized.
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            with(View::draw);
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn scale_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            with(View::draw);
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn colours_changed(&self) {
            look_again();
        }

        // ---- The pointer

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            with(|view| view.page.pointer_moves(None));
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _: &NSEvent) {
            with(|view| view.set_pointer());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (at, held) = (self.at(event), event.modifierFlags());
            let clicks = event.clickCount().max(1) as u32;
            with(|view| {
                if held.contains(NSEventModifierFlags::Control) {
                    view.page.pointer_menu(at)
                } else {
                    view.page.pointer_down(at, mods(held), clicks)
                }
            });
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let at = self.at(event);
            with(|view| {
                view.page.pointer_up(at);
                view.set_pointer();
            });
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            let at = self.at(event);
            with(|view| view.page.pointer_menu(at));
        }

        /// The back button that many mice have.
        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            if event.buttonNumber() == 3 {
                with(|view| view.page.back());
            }
        }

        /// Three fingers to the right, for those who have it go back.
        #[unsafe(method(swipeWithEvent:))]
        fn swiped(&self, event: &NSEvent) {
            if event.deltaX() > 0.0 {
                with(|view| view.page.back());
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scrolled(&self, event: &NSEvent) {
            /// How far one notch of a mouse goes.
            const NOTCH: f64 = 33.0;
            let far = event.scrollingDeltaY() * if event.hasPreciseScrollingDeltas() { 1.0 } else { NOTCH };
            let at = self.at(event);
            if far != 0.0 {
                with(|view| view.page.wheel(at, -far as f32));
            }
        }

        // ---- The keyboard

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let (code, held) = (code_of(event), event.modifierFlags());
            let ate = with(|view| view.key(code, held)).unwrap_or(true);
            let writes = with(|view| view.page.ui.caret().is_some()).unwrap_or(false);
            if !ate && writes && !held.contains(NSEventModifierFlags::Command) {
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
            }
        }

        /// Those with Command come here first, and go to the menu if the page
        /// has no use for them.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            let held = event.modifierFlags();
            let ours = held.contains(NSEventModifierFlags::Command) && !held.contains(NSEventModifierFlags::Control);
            ours && with(|view| view.key(code_of(event), held)).unwrap_or(false)
        }

        // ---- Something held over it

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, _: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            NSDragOperation::Generic
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, what: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let place = NSURL::URLFromPasteboard(&what.draggingPasteboard());
            let path = place.and_then(|place| place.filePathURL()?.path()).map(|path| path.to_string());
            with(|view| view.dropped(path));
            true
        }
    }

    // What writes Japanese and accents works with this.
    unsafe impl NSTextInputClient for Paper {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, _: NSRange) {
            let text = text_of(text);
            with(|view| view.typed(&text));
        }

        /// The page has already had its turn with every key.
        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _: Sel) {}

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked(&self, text: &AnyObject, _: NSRange, _: NSRange) {
            let text = text_of(text);
            with(|view| {
                view.typed(&text);
                view.unsure = text.chars().filter(|c| !c.is_control()).count();
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark(&self) {
            with(|view| view.unsure = 0);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(0, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match with(|view| view.unsure) {
                Some(many) if many > 0 => NSRange::new(0, many),
                _ => NSRange::new(NSNotFound as usize, 0),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked(&self) -> bool {
            with(|view| view.unsure > 0).unwrap_or(false)
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(&self, _: NSRange, _: *mut NSRange) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where on the screen the list of words goes.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _: NSRange, _: *mut NSRange) -> NSRect {
            let caret = with(|view| view.page.ui.caret()).flatten().map(|r| (r.x as f64, r.y as f64, r.h as f64));
            let (x, y, high) = caret.unwrap_or_default();
            let place = NSRect::new(NSPoint::new(x, self.bounds().size.height - y - high), NSSize::new(1.0, high));
            let place = self.convertRect_toView(place, None);
            self.window().map_or(place, |window| window.convertRectToScreen(place))
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _: NSPoint) -> usize {
            NSNotFound as usize
        }
    }
);

/// Both kinds of text that come from what somebody writes with.
fn text_of(text: &AnyObject) -> String {
    if let Some(text) = text.downcast_ref::<NSAttributedString>() {
        return text.string().to_string();
    }
    text.downcast_ref::<NSString>().map(|text| text.to_string()).unwrap_or_default()
}

impl Paper {
    fn new(here: MainThreadMarker, layer: &CALayer) -> Retained<Paper> {
        let paper: Retained<Paper> = unsafe { msg_send![Paper::alloc(here), initWithFrame: NSRect::new(NSPoint::ZERO, SIZE)] };
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        layer.setOpaque(true);
        // In this order it is up to us what is in the layer.
        paper.setLayer(Some(layer));
        paper.setWantsLayer(true);
        let when = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::CursorUpdate
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, when, Some(&paper), None) };
        paper.addTrackingArea(&area);
        paper.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        paper
    }

    /// Where something is on the page, which counts from the top.
    fn at(&self, event: &NSEvent) -> (f32, f32) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        (at.x as f32, (self.bounds().size.height - at.y) as f32)
    }

    fn moved(&self, event: &NSEvent) {
        let at = self.at(event);
        with(|view| {
            view.page.pointer_moves(Some(at));
            view.set_pointer();
        });
    }
}

/// Looks at the settings of macOS again.
fn look_again() {
    if let Some(here) = MainThreadMarker::new() {
        let now = look_at_macos(&NSApplication::sharedApplication(here));
        with(|view| view.page.windows(now));
    }
}

// ---- The program and its window --------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StowawayDelegate"]
    #[ivars = ()]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// A folder was let go of over the icon in the Dock.
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _: &NSApplication, places: &NSArray<NSURL>) {
            let path = places.firstObject().and_then(|place| place.path()).map(|path| path.to_string());
            with(|view| view.dropped(path));
        }

        /// It ends by itself, once nothing is left half done.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            with(View::close);
            NSApplicationTerminateReply::TerminateLater
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_reopen(&self, _: &NSApplication, _: bool) -> bool {
            with(|view| view.later(come_forward));
            false
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn restores_safely(&self, _: &NSApplication) -> bool {
            true
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _: &NSWindow) -> bool {
            with(View::close);
            false
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn became_key(&self, _: &NSNotification) {
            IN_FRONT.store(true, Relaxed);
            look_again();
            with(|view| view.page.woke(true));
        }

        #[unsafe(method(windowDidResignKey:))]
        fn resigned_key(&self, _: &NSNotification) {
            IN_FRONT.store(false, Relaxed);
            with(|view| {
                view.page.let_go();
                view.page.woke(false);
            });
        }

        /// It can be seen again, or no longer.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn seen(&self, _: &NSNotification) {
            with(|view| view.page.ui.stale());
        }
    }
);

impl Delegate {
    fn new(here: MainThreadMarker) -> Retained<Delegate> {
        let this = Delegate::alloc(here).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// ---- Questions ---------------------------------------------------------------------

/// Says something without a window of our own.
pub fn complain(text: &str) {
    let Some(here) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(here).setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let alert = NSAlert::new(here);
    alert.setMessageText(&NSString::from_str("Stowaway"));
    alert.setInformativeText(&NSString::from_str(text));
    alert.runModal();
}

/// Asks something at the top of the window and waits for the answer, on a
/// thread that may wait.
fn answer<T: Send + 'static>(ask: impl FnOnce(&NSWindow, MainThreadMarker, Sender<T>) + Send + 'static) -> Option<T> {
    let (to, from) = channel();
    on_main(move || {
        let Some(here) = MainThreadMarker::new() else { return };
        let window = VIEW.with(|view| view.try_borrow().ok()?.as_ref().map(|view| view.window.clone()));
        if let Some(window) = window {
            ask(&window, here, to);
        }
    });
    from.recv().ok()
}

fn path_of(place: Option<Retained<NSURL>>) -> Option<PathBuf> {
    Some(PathBuf::from(place?.path()?.to_string()))
}

pub fn pick_folder(_: isize, title: &str) -> Option<PathBuf> {
    let title = title.to_string();
    answer(move |window, here, to| {
        let panel = NSOpenPanel::openPanel(here);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setCanCreateDirectories(true);
        panel.setMessage(Some(&NSString::from_str(&title)));
        panel.setPrompt(Some(&NSString::from_str("Choose")));
        let from = panel.clone();
        let done = RcBlock::new(move |result: NSModalResponse| {
            let place = if result == NSModalResponseOK { path_of(from.URL()) } else { None };
            let _ = to.send(place);
        });
        panel.beginSheetModalForWindow_completionHandler(window, &done);
    })
    .flatten()
}

pub fn pick_table(_: isize, title: &str, name: &str) -> Option<PathBuf> {
    let (title, name) = (title.to_string(), name.to_string());
    answer(move |window, here, to| {
        let panel = NSSavePanel::savePanel(here);
        panel.setMessage(Some(&NSString::from_str(&title)));
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        let from = panel.clone();
        let done = RcBlock::new(move |result: NSModalResponse| {
            let place = if result == NSModalResponseOK { path_of(from.URL()) } else { None };
            let _ = to.send(place);
        });
        panel.beginSheetModalForWindow_completionHandler(window, &done);
    })
    .flatten()
}

/// Asks before something that can't be undone.
pub fn agreed(_: isize, question: &str, more: &str, yes: &str) -> bool {
    let [question, more, yes] = [question, more, yes].map(str::to_string);
    let said = answer(move |window, here, to| {
        let alert = NSAlert::new(here);
        alert.setAlertStyle(NSAlertStyle::Warning);
        alert.setMessageText(&NSString::from_str(&question));
        alert.setInformativeText(&NSString::from_str(&more));
        alert.addButtonWithTitle(&NSString::from_str(&yes)).setHasDestructiveAction(true);
        alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let kept = alert.clone();
        let done = RcBlock::new(move |result: NSModalResponse| {
            let _ = (&kept, to.send(result == NSAlertFirstButtonReturn));
        });
        alert.beginSheetModalForWindow_completionHandler(window, Some(&done));
    });
    said == Some(true)
}

/// Whether somebody is looking at the window.
pub fn in_front(_: isize) -> bool {
    IN_FRONT.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
    const COMMAND: Mods = Mods { ctrl: true, shift: false, alt: false };
    const OPTION: Mods = Mods { ctrl: false, shift: false, alt: true };

    #[test]
    fn keys_mean_what_they_do_on_a_mac() {
        let is = |code, held: Mods, writes, key, after| {
            let (found, mods) = meant(code, held, writes, held.alt).unwrap();
            assert!(found == key && (mods.ctrl, mods.shift, mods.alt) == (after, held.shift, false), "{found:?} {mods:?}");
        };
        is(LEFT, NONE, true, Key::Left, false);
        is(LEFT, OPTION, true, Key::Left, true);
        is(LEFT, COMMAND, true, Key::Home, false);
        is(51, OPTION, true, Key::Backspace, true);
        is(51, COMMAND, false, Key::Delete, false);
        is(15, COMMAND, true, Key::F(5), false);
        is(8, COMMAND, false, Key::Letter('C'), true);
        assert!(meant(0, OPTION, true, true).is_none());
    }
}
