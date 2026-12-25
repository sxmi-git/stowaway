//! Stowaway: what is taking up space on this PC, explained.
//!
//! The window is a web page from `ui/`, built into the program. The page can
//! only send the messages in `Ask`. It names things by their number in the
//! last scan and never by path, so it can't reach anything that wasn't
//! scanned or picked by the person using it.

#![windows_subsystem = "windows"]

mod compress;
mod explain;
mod moving;
mod scan;
mod system;

use explain::{Item, Places};
use scan::{Node, Progress};
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon, WindowBuilder};
use wry::http::{Request, Response};
use wry::raw_window_handle as rwh;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// Where Windows serves the built-in page from. No server is involved.
const HOME: &str = "http://stowaway.localhost/";
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Everything the page can ask for.
#[derive(Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case", deny_unknown_fields)]
enum Ask {
    Drives,
    Scan { drive: String },
    ScanFolder,
    Stop,
    OpenItem { item: usize, path: usize },
    OpenNode { node: Vec<usize> },
    Kids { node: Vec<usize> },
    Map { node: Vec<usize> },
    Tools,
    EmptyBin,
    Hibernation { to: String },
    PageFile { limit: bool },
    CompressItem { item: usize },
    CompressNode { node: Vec<usize> },
    CompressPick,
    Shrink,
    Undo,
    MoveItem { item: usize },
    MoveNode { node: Vec<usize> },
    MovePick,
    MoveTo,
    Move { link: bool },
    Look { dark: bool },
}

enum Tell {
    Page(String),
    Look(bool),
    Quit,
}

struct Found {
    /// What was scanned: `C:` or a folder.
    base: String,
    root: Node,
    items: Vec<Item>,
}

struct App {
    proxy: Mutex<EventLoopProxy<Tell>>,
    window: isize,
    /// One scan or one change at a time.
    busy: AtomicBool,
    progress: Mutex<Arc<Progress>>,
    found: Mutex<Option<Found>>,
    /// The folders the compression page is about, already checked.
    targets: Mutex<Vec<PathBuf>>,
    /// The folder to move, already checked, and where to once that is chosen.
    moving: Mutex<Option<PathBuf>>,
    plan: Mutex<Option<moving::Plan>>,
}

/// Marks the app as busy until dropped, even if the work fails.
struct Busy(Arc<App>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, SeqCst);
        if std::thread::panicking() {
            self.0.tell("failed", json!({}));
        }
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

impl App {
    fn tell(&self, what: &str, mut data: Value) {
        data["tell"] = what.into();
        let _ = self.proxy.lock().unwrap().send_event(Tell::Page(data.to_string()));
    }

