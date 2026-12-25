//! Stowaway: what is taking up space on this PC, explained.
//!
//! The window is a web page from `ui/`, built into the program. The page can
//! only send the messages in `Ask`. It names things by their number in the
//! last scan or search and never by path, so it can't reach anything that wasn't
//! scanned or picked by the person using it.

#![windows_subsystem = "windows"]

mod compress;
mod delete;
mod dupes;
mod explain;
mod history;
mod index;
mod memory;
mod mft;
mod moving;
mod query;
mod scan;
mod system;
mod update;
mod watch;

use delete::{Target, Weight};
use explain::{Item, Places};
use index::Index;
use scan::{Node, Progress};
use query::{Order, Query};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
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
    IndexAll,
    /// `again` is the same search repeated, in case something has changed.
    Search { id: u64, text: String, order: Order, back: bool, again: bool },
    /// A search result: the number of its index, and its number in there.
    OpenHit { at: (u32, u32), show: bool },
    Export { text: String, order: Order, back: bool },
    /// Everything an explained item is about, or one of its folders.
    DeleteItem { item: usize, path: Option<usize> },
    DeleteNode { node: Vec<usize> },
    DeleteHits { at: Vec<(u32, u32)> },
    DeleteSame { group: usize, path: usize },
    /// The answer to what one of those four asked.
    Delete { bin: bool },
    Forget,
    Dupes,
    OpenSame { group: usize, path: usize },
    OpenChange { change: usize },
    Admin,
    Save(Settings),
    /// How much room the remembered drives take.
    Room,
    /// Is there a newer version? `now` is somebody pressing the button.
    Check { now: bool },
    Update,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    look: Look,
    colour: Colour,
    motion: Motion,
    /// Always open as administrator.
    admin: bool,
    /// Keep what was on each drive, so that the next scan is quicker.
    remember: bool,
    /// Look for a new version once a day.
    updates: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { look: Look::default(), colour: Colour::default(), motion: Motion::default(), admin: false, remember: true, updates: true }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
