//! What happens when somebody presses something. The page can only send the
//! messages in `Ask`. It names things by their number in the last scan or search
//! and never by path, so it can't reach anything that wasn't scanned or picked
//! by the person using it.

use crate::delete::{self, Target, Weight};
use crate::found::{Found, follow, kids, map};
use crate::index::Index;
use crate::query::{self, Order, Query};
use crate::page::Told;
use crate::reader::Reader;
use crate::scan::{self, Progress, SEP};
use crate::settings::Settings;
use crate::startup::{self, Start};
use crate::tags::{self, Tags};
use crate::window::{self, Line, Tell};
#[cfg(windows)]
use crate::clock;
use crate::{compress, dupes, guard, history, memory, moving, system, update, watch};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Everything the page can ask for.
#[derive(Debug)]
pub enum Ask {
    Drives,
    Scan { drive: String },
    /// The same place once more.
    Again,
    ScanFolder,
    Stop,
    OpenItem { item: usize, path: usize },
    OpenNode { node: Vec<usize> },
    Kids { node: Vec<usize> },
    /// What an explained item is made of.
    Inside { item: usize },
    /// In about so many pieces.
    Map { node: Vec<usize>, pieces: u64 },
    /// What the scan doesn't know about a file.
    Peek { node: Vec<usize> },
    Tools,
    EmptyBin,
    #[cfg(windows)]
    Hibernation { to: String },
    #[cfg(windows)]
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
    /// Looks for files that are the same on these drives, or on all of them if
    /// there are none.
    Dupes { drives: Vec<String> },
    OpenSame { group: usize, path: usize },
    OpenChange { change: usize },
    /// All tags there are.
    Tags,
    /// Gives something a tag, or takes it away.
    Tag { what: Thing, tag: String, on: bool },
    Admin,
    /// A drive that is being scanned, but with administrator rights.
    Quicker { drive: String },
    Save(Settings),
    /// How Windows opens Stowaway, and what of it to change.
    Startup { start: Option<Start>, menu: Option<bool> },
    /// How much room the remembered drives take.
    Room,
    /// Is there a newer version? `now` is somebody pressing the button.
    Check { now: bool },
    Update,
}

/// Something on the page, by its number there.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    /// Everything an explained item is about, or one of its folders.
    Item(usize, Option<usize>),
    Node(Vec<usize>),
    Hits(Vec<(u32, u32)>),
    Same(usize, usize),
}

type Stamp = (u64, std::time::SystemTime);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Whether any of these isn't what it was.
fn changed(noted: &[(String, Stamp)]) -> bool {
    noted.iter().any(|(path, then)| stamp(&scan::long(path)) != Some(*then))
}

/// What somebody is being asked about, until they answer.
struct Doomed {
    targets: Vec<Target>,
    /// How much each of those holds.
    was: Vec<Weight>,
    /// For a duplicate, that one and another copy that was found to be the
    /// same, and how long each was and when it was changed then.
    copies: Vec<(String, Stamp)>,
}

/// How many groups of the same files are shown.
const MOST_SAME: usize = 300;

pub struct App {
    to: Line,
    window: isize,
    /// One scan or one change at a time.
    busy: AtomicBool,
    /// What is running only reads names for the search, so it makes way.
    gives_way: AtomicBool,
    /// That job is reading a drive or folder to show it.
    scanning: AtomicBool,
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
    /// The search that was answered last, the version it was for, and when.
    answered: Mutex<Option<((String, Order, bool, u64), Instant)>>,
    /// Those that have been deleted since have an empty path.
    same: Mutex<Vec<dupes::Same>>,
    same_before: Mutex<dupes::Seen>,
    doomed: Mutex<Option<Doomed>>,
    changes: Mutex<Vec<history::Change>>,
    tags: Mutex<Tags>,
    /// The copy of this program that reads drives as administrator, if the
    /// person wanted one.
    reader: Mutex<Option<Reader>>,
    /// Whether to ask for one at the first scan, and whether that was done.
    always: AtomicBool,
    asked: AtomicBool,
    /// What to look through as soon as the page is there.
    first: Mutex<Option<String>>,
    /// Nobody can come in any more.
    closing: AtomicBool,
    remember: AtomicBool,
    /// The program's own folder for settings. Any program of the same person
    /// can change what is in there.
    data: Option<PathBuf>,
}

/// Marks the app as busy until dropped, even if the work fails.
struct Busy(Arc<App>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.gives_way.store(false, SeqCst);
        self.0.scanning.store(false, SeqCst);
        self.0.busy.store(false, SeqCst);
        if std::thread::panicking() {
            self.0.tell("failed", json!({}));
        }
    }
}