    /// Runs work away from the window, unless something is already running.
    fn work(self: &Arc<Self>, job: impl FnOnce(&Arc<App>, Arc<Progress>) + Send + 'static) {
        if self.busy.swap(true, SeqCst) {
            let text = "Stowaway is still working on something else. Wait for it or stop it first.";
            return self.tell("message", json!({ "text": text }));
        }
        let progress = Arc::new(Progress::default());
        *self.progress.lock().unwrap() = progress.clone();
        let app = self.clone();
        // Folders can be nested deeply, so this gets plenty of stack.
        let _ = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let busy = Busy(app.clone());
            job(&app, progress);
            drop(busy);
            app.tell("idle", json!({}));
        });
    }

    /// Sends the running totals to the page until `job` is finished.
    fn watched<T>(&self, p: &Progress, job: impl FnOnce() -> T) -> T {
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Relaxed) {
                    self.tell(
                        "progress",
                        json!({ "bytes": p.bytes.load(Relaxed), "files": p.files.load(Relaxed) }),
                    );
                    std::thread::park_timeout(Duration::from_millis(120));
                }
            });
            struct Finish<'a>(&'a AtomicBool);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Relaxed);
                }
            }
            let _finish = Finish(&done);
            job()
        })
    }

    fn handle(self: &Arc<Self>, ask: Ask) {
        match ask {
            Ask::Drives => self.tell("drives", json!({ "drives": scan::drives() })),
            Ask::Scan { drive } => {
                if scan::drives().iter().any(|d| d.letter == drive) {
                    self.work(move |app, p| app.scan(&drive, &p));
                }
            }
            Ask::ScanFolder => self.work(|app, p| {
                let Some(folder) = app.pick("Choose a folder to look through") else { return };
                let folder = folder.to_string_lossy().into_owned();
                // Network folders have no drive letter and none of the rules fit them.
                if folder.as_bytes().get(1) != Some(&b':') {
                    let message = "Choose a folder on a drive that has a letter, such as C:.";
                    return app.tell("message", json!({ "text": message }));
                }
                app.scan(&folder, &p);
            }),
            Ask::Stop => self.progress.lock().unwrap().stop.store(true, Relaxed),
            Ask::OpenItem { item, path } => {
                let found = self.found.lock().unwrap();
                let item = found.as_ref().and_then(|f| f.items.get(item));
                if let Some(path) = item.and_then(|i| i.paths.get(path)) {
                    show_in_explorer(path);
                }
            }
            Ask::OpenNode { node } => {
                if let Some((path, _)) = self.path_of(&node) {
                    show_in_explorer(&path);
                }
            }
            Ask::Kids { node } => {
                let found = self.found.lock().unwrap();
                if let Some(at) = found.as_ref().and_then(|f| follow(&f.root, &node)) {
                    self.tell("kids", json!({ "node": node, "kids": kids(at) }));
                }
            }
            Ask::Map { node } => {
                let found = self.found.lock().unwrap();
                if let Some(at) = found.as_ref().and_then(|f| follow(&f.root, &node)) {
                    let smallest = (at.size / 4000).max(1);
                    self.tell("map", json!({ "node": node, "map": map(at, 0, smallest, 0) }));
                }
            }
            // Asks Windows about the bin and page file, which can be slow.
            Ask::Tools => {
                let app = self.clone();
                std::thread::spawn(move || app.tools(None));
            }
            Ask::EmptyBin => self.work(|app, _| app.tools(system::empty_bin(app.window).err())),
            Ask::Hibernation { to } => {
                let to = match to.as_str() {
                    "off" => system::Hibernation::Off,
                    "reduced" => system::Hibernation::Reduced,
                    "full" => system::Hibernation::Full,
                    _ => return,
                };
                self.work(move |app, _| app.tools(system::set_hibernation(to).err()));
            }
            Ask::PageFile { limit } => self.work(move |app, _| {
                let result = system::set_page_file(limit);
                let restart = result.is_ok();
                app.tools(result.err());
                if restart {
                    app.tell("message", json!({ "text": "Restart the PC for the page file to change." }));
                }
            }),
            Ask::CompressItem { item } => {
                let paths = {
                    let found = self.found.lock().unwrap();
                    let item = found.as_ref().and_then(|f| f.items.get(item));
                    match item {
                        Some(i) if i.compress => i.paths.clone(),
                        _ => return,
                    }
                };
                self.work(move |app, p| app.aim(paths, &p));
            }
            Ask::CompressNode { node } => {
                if let Some((path, false)) = self.path_of(&node) {
                    self.work(move |app, p| app.aim(vec![path], &p));
                }
            }
            Ask::CompressPick => self.work(|app, p| {
                if let Some(folder) = app.pick("Choose a folder to shrink") {
                    app.aim(vec![folder.to_string_lossy().into_owned()], &p);
                }
            }),
            Ask::Shrink => self.work(|app, p| {
                let targets = app.targets.lock().unwrap().clone();
                if targets.is_empty() {
                    return;
                }
                let free = system::free();
                let outcome = app.watched(&p, || compress::shrink(&targets, &p));
                let stopped = p.stop.load(Relaxed);
                app.tell("shrunk", json!({ "outcome": outcome, "stopped": stopped, "free": free }));
            }),
            Ask::Undo => self.work(|app, p| {
                let targets = app.targets.lock().unwrap().clone();
                if targets.is_empty() {
                    return;
                }
                match app.watched(&p, || compress::undo(&targets, &p)) {
                    Ok(outcome) => {
                        let stopped = p.stop.load(Relaxed);
                        app.tell("undone", json!({ "outcome": outcome, "stopped": stopped }));
                    }
                    Err(text) => app.tell("message", json!({ "text": text })),
                }
            }),
            Ask::MoveItem { item } => {
                let path = {
                    let found = self.found.lock().unwrap();
                    match found.as_ref().and_then(|f| f.items.get(item)) {
                        Some(i) if i.compress && i.paths.len() == 1 => i.paths[0].clone(),
                        _ => return,
                    }
                };
                self.work(move |app, p| app.move_from(&path, &p));
            }
            Ask::MoveNode { node } => {
                if let Some((path, false)) = self.path_of(&node) {
                    self.work(move |app, p| app.move_from(&path, &p));
                }
            }
            Ask::MovePick => self.work(|app, p| {
                if let Some(folder) = app.pick("Choose a folder to move") {
                    app.move_from(&folder.to_string_lossy(), &p);
                }
            }),
            Ask::MoveTo => self.work(|app, _| {
                let Some(from) = app.moving.lock().unwrap().clone() else { return };
                let Some(into) = app.pick("Choose where to put it") else { return };
                *app.plan.lock().unwrap() = None;
                match moving::plan(&from, &into.to_string_lossy()) {
                    Ok(plan) => {
                        let to = plan.to.to_string_lossy().trim_start_matches(r"\\?\").to_string();
                        app.tell("move_to", json!({ "to": to, "link": moving::can_link(&plan) }));
                        *app.plan.lock().unwrap() = Some(plan);
                    }
                    Err(text) => app.tell("move_to", json!({ "problem": text })),
                }
            }),
            Ask::Move { link } => self.work(move |app, p| {
                // Taken, so the same move can't be started twice.
                let Some(plan) = app.plan.lock().unwrap().take() else { return };
                match app.watched(&p, || moving::run(&plan, link, &p)) {
                    Ok(moved) => {
                        *app.moving.lock().unwrap() = None;
                        app.tell("moved", json!({ "moved": moved }));
                    }
                    Err(text) => app.tell("move_to", json!({ "problem": text })),
                }
            }),
            Ask::Look { dark } => {
                let _ = self.proxy.lock().unwrap().send_event(Tell::Look(dark));
            }
        }
    }

    fn pick(&self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).set_parent(&Parent(self.window)).pick_folder()
    }

    fn scan(&self, base: &str, p: &Progress) {
        let base = base.trim_end_matches('\\').to_string();
        let whole = base.len() == 2;
        let drive = scan::drive(&base[..2]);
        self.tell("scanning", json!({ "base": base, "drive": drive, "whole": whole }));
        let root = self.watched(p, || scan::scan(&base, p));
        if p.stop.load(Relaxed) {
            return self.tell("stopped", json!({}));
        }
        let report = explain::sort(&root, &base, &Places::of_this_pc(&base[..2]), &explain::load());

        let mut types: Vec<_> = p.types.lock().unwrap().drain().collect();
        types.sort_by_key(|t| std::cmp::Reverse(t.1));
        types.truncate(60);
        let types: Vec<Value> = types
            .into_iter()
            .map(|(name, (size, files))| json!({ "name": name, "size": size, "files": files }))
            .collect();

        self.tell(
            "found",
            json!({
                "base": base,
                // Asked again: a scan takes a while and the drive is in use.
                "drive": scan::drive(&base[..2]),
                "whole": whole,
                "items": report.items,
                "small": report.small_size,
                "counted": report.counted,
                "files": root.files,
                "denied": p.denied.load(Relaxed),
                "types": types,
            }),
        );
        *self.found.lock().unwrap() = Some(Found { base, root, items: report.items });
        self.tell("ready", json!({}));
    }

    fn tools(&self, problem: Option<String>) {
        self.tell("tools", json!({ "status": system::status(), "problem": problem }));
    }

    /// Checks folders for the compression page and estimates what they'd save.
    fn aim(&self, paths: Vec<String>, p: &Progress) {
        self.targets.lock().unwrap().clear();
        let checked: Result<Vec<PathBuf>, String> =
            paths.iter().map(|path| compress::check(path)).collect();
        match checked {
            Err(text) => self.tell("target", json!({ "paths": paths, "problem": text })),
            Ok(targets) => {
                self.tell("target", json!({ "paths": paths }));
                let guess = compress::estimate(&targets, p);
                if p.stop.load(Relaxed) {
                    return;
                }
                *self.targets.lock().unwrap() = targets;
                self.tell("estimate", json!({ "outcome": guess }));
            }
        }
    }

    fn move_from(&self, path: &str, p: &Progress) {
        *self.moving.lock().unwrap() = None;
        *self.plan.lock().unwrap() = None;
        self.tell("move_from", json!({ "from": path }));
        let checked = moving::check_source(path)
            .and_then(|real| moving::measure(&real, p).map(|(files, bytes)| (real, files, bytes)));
        match checked {
            Ok((real, files, bytes)) => {
                *self.moving.lock().unwrap() = Some(real);
                self.tell("move_from", json!({ "from": path, "files": files, "bytes": bytes }));
            }
            Err(text) => self.tell("move_from", json!({ "from": path, "problem": text })),
        }
    }

    /// The full path of a node, and whether it is a file.
    fn path_of(&self, node: &[usize]) -> Option<(String, bool)> {
        let found = self.found.lock().unwrap();
        let found = found.as_ref()?;
        let (mut at, mut path) = (&found.root, found.base.clone());
        for i in node {
            at = at.kids.get(*i)?;
            path = format!("{path}\\{}", at.name);
        }
        Some((path, at.is_file))
    }
}