enum Look {
    #[default]
    Explained,
    Tree,
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
enum Colour {
    #[default]
    Windows,
    Light,
    Dark,
}

/// Whether things on the page move.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
enum Motion {
    #[default]
    Windows,
    On,
    Off,
}

enum Tell {
    Page(String),
    Look(bool),
    /// Shows the window even if the page hasn't reported in.
    Show,
    /// Closes the program, once a running job has stopped.
    Quit,
}

struct Found {
    /// What was scanned: `C:` or a folder.
    base: String,
    root: Node,
    items: Vec<Item>,
    /// What is too small to be an item.
    small: u64,
    /// The size and number of files of each type.
    types: Vec<(String, u64, u64)>,
}

/// What somebody is being asked about, until they answer.
struct Doomed {
    targets: Vec<Target>,
    /// How much each of those holds.
    was: Vec<Weight>,
    /// For a duplicate, the other copies. One of them has to be there still.
    copies: Vec<String>,
}

struct App {
    proxy: Mutex<EventLoopProxy<Tell>>,
    window: isize,
    /// One scan or one change at a time.
    busy: AtomicBool,
    /// What is running only reads names for the search, so it makes way.
    gives_way: AtomicBool,
    /// Jobs waiting for that.
    waiting: AtomicU64,
    progress: Mutex<Arc<Progress>>,
    found: Mutex<Option<Found>>,
    /// The folders the compression page is about, already checked.
    targets: Mutex<Vec<PathBuf>>,
    /// The folder to move, already checked, and where to once that is chosen.
    moving: Mutex<Option<PathBuf>>,
    plan: Mutex<Option<moving::Plan>>,
    /// The names on every drive read so far. The number tells one reading of
    /// a drive from the next, so an old search result can't open the wrong file.
    indexes: Mutex<Vec<(u32, Index)>>,
    /// The newest search. Older ones that are still waiting give up.
    search: AtomicU64,
    /// Goes up when an index changes.
    version: AtomicU64,
    /// The search that was answered last, and the version it was for.
    answered: Mutex<Option<(String, Order, bool, u64)>>,
    /// Those that have been deleted since have an empty path.
    same: Mutex<Vec<dupes::Same>>,
    doomed: Mutex<Option<Doomed>>,
    changes: Mutex<Vec<history::Change>>,
    admin: bool,
    remember: AtomicBool,
    /// The program's own folder for settings and sizes of earlier scans.
    data: Option<PathBuf>,
}

/// Marks the app as busy until dropped, even if the work fails.
struct Busy(Arc<App>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.gives_way.store(false, SeqCst);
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
        if !self.busy.swap(true, SeqCst) {
            return self.start(job);
        }
        let app = self.clone();
        let refuse = |app: &App| {
            let text = "Stowaway is still working on something else. Wait for it or stop it first.";
            app.tell("message", json!({ "text": text }));
        };
        if !self.gives_way.load(SeqCst) {
            return refuse(&app);
        }
        app.waiting.fetch_add(1, SeqCst);
        app.progress.lock().unwrap().stop.store(true, Relaxed);
        std::thread::spawn(move || {
            let free = (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(15));
                !app.busy.swap(true, SeqCst)
            });
            if free { app.start(job) } else { refuse(&app) }
            app.waiting.fetch_sub(1, SeqCst);
        });
    }

    /// `busy` has to be set already.
    fn start(self: &Arc<Self>, job: impl FnOnce(&Arc<App>, Arc<Progress>) + Send + 'static) {
        let progress = Arc::new(Progress::default());
        *self.progress.lock().unwrap() = progress.clone();
        let app = self.clone();
        // Folders can be nested deeply, so this gets plenty of stack.
        let _ = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let busy = Busy(app.clone());
            job(&app, progress);
            // The page would take this for the end of the job that is waiting.
            let last = app.waiting.load(SeqCst) == 0;
            drop(busy);
            if last {
                app.tell("idle", json!({}));
            }
        });
    }

    /// For answers that may have to wait for a disk: the window must not.
    fn aside(self: &Arc<Self>, job: impl FnOnce(&App) + Send + 'static) {
        let app = self.clone();
        std::thread::spawn(move || job(&app));
    }

    /// Sends the running totals to the page until `job` is finished.
    fn watched<T>(&self, p: &Progress, job: impl FnOnce() -> T) -> T {
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let ticker = scope.spawn(|| {
                while !done.load(Relaxed) {
                    self.tell(
                        "progress",
                        json!({ "bytes": p.bytes.load(Relaxed), "files": p.files.load(Relaxed) }),
                    );
                    std::thread::park_timeout(Duration::from_millis(120));
                }
            });
            struct Finish<'a>(&'a AtomicBool, std::thread::Thread);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Relaxed);
                    // Or everybody would wait for it to wake up by itself.
                    self.1.unpark();
                }
            }
            let _finish = Finish(&done, ticker.thread().clone());
            job()
        })
    }

    fn handle(self: &Arc<Self>, ask: Ask) {
        match ask {
            Ask::Drives => self.aside(|app| app.tell("drives", json!({ "drives": scan::drives() }))),
            Ask::Scan { drive } => self.work(move |app, p| {
                if scan::drives().iter().any(|d| d.letter == drive) {
                    app.scan(&drive, &p);
                } else {
                    app.tell("message", json!({ "text": format!("{drive} isn't there any more.") }));
                    app.tell("drives", json!({ "drives": scan::drives() }));
                }
            }),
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
            Ask::Tools => self.aside(|app| app.tools(None)),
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
            Ask::IndexAll => self.work(|app, p| {
                app.gives_way.store(true, SeqCst);
                app.index_all(&p);
            }),
            Ask::Search { id, text, order, back, again } => {
                self.search.store(id, SeqCst);
                let app = self.clone();
                let _ = std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn(move || app.search(id, &text, order, back, again));
            }
            Ask::OpenHit { at, show } => self.aside(move |app| {
                let Some(path) = app.hit(at) else { return };
                // Opened from here it would run as administrator too.
                if show || app.admin {
                    show_in_explorer(&path);
                } else {
                    system::open(&path);
                }
            }),
            Ask::Export { text, order, back } => {
                self.work(move |app, _| app.export(&text, order, back));
            }
            Ask::DeleteItem { item, path } => {
                let paths = {
                    let found = self.found.lock().unwrap();
                    match (found.as_ref().and_then(|f| f.items.get(item)), path) {
                        (Some(i), None) if i.delete => i.paths.clone(),
                        (Some(i), Some(n)) if i.delete && n < i.paths.len() => vec![i.paths[n].clone()],
                        _ => return,
                    }
                };
                self.work(move |app, p| app.doom(paths, vec![], &p));
            }
            Ask::DeleteNode { node } => {
                // What was scanned is not one thing in it.
                if let Some((path, _)) = self.path_of(&node).filter(|_| !node.is_empty()) {
                    self.work(move |app, p| app.doom(vec![path], vec![], &p));
                }
            }
            Ask::DeleteHits { at } => self.work(move |app, p| {
                let paths: Vec<String> = at.into_iter().filter_map(|at| app.hit(at)).collect();
                if !paths.is_empty() {
                    app.doom(paths, vec![], &p);
                }
            }),
            Ask::DeleteSame { group, path } => {
                let mut copies = match self.same.lock().unwrap().get(group) {
                    Some(same) if same.paths.get(path).is_some_and(|p| !p.is_empty()) => same.paths.clone(),
                    _ => return,
                };
                let path = copies.swap_remove(path);
                copies.retain(|p| !p.is_empty());
                self.work(move |app, p| match copies.is_empty() {
                    true => app.tell("message", json!({ "text": "That is the last copy, so it stays." })),
                    false => app.doom(vec![path], copies, &p),
                });
            }
            Ask::Delete { bin } => self.work(move |app, p| app.delete(bin, &p)),
            Ask::Forget => *self.doomed.lock().unwrap() = None,
            Ask::Dupes => self.work(|app, p| app.dupes(&p)),
            Ask::OpenSame { group, path } => {
                let same = self.same.lock().unwrap();
                if let Some(path) = same.get(group).and_then(|g| g.paths.get(path)).filter(|p| !p.is_empty()) {
                    show_in_explorer(path);
                }
            }
            Ask::OpenChange { change } => {
                if let Some(change) = self.changes.lock().unwrap().get(change) {
                    show_in_explorer(&change.path);
                }
            }
            Ask::Admin => self.work(|app, _| match system::restart_as_admin() {
                Ok(()) => {
                    let _ = app.proxy.lock().unwrap().send_event(Tell::Quit);
                }
                Err(text) => app.tell("message", json!({ "text": text })),
            }),
            Ask::Room => self.aside(App::room),
            Ask::Check { now } => self.aside(move |app| app.check(now)),
            Ask::Update => self.work(|app, p| app.update(&p)),
            Ask::Save(settings) => {
                let was = self.remember.swap(settings.remember, SeqCst);
                if was && !settings.remember {
                    self.aside(|app| {
                        if let Some(folder) = app.drives() {
                            memory::forget(&folder);
                        }
                        app.room();
                    });
                }
                if let Some(data) = &self.data {
                    let _ = std::fs::create_dir_all(data);
                    let text = serde_json::to_string(&settings).unwrap_or_default();
                    let _ = std::fs::write(data.join("settings.json"), text);
                }
            }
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
        let read = self.watched(p, || self.read(&base, p, |index| (index.tree(), index.types())));
        let Some((root, types)) = read else {
            return self.tell("stopped", json!({}));
        };
        let compared = match &self.data {
            Some(data) if whole => {
                // One made as administrator sees more, so those are kept apart.
                let mut what = format!("{}{}", &base[..1], if self.admin { " admin" } else { "" });
                // The next drive to be plugged in gets the same letter.
                if drive.as_ref().is_some_and(|d| !d.fixed) {
                    what += &format!(" {:08X}", scan::volume(&base[..2]).2);
                }
                history::compare(&data.join("Sizes"), &what, &base, &root, query::now())
            }
            _ => None,
        };
        let (since, changes) = compared.map_or((None, vec![]), |(time, list)| (Some(time), list));
        let mut found = Found { base, root, items: vec![], small: 0, types };
        found.explain();
        let mut told = found.told();
        told["denied"] = json!(p.denied.load(Relaxed));
        told["since"] = json!(since);
        told["changes"] = json!(changes);
        self.tell("found", told);
        *self.changes.lock().unwrap() = changes;
        let old = self.found.lock().unwrap().replace(found);
        self.tell("ready", json!({}));
        // Clearing away a large tree takes a moment, so nobody waits for it.
        drop(old);
    }

    /// Looks for a newer version. Unless somebody asked, once a day will do and
    /// nobody has to hear that it didn't work.
    fn check(&self, now: bool) {
        let Some(data) = &self.data else { return };
        let file = data.join("updates.json");
        if !now {
            let asked = update::Asked::load(&file);
            if let Some(version) = asked.newer() {
                self.tell("update", json!({ "version": update::written(version) }));
            }
            if !asked.long_ago() {
                return;
            }
        }
        match update::newest() {
            Ok(release) => {
                let _ = std::fs::create_dir_all(data);
                update::Asked::save(&file, release.version);
                let newer = release.version > update::mine();
                let version = newer.then(|| update::written(release.version));
                self.tell("update", json!({ "version": version, "notes": release.notes, "size": release.size, "asked": now }));
            }
            Err(problem) if now => self.tell("update", json!({ "problem": problem, "asked": now })),
            Err(_) => {}
        }
    }

    /// Downloads and installs the newest version.
    fn update(&self, p: &Progress) {
        let Some(data) = &self.data else { return };
        let all = || {
            let release = update::newest()?;
            if release.version <= update::mine() {
                return Err("This is the newest version already.".to_string());
            }
            self.tell("updating", json!({ "size": release.size }));
            let setup = self.watched(p, || update::download(&release, &data.join("Update"), p))?;
            self.tell("updating", json!({ "ready": true }));
            if setup.run(&p.stop)? {
                return Ok(update::written(release.version));
            }
            Err("The update wasn't installed. Stowaway carries on as it was.".to_string())
        };
        self.tell("updated", match all() {
            Ok(version) => json!({ "version": version }),
            Err(problem) => json!({ "problem": problem }),
        });
    }

    /// Where the drives are remembered.
    fn drives(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("Drives"))
    }

    fn memory(&self, base: &str) -> Option<memory::Memory> {
        let on = self.remember.load(Relaxed) && base.len() == 2;
        memory::Memory::of(&self.drives().filter(|_| on)?, base)
    }

    /// Tells the page how much room that takes.
    fn room(&self) {
        let bytes = self.drives().map_or(0, |folder| memory::room(&folder));
        self.tell("room", json!({ "bytes": bytes }));
    }

    /// Reads a drive or folder, shows it to `look` and keeps its names for
    /// searching. Gives nothing if it was stopped.
    fn read<T>(&self, base: &str, p: &Progress, look: impl FnOnce(&Index) -> T) -> Option<T> {
        // Listens from before the start, so nothing falls in between.
        let watch = watch::Watch::start(base);
        let table = self.admin && base.len() == 2 && scan::volume(base).1 == "NTFS";
        // What an administrator sees isn't left where any program can read it.
        let mut memory = if table { None } else { self.memory(base) };
        let recalled = memory.as_mut().is_some_and(|m| m.recall(p).is_some());
        if !recalled && (!table || mft::scan(base, p).is_err()) {
            for count in [&p.bytes, &p.files, &p.denied] {
                count.store(0, Relaxed);
            }
            scan::scan(base, p);
        }
        if p.stop.load(Relaxed) {
            return None;
        }
        let mut index = std::mem::take(&mut *p.index.lock().unwrap());
        let seen = look(&index);
        if let Some(memory) = memory.filter(|_| self.remember.load(Relaxed)) {
            memory.keep(&index, p);
        }
        index.finish();
        index.watch = watch;
        let mut indexes = self.indexes.lock().unwrap();
        let within = |inner: &str, outer: &str| {
            let (inner, outer) = (inner.to_lowercase(), outer.to_lowercase());
            inner == outer || inner.starts_with(&format!("{outer}\\"))
        };
        indexes.retain(|(_, old)| !within(&old.base, base));
        // A folder on a drive that is there already would be found twice.
        if !indexes.iter().any(|(_, old)| within(base, &old.base)) {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            indexes.push((NEXT.fetch_add(1, Relaxed) as u32, index));
            indexes.sort_by(|a, b| a.1.base.cmp(&b.1.base));
        }
        self.version.fetch_add(1, SeqCst);
        Some(seen)
    }

    /// Reads the names on every drive that hasn't been scanned yet.
    fn index_all(&self, p: &Progress) {
        for drive in scan::drives() {
            let known = self.indexes.lock().unwrap().iter().any(|(_, i)| i.base == drive.letter);
            if known || p.stop.load(Relaxed) {
                continue;
            }
            self.tell("indexing", json!({ "base": drive.letter }));
            self.watched(p, || self.read(&drive.letter, p, |_| ()));
        }
        self.tell("indexed", json!({ "stopped": p.stop.load(Relaxed) }));
    }

    /// Runs a search over all drives. Gives what was found, in order, up to
    /// `most`, and how much there is in all.
    fn matching(
        indexes: &[&Index],
        query: &Query,
        order: Order,
        back: bool,
        most: usize,
    ) -> (Vec<(u8, u32)>, usize, u64) {
        let mut hits = vec![];
        for (n, index) in indexes.iter().enumerate().take(26) {
            hits.extend(query.find(index).into_iter().map(|i| (n as u8, i)));
        }
        let at = |h: &(u8, u32)| (indexes[h.0 as usize], h.1 as usize);
        let counted = |(x, i): &(&Index, usize)| !x.folder(*i) && x.counts(*i);
        let bytes = hits.par_iter().map(at).filter(counted).map(|(x, i)| x.size(i)).sum();
        let total = hits.len();
        query::first(indexes, &mut hits, order, back, most);
        (hits, total, bytes)
    }

    fn search(&self, id: u64, text: &str, order: Order, back: bool, again: bool) {
        const SHOWN: usize = 400;
        let mut held = self.indexes.lock().unwrap();
        // Something else was typed while this one waited its turn.
        if self.search.load(SeqCst) != id {
            return;
        }
        if text.len() > 4000 {
            return self.tell("hits", json!({ "id": id, "hint": "That is too long to search for." }));
        }
        let query = match Query::read(text, query::now()) {
            Ok(query) => query,
            Err(hint) => return self.tell("hits", json!({ "id": id, "hint": hint })),
        };
        let mut missed = false;
        for (_, index) in held.iter_mut() {
            let (changed, lost) = index.catch_up();
            self.version.fetch_add(changed as u64, SeqCst);
            missed |= lost;
        }
        let this = Some((text.to_string(), order, back, self.version.load(SeqCst)));
        let mut answered = self.answered.lock().unwrap();
        if again && *answered == this {
            return self.tell("hits", json!({ "id": id, "same": true }));
        }
        *answered = this;
        drop(answered);
        let indexes: Vec<&Index> = held.iter().map(|(_, i)| i).collect();
        let (hits, total, bytes) = Self::matching(&indexes, &query, order, back, SHOWN);
        let shown: Vec<Value> = hits
            .iter()
            .map(|(n, i)| {
                let (index, i) = (indexes[*n as usize], *i as usize);
                json!({ "at": [held[*n as usize].0, i], "name": index.name(i), "place": index.place(i),
                        "size": index.size(i), "time": index.time(i), "folder": index.folder(i) })
            })
            .collect();
        let bases: Vec<&str> = indexes.iter().map(|i| i.base.as_str()).collect();
        self.tell(
            "hits",
            json!({ "id": id, "hits": shown, "total": total, "bytes": bytes, "bases": bases, "missed": missed }),
        );
    }

    fn hit(&self, (serial, i): (u32, u32)) -> Option<String> {
        let indexes = self.indexes.lock().unwrap();
        let (_, index) = indexes.iter().find(|(s, _)| *s == serial)?;
        let i = i as usize;
        (i < index.len() && !index.gone(i)).then(|| index.path(i))
    }

    /// Saves everything a search finds as a table for a spreadsheet.
    fn export(&self, text: &str, order: Order, back: bool) {
        let Ok(query) = Query::read(text, query::now()) else { return };
        let Some(file) = rfd::FileDialog::new()
            .set_title("Save this list")
            .set_parent(&Parent(self.window))
            .set_file_name("Files.csv")
            .add_filter("Table (CSV)", &["csv"])
            .save_file()
        else {
            return;
        };
        let held = self.indexes.lock().unwrap();
        let indexes: Vec<&Index> = held.iter().map(|(_, i)| i).collect();
        let (hits, total, _) = Self::matching(&indexes, &query, order, back, usize::MAX);
        // The mark at the start tells Excel that this is UTF-8.
        let mut table = String::from("\u{FEFF}Path,Bytes,Changed (UTC)\r\n");
        for (n, i) in hits {
            let (index, i) = (indexes[n as usize], i as usize);
            let path = index.path(i).replace('"', "\"\"");
            table += &format!("\"{path}\",{},{}\r\n", index.size(i), query::written(index.time(i)));
        }
        drop(held);
        let text = match std::fs::write(&file, table) {
            Ok(()) => format!("Saved {total} lines to {}.", file.display()),
            Err(e) => format!("That couldn't be saved. {e}"),
        };
        self.tell("message", json!({ "text": text }));
    }

    fn dupes(&self, p: &Progress) {
        self.index_all(p);
        let windows = format!("{}\\", system::windows_folder().to_lowercase());
        let mut paths = vec![];
        for (_, index) in self.indexes.lock().unwrap().iter_mut() {
            index.catch_up();
            self.version.fetch_add(1, SeqCst);
            for i in 1..index.len() {
                if index.gone(i) || index.folder(i) || index.size(i) < dupes::SMALLEST {
                    continue;
                }
                // Windows needs its copies, and the bin is on its way out.
                let lower = index.lower_path(i);
                if !lower.starts_with(&windows) && !lower.contains(":\\$recycle.bin\\") {
                    paths.push(index.path(i));
                }
            }
        }
        if p.stop.load(Relaxed) {
            return self.tell("dupes", json!({ "stopped": true }));
        }
        p.bytes.store(0, Relaxed);
        p.files.store(0, Relaxed);
        self.tell("comparing", json!({}));
        let mut same = self.watched(p, || dupes::find(paths, p));
        if p.stop.load(Relaxed) {
            return self.tell("dupes", json!({ "stopped": true }));
        }
        let extra: u64 = same.iter().map(|s| s.size * (s.paths.len() as u64 - 1)).sum();
        let total = same.len();
        same.truncate(300);
        self.tell("dupes", json!({ "groups": same, "total": total, "extra": extra }));
        *self.same.lock().unwrap() = same;
    }

    /// Works out whether these may be deleted and what that would mean, for the
    /// page to ask about.
    fn doom(&self, paths: Vec<String>, copies: Vec<String>, p: &Progress) {
        *self.doomed.lock().unwrap() = None;
        let about = json!({ "paths": paths[..paths.len().min(5)], "many": paths.len(), "copy": !copies.is_empty() });
        let tell = |more: Value| {
            let mut told = about.clone();
            told.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
            self.tell("doomed", told);
        };
        tell(json!({}));
        let checked = self.watched(p, || {
            let targets = delete::Fence::of_this_pc(self.data.as_deref()).check(&paths)?;
            let twin = |copy: &String| {
                dupes::find(vec![paths[0].clone(), copy.clone()], p).iter().any(|same| same.paths.len() == 2)
            };
            if !copies.is_empty() && !copies.iter().any(twin) && !p.stop.load(Relaxed) {
                return Err("The other copies have changed or are gone, so this one stays. Look for duplicates again.".into());
            }
            p.bytes.store(0, Relaxed);
            p.files.store(0, Relaxed);
            let was: Vec<Weight> = targets.iter().map(|t| delete::weigh(&t.path, p)).collect();
            let bin = delete::fits_bin(&targets);
            Ok::<_, String>((targets, was, bin))
        });
        if p.stop.load(Relaxed) {
            return self.tell("spared", json!({}));
        }
        match checked {
            Err(problem) => tell(json!({ "problem": problem })),
            Ok((targets, was, bin)) => {
                let list = |of: fn(&Target) -> &String| {
                    let mut all: Vec<&String> = targets.iter().map(of).filter(|t| !t.is_empty()).collect();
                    all.dedup();
                    all.truncate(3);
                    json!(all)
                };
                tell(json!({
                    "files": was.iter().map(|w| w.files).sum::<u64>(),
                    "bytes": was.iter().map(|w| w.bytes).sum::<u64>(),
                    "contents": targets.iter().all(|t| t.contents),
                    "notes": list(|t| &t.note),
                    "how": list(|t| &t.how),
                    "bin": bin,
                }));
                *self.doomed.lock().unwrap() = Some(Doomed { targets, was, copies });
            }
        }
    }

    fn delete(&self, bin: bool, p: &Progress) {
        // Taken, so it can't be done twice.
        let Some(Doomed { targets, was, copies }) = self.doomed.lock().unwrap().take() else { return };
        let length = |path: &std::path::Path| std::fs::metadata(path).map(|m| m.len()).ok();
        if !copies.is_empty() && !copies.iter().any(|c| length(&scan::long(c)) == length(&targets[0].path)) {
            let text = "The other copies are gone, so this one stays.";
            self.tell("spared", json!({}));
            return self.tell("message", json!({ "text": text }));
        }
        let tally = self.watched(p, || match bin {
            true => delete::to_bin(&targets, p).0,
            false => delete::for_good(&targets, p),
        });
        let now: Vec<Weight> = targets.iter().map(|t| delete::weigh(&t.path, &Progress::default())).collect();
        let sum = |all: &[Weight], of: fn(&Weight) -> u64| all.iter().map(of).sum::<u64>();
        let mut told = json!({
            "bin": bin,
            "bytes": sum(&was, |w| w.bytes).saturating_sub(sum(&now, |w| w.bytes)),
            "files": sum(&was, |w| w.files).saturating_sub(sum(&now, |w| w.files)),
            "in_use": tally.count(|t| &t.in_use),
            "denied": tally.count(|t| &t.denied),
            "other": tally.count(|t| &t.other),
            "no_bin": tally.count(|t| &t.no_bin),
            "stopped": p.stop.load(Relaxed),
            "done": now.iter().zip(&targets).all(|(n, t)| n.node.is_none() || (t.contents && n.files == 0)),
        });
        for (_, index) in self.indexes.lock().unwrap().iter_mut() {
            for target in &targets {
                index.look_again(&target.asked);
            }
        }
        self.version.fetch_add(1, SeqCst);

        let gone: Vec<String> =
            targets.iter().zip(&now).filter(|(_, n)| n.node.is_none()).map(|(t, _)| t.asked.to_lowercase()).collect();
        let mut lost = vec![];
        for (g, same) in self.same.lock().unwrap().iter_mut().enumerate() {
            for (n, path) in same.paths.iter_mut().enumerate().filter(|(_, p)| !p.is_empty()) {
                if gone.iter().any(|gone| delete::within(&path.to_lowercase(), gone)) {
                    path.clear();
                    lost.push([g, n]);
                }
            }
        }
        told["copies"] = json!(lost);

        if let Some(found) = self.found.lock().unwrap().as_mut() {
            let cuts: Vec<Value> = targets
                .iter()
                .zip(was.iter().zip(now))
                .filter_map(|(target, (was, now))| found.cut(&target.asked, was, now))
                .collect();
            if !cuts.is_empty() {
                found.explain();
                told["found"] = found.told();
                told["cuts"] = json!(cuts);
            }
        }
        self.tell("deleted", told);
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

impl Found {
    fn explain(&mut self) {
        let places = Places::of_this_pc(&self.base[..2]);
        let report = explain::sort(&self.root, &self.base, &places, &explain::load());
        (self.items, self.small) = (report.items, report.small_size);
    }

    /// What the page needs to know.
    fn told(&self) -> Value {
        let types: Vec<Value> = self
            .types
            .iter()
            .take(60)
            .map(|(name, size, files)| json!({ "name": name, "size": size, "files": files }))
            .collect();
        json!({
            "base": self.base,
            // Asked again: a scan takes a while and the drive is in use.
            "drive": scan::drive(&self.base[..2]),
            "whole": self.base.len() == 2,
            "items": self.items,
            "small": self.small,
            "counted": self.root.size,
            "files": self.root.files,
            "types": types,
        })
    }

    /// Takes out what was deleted. `now` is what is left of it. Returns where
    /// that was in the tree, and the new size and number of files of every
    /// folder on the way there. Gives nothing if it was somewhere else.
    fn cut(&mut self, path: &str, was: &Weight, now: Weight) -> Option<Value> {
        let (path, base) = (path.to_lowercase(), self.base.to_lowercase());
        if !delete::within(&path, &base) {
            return None;
        }
        let parts = explain::split(&path[base.len()..]);
        let left = now.node.is_some();
        self.root.cut(&parts, (was.bytes, was.files), now.node);

        for (types, more) in [(&was.types, false), (&now.types, true)] {
            for (name, size, files) in types {
                match self.types.iter_mut().find(|t| t.0 == *name) {
                    Some(t) if more => (t.1, t.2) = (t.1 + size, t.2 + files),
                    Some(t) => (t.1, t.2) = (t.1.saturating_sub(*size), t.2.saturating_sub(*files)),
                    None if more => self.types.push((name.clone(), *size, *files)),
                    None => {}
                }
            }
        }
        self.types.retain(|t| t.2 > 0);
        self.types.sort_by_key(|t| std::cmp::Reverse(t.1));

        let (mut at, mut node, mut trail) = (&self.root, vec![], vec![]);
        trail.push([at.size, at.files]);
        for name in &parts {
            // Of two with this name, one deleted earlier, the last one counts.
            let Some(i) = at.kids.iter().rposition(|k| k.name.to_lowercase() == *name) else { break };
            at = &at.kids[i];
            node.push(i);
            trail.push([at.size, at.files]);
        }
        let how = match (node.len() == parts.len(), left) {
            (true, false) => "gone",
            (true, true) => "new",
            // Too small to be in the tree by name.
            _ => "less",
        };
        Some(json!({ "node": node, "how": how, "trail": trail }))
    }
}

fn follow<'a>(root: &'a Node, node: &[usize]) -> Option<&'a Node> {
    node.iter().try_fold(root, |at, i| at.kids.get(*i))
}