impl App {
    pub fn new(to: Line, window: isize, settings: &Settings, first: Option<String>, data: Option<PathBuf>) -> App {
        App {
            to,
            window,
            busy: AtomicBool::new(false),
            gives_way: AtomicBool::new(false),
            scanning: AtomicBool::new(false),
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
            same_before: Mutex::default(),
            doomed: Mutex::default(),
            changes: Mutex::default(),
            tags: Mutex::default(),
            reader: Mutex::default(),
            always: AtomicBool::new(settings.admin),
            asked: AtomicBool::new(false),
            first: Mutex::new(first),
            closing: AtomicBool::new(false),
            remember: AtomicBool::new(settings.remember),
            data,
        }
    }

    /// Whether it is ending, and so nothing new can begin.
    pub fn closing(&self) -> bool {
        self.closing.load(SeqCst)
    }

    /// Ends the program once what is running has stopped, tidily and with
    /// nothing left half done.
    pub fn close(self: &Arc<Self>) {
        self.closing.store(true, SeqCst);
        self.progress.lock().unwrap().stop.store(true, Relaxed);
        let app = self.clone();
        std::thread::spawn(move || {
            while app.busy.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
            // Not left to the window, because there is nothing left to save.
            std::process::exit(0);
        });
    }

    fn tell(&self, what: &str, mut data: Value) {
        data["tell"] = what.into();
        self.to.send(Tell::Page(honest(data.to_string())));
    }