fn follow<'a>(root: &'a Node, node: &[usize]) -> Option<&'a Node> {
    node.iter().try_fold(root, |at, i| at.kids.get(*i))
}

/// The contents of one folder, largest first, for the folder tree.
fn kids(node: &Node) -> Value {
    const MOST: usize = 500;
    let shown: Vec<Value> = node
        .kids
        .iter()
        .take(MOST)
        .map(|k| {
            json!({ "name": k.name, "size": k.size, "files": k.files, "file": k.is_file,
                    "open": !k.kids.is_empty() })
        })
        .collect();
    let size: u64 = node.kids.iter().take(MOST).map(|k| k.size).sum();
    let files: u64 = node.kids.iter().take(MOST).map(|k| k.files).sum();
    json!({ "shown": shown, "rest": node.size - size, "rest_files": node.files - files })
}

/// The folder as nested blocks, leaving out what would be too small to see:
/// [number, name, size, is file, [blocks inside]].
fn map(node: &Node, number: usize, smallest: u64, depth: usize) -> Value {
    let inside: Vec<Value> = if depth < 14 {
        node.kids
            .iter()
            .enumerate()
            .take_while(|(_, k)| k.size >= smallest)
            .map(|(i, k)| map(k, i, smallest, depth + 1))
            .collect()
    } else {
        vec![]
    };
    json!([number, node.name, node.size, node.is_file, inside])
}