/// The contents of one folder, largest first, for the folder tree. Each has its
/// number with it, because those that were deleted are left out.
fn kids(node: &Node) -> Value {
    const MOST: usize = 500;
    let mut all: Vec<(usize, &Node)> = node.kids.iter().enumerate().filter(|(_, k)| !k.gone).collect();
    // After a deletion the sizes may be out of order.
    all.sort_by_key(|(_, k)| std::cmp::Reverse(k.size));
    all.truncate(MOST);
    let shown: Vec<Value> = all
        .iter()
        .map(|(at, k)| {
            json!({ "at": at, "name": k.name, "size": k.size, "files": k.files, "file": k.is_file,
                    "open": !k.kids.is_empty() })
        })
        .collect();
    let size: u64 = all.iter().map(|(_, k)| k.size).sum();
    let files: u64 = all.iter().map(|(_, k)| k.files).sum();
    json!({ "shown": shown, "rest": node.size - size, "rest_files": node.files - files })
}

/// The folder as nested blocks, leaving out what would be too small to see:
/// [number, name, size, is file, [blocks inside]].
fn map(node: &Node, number: usize, smallest: u64, depth: usize) -> Value {
    let mut inside: Vec<(usize, &Node)> = match depth {
        ..14 => node.kids.iter().enumerate().filter(|(_, k)| k.size >= smallest).collect(),
        _ => vec![],
    };
    inside.sort_by_key(|(_, k)| std::cmp::Reverse(k.size));
    let inside: Vec<Value> = inside.into_iter().map(|(i, k)| map(k, i, smallest, depth + 1)).collect();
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
        "/search.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/search.js")),
        "/delete.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/delete.js")),
        "/update.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/update.js")),
        "/start.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/start.js")),
        "/map.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/map.js")),
        "/stack.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/stack.js")),
        "/motion.js" => ("text/javascript; charset=utf-8", include_bytes!("../ui/motion.js")),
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
    let admin = system::is_admin();
    if admin {
        // These could make the window load something else with these rights.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().to_uppercase().starts_with("WEBVIEW2_") {
                // Nothing else is running yet that could be reading them.
                unsafe { std::env::remove_var(name) };
            }
        }
    }
    let data = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Stowaway"));
    let settings: Settings = data
        .as_ref()
        .and_then(|d| std::fs::read(d.join("settings.json")).ok())
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    // Tried once only: on some PCs asking doesn't change anything.
    let again = std::env::args_os().any(|a| a == system::AGAIN);
    if settings.admin && !admin && !again && system::restart_as_admin().is_ok() {
        return;
    }

    let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();

    if let Some(data) = &data {
        update::tidy(&data.join("Update"));
    }

    let events = EventLoopBuilder::<Tell>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(if admin { "Stowaway (administrator)" } else { "Stowaway" })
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
        gives_way: AtomicBool::new(false),
        waiting: AtomicU64::new(0),
        progress: Mutex::default(),
        found: Mutex::default(),
        targets: Mutex::default(),
        moving: Mutex::default(),
        plan: Mutex::default(),
        indexes: Mutex::default(),
        search: AtomicU64::new(0),
        version: AtomicU64::new(0),
        answered: Mutex::default(),
        same: Mutex::default(),
        doomed: Mutex::default(),
        changes: Mutex::default(),
        admin,
        remember: AtomicBool::new(settings.remember),
        data: data.clone(),
    });

    // The two kinds of window can't share one browser folder.
    let mut context = WebContext::new(data.map(|d| if admin { d.join("Administrator") } else { d }));
    let known = json!({ "settings": settings, "admin": admin, "version": env!("CARGO_PKG_VERSION") });
    let ears = app.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_initialization_script(format!("window.known = {known};"))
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

    let show = events.create_proxy();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let _ = show.send_event(Tell::Show);
    });

    let mut closing = false;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &context;
        match event {
            Event::UserEvent(Tell::Page(message)) => {
                let _ = view.evaluate_script(&format!("receive({message})"));
            }
            Event::UserEvent(Tell::Look(dark)) => {
                paint_title_bar(handle, dark);
                window.set_visible(!closing);
            }
            Event::UserEvent(Tell::Show) => window.set_visible(!closing),
            Event::UserEvent(Tell::Quit)
            | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // A running job gets to stop tidily, with nothing left half done.
                app.progress.lock().unwrap().stop.store(true, Relaxed);
                window.set_visible(false);
                closing = true;
                let app = app.clone();
                std::thread::spawn(move || {
                    while app.busy.load(SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    // Not left to the window: closing its browser part can hang,
                    // and there is nothing left to save.
                    std::process::exit(0);
                });
            }
            _ => {}
        }
    });
}