    /// Runs work away from the window, unless something is already running.
    fn work(self: &Arc<Self>, job: impl FnOnce(&Arc<App>, Arc<Progress>) + Send + 'static) {
        if !self.busy.swap(true, SeqCst) {
            return self.start(job);
        }
        let app = self.clone();
        let refuse = |app: &App| {
            let text = "Stowaway is still working on something else. Wait for it or stop it first.";
            app.tell("message", json!({ "text": text, "busy": true }));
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

    pub fn handle(self: &Arc<Self>, ask: Ask) {
        match ask {
            Ask::Drives => {
                self.aside(|app| app.tell("drives", json!({ "drives": scan::drives() })));
                if guard::sees_all() {
                    self.tell("admin", json!({ "on": true }));
                }
                // The page is there now.
                if let Some(place) = self.first.lock().unwrap().take() {
                    self.look_at(place);
                }
            }
            Ask::Scan { drive } => self.work(move |app, p| {
                if scan::drives().iter().any(|d| d.letter == drive) {
                    app.scan(&drive, &p);
                } else {
                    app.tell("message", json!({ "text": format!("{} isn't there any more.", scan::called(&drive)) }));
                    app.tell("drives", json!({ "drives": scan::drives() }));
                }
            }),
            Ask::Again => {
                let base = self.found.lock().unwrap().as_ref().map(|found| found.base.clone());
                if let Some(base) = base {
                    self.look_at(base);
                }
            }
            Ask::ScanFolder => self.work(|app, p| {
                let Some(folder) = app.pick("Choose a folder to look through") else { return };
                let folder = folder.to_string_lossy().into_owned();
                if let Some(problem) = scan::problem_with(&folder) {
                    return app.tell("message", json!({ "text": problem }));
                }
                app.scan(&folder, &p);
            }),
            Ask::Stop => self.progress.lock().unwrap().stop.store(true, Relaxed),
            Ask::OpenItem { item, path } => {
                let found = self.found.lock().unwrap();
                let item = found.as_ref().and_then(|f| f.item(item));
                if let Some(path) = item.and_then(|i| i.paths.get(path)) {
                    system::show(path);
                }
            }
            Ask::OpenNode { node } => {
                if let Some((path, _)) = self.path_of(&node) {
                    system::show(&path);
                }
            }
            Ask::Kids { node } => {
                let found = self.found.lock().unwrap();
                if let Some(at) = found.as_ref().and_then(|f| follow(&f.root, &node)) {
                    self.tell("kids", json!({ "node": node, "kids": kids(at) }));
                }
            }
            Ask::Inside { item } => self.aside(move |app| {
                let found = app.found.lock().unwrap();
                if let Some(told) = found.as_ref().and_then(|f| f.inside(item)) {
                    app.tell("inside", told);
                }
            }),
            Ask::Map { node, pieces } => self.aside(move |app| {
                let map = {
                    let found = app.found.lock().unwrap();
                    found.as_ref().and_then(|f| follow(&f.root, &node)).map(|at| map(at, at.size / pieces.max(1)))
                };
                if let Some(map) = map {
                    app.to.send(Tell::Map(Box::new(Told::Map { node, map })));
                }
            }),
            // The drive may have to wake up first.
            Ask::Peek { node } => self.aside(move |app| {
                let meta = app.path_of(&node).and_then(|(path, _)| std::fs::symlink_metadata(scan::long(&path)).ok());
                if let Some(meta) = meta.filter(|meta| meta.is_file()) {
                    let time = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs());
                    app.tell("peek", json!({ "node": node, "time": time, "full": meta.len() }));
                }
            }),
            // Asks Windows about the bin and page file, which can be slow.
            Ask::Tools => self.aside(|app| app.tools(None)),
            Ask::EmptyBin => self.work(|app, _| app.tools(system::empty_bin(app.window).err())),
            #[cfg(windows)]
            Ask::Hibernation { to } => {
                let to = match to.as_str() {
                    "off" => system::Hibernation::Off,
                    "reduced" => system::Hibernation::Reduced,
                    "full" => system::Hibernation::Full,
                    _ => return,
                };
                self.work(move |app, _| app.tools(system::set_hibernation(to).err()));
            }
            #[cfg(windows)]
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
                    let item = found.as_ref().and_then(|f| f.item(item));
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
                    match found.as_ref().and_then(|f| f.item(item)) {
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
                        let to = delete::plain(&plan.to);
                        app.tell("move_to", json!({ "to": to, "link": moving::can_link(&plan), "open": !moving::keeps_rules(&plan) }));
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
                        // With a link the old path still leads there.
                        if !link && let Some(from) = app.moving.lock().unwrap().as_ref() {
                            let tags = app.tags(|tags| tags.follow(&delete::plain(from), &moved.to));
                            app.tell("tags", json!({ "tags": tags }));
                        }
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
                if show || guard::elevated() {
                    system::show(&path);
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
                    match (found.as_ref().and_then(|f| f.item(item)), path) {
                        (Some(i), None) => i.paths.clone(),
                        (Some(i), Some(n)) if n < i.paths.len() => vec![i.paths[n].clone()],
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
            Ask::Dupes { drives } => self.work(move |app, p| app.dupes(&drives, &p)),
            Ask::OpenSame { group, path } => {
                let same = self.same.lock().unwrap();
                if let Some(path) = same.get(group).and_then(|g| g.paths.get(path)).filter(|p| !p.is_empty()) {
                    system::show(path);
                }
            }
            Ask::OpenChange { change } => {
                if let Some(change) = self.changes.lock().unwrap().get(change) {
                    system::show(&change.path);
                }
            }
            Ask::Tags => self.aside(|app| {
                let tags = app.tags(|_| ());
                app.tell("tags", json!({ "tags": tags }));
            }),
            Ask::Tag { what, tag, on } => self.aside(move |app| {
                let paths = app.paths_of(what);
                let mut full = false;
                let tags = app.tags(|tags| {
                    for path in &paths {
                        if on { full |= !tags.put(path, &tag) } else { tags.take(path, &tag) }
                    }
                });
                if full && tags::clean(&tag).is_some() {
                    app.tell("message", json!({ "text": "That has as many tags as it can have. Take one away first." }));
                }
                app.tell("tags", json!({ "tags": tags }));
            }),
            Ask::Admin => self.work(|app, _| {
                let mut reader = app.reader.lock().unwrap();
                if reader.is_none() {
                    app.start_reader(&mut reader);
                }
            }),
            Ask::Quicker { drive } => {
                let app = self.clone();
                // The scan goes on until Windows has said yes.
                std::thread::spawn(move || {
                    let mut reader = app.reader.lock().unwrap();
                    if reader.is_none() {
                        app.start_reader(&mut reader);
                    }
                    if reader.is_none() {
                        return;
                    }
                    drop(reader);
                    if app.scanning.load(SeqCst) {
                        app.gives_way.store(true, SeqCst);
                    }
                    app.work(move |app, p| app.scan(&drive, &p));
                });
            }
            Ask::Room => self.aside(App::room),
            Ask::Check { now } => self.aside(move |app| app.check(now)),
            Ask::Update => self.work(|app, p| app.update(&p)),
            Ask::Save(settings) => {
                self.always.store(settings.admin, SeqCst);
                let was = self.remember.swap(settings.remember, SeqCst);
                if was && !settings.remember {
                    self.aside(|app| {
                        if let Some(folder) = app.drives() {
                            let _ = guard::as_user(|| memory::forget(&folder));
                        }
                        app.room();
                    });
                }
                if let Some(data) = &self.data {
                    settings.save(data);
                }
            }
            Ask::Startup { start, menu } => self.aside(move |app| app.startup(start, menu)),
        }
    }

    /// Changes the tags and gives all of them.
    fn tags(&self, how: impl FnOnce(&mut Tags)) -> Tags {
        let Some(data) = &self.data else { return Tags::default() };
        // One after the other.
        let mut tags = self.tags.lock().unwrap();
        match Tags::change(data, how) {
            Ok(changed) if changed != *tags => {
                *tags = changed;
                // A search for a tag may find something else now.
                self.version.fetch_add(1, SeqCst);
            }
            Ok(_) => {}
            Err(e) => self.tell("message", json!({ "text": format!("Your tags were left as they are, because something went wrong with the file they are in. {e}") })),
        }
        tags.clone()
    }

    fn paths_of(&self, what: Thing) -> Vec<String> {
        match what {
            Thing::Item(item, path) => {
                let found = self.found.lock().unwrap();
                let Some(item) = found.as_ref().and_then(|f| f.item(item)) else { return vec![] };
                match path {
                    Some(n) => item.paths.get(n).cloned().into_iter().collect(),
                    None => item.paths.clone(),
                }
            }
            Thing::Node(node) => self.path_of(&node).map(|(path, _)| path).into_iter().collect(),
            Thing::Hits(at) => at.into_iter().filter_map(|at| self.hit(at)).collect(),
            Thing::Same(group, n) => {
                let same = self.same.lock().unwrap();
                same.get(group).and_then(|g| g.paths.get(n)).filter(|p| !p.is_empty()).cloned().into_iter().collect()
            }
        }
    }

    fn pick(&self, title: &str) -> Option<PathBuf> {
        window::pick_folder(self.window, title)
    }

    fn scan(&self, base: &str, p: &Progress) {
        let base = scan::real(base);
        let whole = scan::whole(&base);
        let drive = scan::drive(scan::drive_of(&base));
        // Somebody who said no to that before means it.
        let quicker = Reader::can(&base) && !self.asked.load(SeqCst) && !self.always.load(SeqCst);
        self.tell("scanning", json!({ "base": base, "drive": drive, "whole": whole, "quicker": quicker }));
        self.scanning.store(true, SeqCst);
        let read = self.watched(p, || self.read(&base, p, |index, all| (index.tree(), index.types(), all)));
        self.scanning.store(false, SeqCst);
        let Some((root, types, all)) = read else {
            // Nobody has to choose again if the next one is about to begin.
            if self.waiting.load(SeqCst) == 0 {
                self.tell("stopped", json!({}));
            }
            return;
        };
        let compared = match &self.data {
            // What only an administrator may see isn't written down where any
            // program can read it, and so there is nothing to compare it with.
            Some(data) if whole && (!all || cfg!(target_os = "macos")) => {
                let kept = drive.as_ref().map(scan::kept_as);
                kept.and_then(|what| history::compare(&data.join("Sizes"), &what, &base, &root, query::now()))
            }
            _ => None,
        };
        let (since, changes) = compared.map_or((None, vec![]), |(time, list)| (Some(time), list));
        let mut found = Found { base, root, items: vec![], small: 0, types };
        found.explain();
        let mut told = found.told();
        told["denied"] = json!(p.denied.load(Relaxed));
        told["since"] = json!(since);
        told["all"] = json!(all);
        told["changes"] = json!(changes);
        self.tell("found", told);
        *self.changes.lock().unwrap() = changes;
        let old = self.found.lock().unwrap().replace(found);
        self.tell("ready", json!({}));
        // Clearing away a large tree takes a moment, so nobody waits for it.
        drop(old);
        system::give_back();
    }

    /// Looks for a newer version. Unless somebody asked, once a day will do and
    /// nobody has to hear that it didn't work.
    fn check(&self, now: bool) {
        let Some(data) = &self.data else { return };
        if !now && let Some(version) = update::Asked::load(data).newer() {
            self.tell("update", json!({ "version": update::written(version) }));
        }
        match update::look(data, now) {
            Some(Ok(release)) => {
                let newer = release.version > update::mine();
                let version = newer.then(|| update::written(release.version));
                self.tell("update", json!({ "version": version, "notes": release.notes, "size": release.size, "asked": now }));
            }
            Some(Err(problem)) if now => self.tell("update", json!({ "problem": problem, "asked": now })),
            _ => {}
        }
        #[cfg(windows)]
        if !now && Settings::load(data).notify && let Some(version) = update::to_mention(data) {
            self.to.send(Tell::Newer(update::written(version)));
        }
    }

    /// On a Mac, getting the newest version is left to the person.
    #[cfg(target_os = "macos")]
    fn update(&self, _: &Progress) {
        system::open_page(update::PAGE);
    }

    /// Downloads and installs the newest version.
    #[cfg(windows)]
    fn update(&self, p: &Progress) {
        let Some(data) = &self.data else { return };
        let _mine = update::FOLDER.lock();
        let all = || {
            let release = update::newest(true)?;
            if release.version <= update::mine() {
                return Err("This is the newest version already.".to_string());
            }
            self.tell("updating", json!({ "size": release.size }));
            let folder = data.join("Update");
            let setup = self.watched(p, || update::download(&release, &folder, p))?;
            self.tell("updating", json!({ "ready": true }));
            // The setup can't replace a program that is still open.
            if let Some(reader) = self.reader.lock().unwrap().take() {
                reader.end();
                self.tell("admin", json!({ "on": false }));
            }
            clock::stop();
            let done = setup.run(&p.stop);
            if done == Ok(true) {
                return Ok(update::written(release.version));
            }
            if startup::now() == Start::Clock {
                clock::start();
            }
            // Nobody needs it any more.
            update::tidy(&folder);
            done.and(Err("The update wasn't installed. Stowaway carries on as it was.".to_string()))
        };
        self.tell("updated", match all() {
            Ok(version) => json!({ "version": version }),
            Err(problem) => json!({ "problem": problem }),
        });
    }

    /// Changes how Windows opens Stowaway, and says how it is now.
    fn startup(&self, start: Option<Start>, menu: Option<bool>) {
        let done = start.map_or(Ok(()), startup::set).and_then(|()| menu.map_or(Ok(()), startup::set_menu));
        let now = startup::now();
        #[cfg(windows)]
        match start {
            Some(_) if now == Start::Clock => clock::start(),
            Some(_) => clock::stop(),
            None => {}
        }
        let problem = done.err().map(|e| format!(here!("Windows didn't save that. {}", "That couldn't be saved. {}"), e));
        self.tell("startup", json!({ "start": now, "menu": startup::in_menu(), "problem": problem }));
    }

    /// Scans a folder or drive that didn't come from the page.
    pub fn look_at(self: &Arc<Self>, place: String) {
        self.work(move |app, p| app.scan(&place, &p));
    }

    /// Where the drives are remembered.
    fn drives(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("Drives"))
    }

    fn memory(&self, base: &str) -> Option<memory::Memory> {
        let on = self.remember.load(Relaxed) && scan::whole(base);
        memory::Memory::of(&self.drives().filter(|_| on)?, base)
    }

    /// Tells the page how much room that takes.
    fn room(&self) {
        let bytes = self.drives().map_or(0, |folder| memory::room(&folder));
        self.tell("room", json!({ "bytes": bytes }));
    }

    /// Asks Windows for administrator rights to read drives with.
    fn start_reader(&self, reader: &mut Option<Reader>) {
        self.asked.store(true, SeqCst);
        match Reader::start() {
            Ok(new) => {
                *reader = Some(new);
                self.tell("admin", json!({ "on": true }));
            }
            Err(text) => self.tell("admin", json!({ "on": false, "text": text })),
        }
    }

    /// Reads a whole drive with administrator rights, if the person wanted
    /// that. Says no if it has to be read the usual way.
    fn read_all(&self, base: &str, p: &Progress) -> bool {
        if !Reader::can(base) {
            return false;
        }
        let mut reader = self.reader.lock().unwrap();
        // Once is enough: somebody who says no means it.
        if reader.is_none() && self.always.load(SeqCst) && !self.asked.load(SeqCst) {
            self.start_reader(&mut reader);
        }
        let Some(there) = reader.as_mut() else { return false };
        there.scan(base, p).unwrap_or_else(|_| {
            *reader = None;
            self.tell("admin", json!({ "on": false, "text": "The part of Stowaway that had administrator rights has stopped, so it scans without them." }));
            false
        })
    }

    /// Reads a drive or folder, shows it to `look` and keeps its names for
    /// searching. `look` also hears whether that was with administrator
    /// rights. Gives nothing if it was stopped.
    fn read<T>(&self, base: &str, p: &Progress, look: impl FnOnce(&Index, bool) -> T) -> Option<T> {
        // Listens from before the start, so nothing falls in between.
        let watch = watch::Watch::start(base);
        let all = self.read_all(base, p);
        // What an administrator sees isn't left where any program can read it.
        let mut memory = if all { None } else { self.memory(base) };
        let recalled = memory.as_mut().is_some_and(|m| m.recall(p).is_some());
        if !all && !recalled {
            for count in [&p.bytes, &p.files, &p.denied] {
                count.store(0, Relaxed);
            }
            scan::scan(base, p);
        }
        if p.stop.load(Relaxed) {
            return None;
        }
        let mut index = std::mem::take(&mut *p.index.lock().unwrap());
        let seen = look(&index, all || guard::sees_all());
        if let Some(memory) = memory.filter(|_| self.remember.load(Relaxed)) {
            memory.keep(&index, p);
        }
        index.finish();
        index.watch = watch;
        let mut indexes = self.indexes.lock().unwrap();
        let within = |inner: &str, outer: &str| scan::within(&inner.to_lowercase(), &outer.to_lowercase());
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
        self.index(scan::drives(), p);
    }

    /// Those that have nothing to do with each other are read at the same time.
    /// Ones with moving parts could be two halves of the same disk, so they wait
    /// for each other.
    fn index(&self, mut drives: Vec<scan::Drive>, p: &Progress) {
        let known = |drive: &scan::Drive| self.indexes.lock().unwrap().iter().any(|(_, i)| i.base == drive.letter);
        drives.retain(|drive| !known(drive));
        if !drives.is_empty() && !p.stop.load(Relaxed) {
            let names: Vec<String> = drives.iter().map(|drive| scan::called(&drive.letter)).collect();
            self.tell("indexing", json!({ "base": names.join(" and ") }));
            let (quick, slow): (Vec<_>, Vec<_>) = drives.into_iter().partition(|drive| scan::is_quick(&drive.letter));
            let lanes: Vec<Vec<scan::Drive>> = quick.into_iter().map(|drive| vec![drive]).chain([slow]).filter(|lane| !lane.is_empty()).collect();
            self.watched(p, || self.read_lanes(&lanes, p));
        }
        self.tell("indexed", json!({ "stopped": p.stop.load(Relaxed) }));
    }

    fn read_lanes(&self, lanes: &[Vec<scan::Drive>], p: &Progress) {
        let own: Vec<Progress> = lanes.iter().map(|_| Progress::default()).collect();
        std::thread::scope(|scope| {
            let all: Vec<_> = lanes
                .iter()
                .zip(&own)
                .map(|(lane, own)| {
                    // Folders can be nested deeply, so this gets plenty of stack.
                    let job = move || lane.iter().take_while(|_| !own.stop.load(Relaxed)).for_each(|drive| _ = self.read(&drive.letter, own, |_, _| ()));
                    std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, job)
                })
                .collect();
            while all.iter().flatten().any(|one| !one.is_finished()) {
                let sum = |of: fn(&Progress) -> &AtomicU64| own.iter().map(|one| of(one).load(Relaxed)).sum::<u64>();
                p.bytes.store(sum(|one| &one.bytes), Relaxed);
                p.files.store(sum(|one| &one.files), Relaxed);
                if p.stop.load(Relaxed) {
                    own.iter().for_each(|one| one.stop.store(true, Relaxed));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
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
        /// Something changes on the first drive all the time, and nobody is
        /// looking while they do something else.
        const AWAY: Duration = Duration::from_secs(15);
        let mut held = self.indexes.lock().unwrap();
        // Something else was typed while this one waited its turn.
        if self.search.load(SeqCst) != id {
            return;
        }
        if text.len() > 4000 {
            return self.tell("hits", json!({ "id": id, "hint": "That is too long to search for." }));
        }
        let query = match Query::read(text, query::now()) {
            Ok(query) => query.tagged(&self.tags.lock().unwrap()),
            Err(hint) => return self.tell("hits", json!({ "id": id, "hint": hint })),
        };
        let mut answered = self.answered.lock().unwrap();
        let just = answered.as_ref().is_some_and(|((words, o, b, _), at)| words == text && (*o, *b) == (order, back) && at.elapsed() < AWAY);
        if again && just && !window::in_front(self.window) {
            return self.tell("hits", json!({ "id": id, "same": true }));
        }
        let mut missed = false;
        for (_, index) in held.iter_mut() {
            let (changed, lost) = index.catch_up();
            self.version.fetch_add(changed as u64, SeqCst);
            missed |= lost;
        }
        let this = (text.to_string(), order, back, self.version.load(SeqCst));
        if again && answered.as_ref().is_some_and(|(before, _)| *before == this) {
            return self.tell("hits", json!({ "id": id, "same": true }));
        }
        *answered = Some((this, Instant::now()));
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
        let query = query.tagged(&self.tags.lock().unwrap());
        let Some(file) = window::pick_table(self.window, "Save this list", "Files.csv") else { return };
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
        // Not as administrator: somebody could have put a link there.
        let text = match guard::as_user(|| std::fs::write(&file, table)).flatten() {
            Ok(()) => format!("Saved {total} lines to {}.", file.display()),
            Err(e) => format!("That couldn't be saved. {e}"),
        };
        self.tell("message", json!({ "text": text }));
    }

    /// Looks through these drives, or through all of them.
    fn dupes(&self, letters: &[String], p: &Progress) {
        let wanted = |letter: &str| letters.is_empty() || letters.iter().any(|one| one == letter);
        let drives: Vec<_> = scan::drives().into_iter().filter(|drive| wanted(&drive.letter)).collect();
        self.index(drives, p);
        let not_ours = scan::not_ours();
        let mut paths = vec![];
        for (_, index) in self.indexes.lock().unwrap().iter_mut().filter(|(_, index)| wanted(scan::drive_of(&index.base))) {
            index.catch_up();
            self.version.fetch_add(1, SeqCst);
            for i in 1..index.len() {
                if index.gone(i) || index.folder(i) || index.size(i) < dupes::SMALLEST {
                    continue;
                }
                // The system needs its copies, and the bin is on its way out.
                if !not_ours(&index.lower_path(i)) {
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
        // Those that are the same are shown as they are found, but not each of
        // them by itself when there are many.
        let so_far = Mutex::new((Vec::new(), Instant::now()));
        let news = |news: dupes::News| match news {
            dupes::News::Bytes(bytes) => self.tell("comparing", json!({ "bytes": bytes })),
            dupes::News::Found(same) => {
                let (all, last) = &mut *so_far.lock().unwrap();
                all.push(same.clone());
                if all.len() == 1 || last.elapsed() > Duration::from_millis(400) {
                    *last = Instant::now();
                    self.tell_same(all, "more", true);
                }
            }
        };
        let mut same = self.watched(p, || dupes::find(paths, &mut self.same_before.lock().unwrap(), p, news));
        self.tell_same(&mut same, "stopped", p.stop.load(Relaxed));
        same.truncate(MOST_SAME);
        *self.same.lock().unwrap() = same;
    }

    fn tell_same(&self, same: &mut [dupes::Same], how: &str, so: bool) {
        dupes::in_order(same);
        let extra: u64 = same.iter().map(dupes::Same::extra).sum();
        let shown = &same[..same.len().min(MOST_SAME)];
        self.tell("dupes", json!({ "groups": shown, "total": same.len(), "extra": extra, how: so }));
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
                dupes::find(vec![paths[0].clone(), copy.clone()], &mut dupes::Seen::default(), p, |_| ()).iter().any(|same| same.paths.len() == 2)
            };
            // Noted before comparing, so that no later change is missed.
            let noted = |path: &String| Some((path.clone(), stamp(&scan::long(path))?));
            let same = copies.iter().find_map(|c| {
                let both = vec![noted(&paths[0])?, noted(c)?];
                twin(c).then_some(both)
            });
            if !copies.is_empty() && same.is_none() && !p.stop.load(Relaxed) {
                return Err("The other copies have changed or are gone, so this one stays. Look for duplicates again.".into());
            }
            p.bytes.store(0, Relaxed);
            p.files.store(0, Relaxed);
            let was: Vec<Weight> = targets.iter().map(|t| delete::weigh(&t.path, p)).collect();
            let bin = delete::fits_bin(&targets);
            Ok::<_, String>((targets, was, bin, same.unwrap_or_default()))
        });
        if p.stop.load(Relaxed) {
            return self.tell("spared", json!({}));
        }
        match checked {
            Err(problem) => tell(json!({ "problem": problem })),
            Ok((targets, was, bin, copies)) => {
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
        if changed(&copies) {
            let text = "One of the two copies has changed since they were compared, so both stay. Look for duplicates again.";
            self.tell("spared", json!({}));
            return self.tell("message", json!({ "text": text }));
        }
        let tally = self.watched(p, || match bin {
            true => delete::to_bin(&targets, p).0,
            false => delete::for_good(&targets, p),
        });
        let now: Vec<Weight> = targets.iter().map(|t| delete::weigh(&t.path, &Progress::default())).collect();
        // From the bin it can still come back, tags and all.
        if !bin {
            let tags = self.tags(|tags| {
                for (target, _) in targets.iter().zip(&now).filter(|(_, n)| n.node.is_none()) {
                    tags.forget(&target.asked);
                }
            });
            self.tell("tags", json!({ "tags": tags }));
        }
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
                if gone.iter().any(|gone| scan::within(&path.to_lowercase(), gone)) {
                    path.clear();
                    lost.push([g, n]);
                }
            }
        }
        told["copies"] = json!(lost);
        told["gone"] = json!(gone);

        if let Some(found) = self.found.lock().unwrap().as_mut() {
            let cuts: Vec<Value> = targets
                .iter()
                .zip(was.iter().zip(now))
                .filter_map(|(target, (was, now))| found.cut(&target.asked, was, now))
                .collect();
            if !cuts.is_empty() {
                found.explain_again();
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
                // Where they really are, in case there was a link on the way.
                let paths: Vec<String> = targets.iter().map(|path| delete::plain(path)).collect();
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
                // Where it really is, in case there was a link on the way.
                self.tell("move_from", json!({ "from": delete::plain(&real), "files": files, "bytes": bytes }));
                *self.moving.lock().unwrap() = Some(real);
            }
            Err(text) => self.tell("move_from", json!({ "from": path, "problem": text })),
        }
    }

    /// The full path of a node that is still there, and whether it is a file.
    fn path_of(&self, node: &[usize]) -> Option<(String, bool)> {
        let found = self.found.lock().unwrap();
        let found = found.as_ref()?;
        let (mut at, mut path) = (&found.root, found.base.clone());
        for i in node {
            at = at.kids.get(*i)?;
            path = format!("{path}{SEP}{}", at.name);
        }
        (!at.gone).then_some((path, at.is_file))
    }
}

/// A name can have marks in it that make Windows show it back to front, so that
/// `photo\u{202E}gpj.exe` looks like a picture. This shows where they are.
pub fn honest(text: String) -> String {
    let marks = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if text.contains(marks) { text.replace(marks, "\u{FFFD}") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_pretend_to_be_another() {
        assert_eq!(honest("photo\u{202E}gpj.exe".into()), "photo\u{FFFD}gpj.exe");
        assert_eq!(honest("שלום é 日本.txt".into()), "שלום é 日本.txt");
    }

    /// cargo test --release where_the_time_goes -- --ignored --nocapture
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn where_the_time_goes() {
        use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
        let memory_used = || unsafe {
            let mut all: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut all as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
            all.PrivateUsage >> 20
        };
        use std::time::Instant;
        let folder = std::env::temp_dir().join("stowaway-time-test");
        for drive in scan::drives().iter().filter(|d| d.fixed) {
            let letter = drive.letter.as_str();
            let p = Progress::default();
            for round in ["first", "again", "once more"] {
                let all = Instant::now();
                let mut last = Instant::now();
                let mut step = |what: &str| {
                    if round != "again" {
                        println!("{letter} {round}: {what} {:.0?}, {} MB", last.elapsed(), memory_used());
                    }
                    last = Instant::now();
                };
                let mut memory = memory::Memory::of(&folder, letter).unwrap();
                if memory.recall(&p).is_none() {
                    scan::scan(letter, &p);
                }
                step("read");
                let mut index = std::mem::take(&mut *p.index.lock().unwrap());
                let root = index.tree();
                step("tree");
                let types = index.types();
                step("types");
                memory.keep(&index, &p);
                step("keep");
                index.finish();
                step("finish");
                history::compare(&folder.join("Sizes"), "X", letter, &root, query::now());
                step("compare");
                let mut found = Found { base: letter.into(), root, items: vec![], small: 0, types };
                found.explain();
                step("explain");
                let told = found.told().to_string();
                step("told");
                let _ = kids(&found.root).to_string();
                let _ = map(&found.root, found.root.size / 60_000);
                step("map");
                drop(found);
                step("clear the tree");
                system::give_back();
                step("give back");
                println!("{letter} {round}: ALL {:.0?}, {} letters\n", all.elapsed(), told.len());
                if round == "once more" {
                    for text in ["a", "setup", "*.dll size:>1mb", "old:6m video:", "path:downloads", ""] {
                        let start = Instant::now();
                        let query = Query::read(text, query::now()).unwrap();
                        let (_, total, _) = App::matching(&[&index], &query, query::Order::Size, true, 400);
                        println!("{letter} search {text:?}: {total} in {:.1?}", start.elapsed());
                    }
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