fn show_in_explorer(path: &str) {
    // Windows doesn't allow quotes in names, so this can't be broken out of.
    if path.contains('"') {
        return;
    }
    let explorer = format!("{}\\explorer.exe", system::windows_folder());
    let _ = std::process::Command::new(explorer).raw_arg(format!("/select,\"{path}\"")).spawn();
}

fn serve(request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (kind, body): (&str, &'static [u8]) = match request.uri().path() {
        "/" => ("text/html; charset=utf-8", include_bytes!("../ui/index.html")),
        "/style.css" => ("text/css; charset=utf-8", include_bytes!("../ui/style.css")),
        "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/app.js")),
        "/map.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/map.js")),
        "/stack.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/stack.js")),
        "/icons.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/icons.js")),
        _ => {
            return Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap();
        }
    };
    Response::builder()
        .header("Content-Type", kind)
        .header("Content-Security-Policy", POLICY)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(Cow::Borrowed(body))
        .unwrap()
}

/// Colours the title bar to match the page. Windows 10 ignores this.
fn paint_title_bar(window: isize, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let colour: u32 = if dark { 0x0029_231D } else { 0x00E4_DFDA };
    let dark = dark as u32;
    unsafe {
        for (what, value) in
            [(DWMWA_USE_IMMERSIVE_DARK_MODE, &dark), (DWMWA_CAPTION_COLOR, &colour)]
        {
            DwmSetWindowAttribute(window as _, what as u32, value as *const u32 as _, 4);
        }
    }
}

fn complain(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Stowaway")
        .set_description(text)
        .show();
}

fn main() {
    let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();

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

    let app = Arc::new(App {
        proxy: Mutex::new(events.create_proxy()),
        window: handle,
        busy: AtomicBool::new(false),
        progress: Mutex::default(),
        found: Mutex::default(),
        targets: Mutex::default(),
        moving: Mutex::default(),
        plan: Mutex::default(),
    });

    let data = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Stowaway"));
    let mut context = WebContext::new(data);
    let ears = app.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_custom_protocol("stowaway".into(), |_, request| serve(&request))
        .with_ipc_handler(move |request: Request<String>| {
            if !request.uri().to_string().starts_with(HOME) {
                return;
            }
            if let Ok(ask) = serde_json::from_str(request.body()) {
                ears.handle(ask);
            }
        })
        // The page never leaves the program and never opens another window.
        .with_navigation_handler(|url| url.starts_with(HOME) || url.starts_with("stowaway://localhost"))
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

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &context;
        match event {
            Event::UserEvent(Tell::Page(message)) => {
                let _ = view.evaluate_script(&format!("receive({message})"));
            }
            Event::UserEvent(Tell::Look(dark)) => {
                paint_title_bar(handle, dark);
                window.set_visible(true);
            }
            Event::UserEvent(Tell::Quit) => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // A running job gets to stop tidily, with nothing left half done.
                app.progress.lock().unwrap().stop.store(true, Relaxed);
                window.set_visible(false);
                let app = app.clone();
                std::thread::spawn(move || {
                    while app.busy.load(SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    let _ = app.proxy.lock().unwrap().send_event(Tell::Quit);
                });
            }
            _ => {}
        }
    });
}
