//! The pages of the window: what is on them, and what happens when somebody
//! presses something. They ask the program for things (`Ask`) and hear back
//! (`Told`). A page is written down anew whenever something has changed.

mod bits;
mod changes;
mod copies;
mod delete;
#[cfg(test)]
pub mod demo;
pub mod icons;
mod inside;
mod map;
mod news;
mod paints;
mod peek;
mod pieces;
mod search;
mod settings;
mod slate;
mod space;
mod stack;
mod storage;
mod tags;
mod told;
#[cfg(test)]
mod tour;
mod tree;

pub use map::type_of;
pub use told::{Block, Moved, Outcome, Told};

use crate::app::Ask;
use crate::scan::Drive;
use crate::settings::{Colour as Wish, Finish, Look, Motion, Settings};
use crate::startup::Start;
use crate::ui::colour::{DARK, GLASS_DARK, GLASS_LIGHT, LIGHT, Slate};
use crate::ui::el::{El, Id, Parts, Place, col, drawn, icon, id, layers, row, text};
use crate::ui::motion::{Curve, LONG, Play, Pose};
use crate::ui::shape::{Point, Rect};
use crate::ui::text::Font;
use crate::ui::{BAR, Key, Mods, Ui};
use bits::p;
use std::rc::Rc;
use told::Found;

/// Which page is open.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum At {
    Storage,
    Search,
    Changes,
    Copies,
    Space,
    Settings,
}

const MENU: [(At, &str, &str); 6] = [
    (At::Storage, icons::LAYERS, "Storage"),
    (At::Search, icons::SEARCH, "Search"),
    (At::Changes, icons::GROW, "Changes"),
    (At::Copies, icons::COPIES, "Duplicates"),
    (At::Space, icons::SQUEEZE, "Free up space"),
    (At::Settings, icons::SETTINGS, "Settings"),
];

/// How wide the menu is, and how far a page keeps from its edges.
const ASIDE: f32 = 88.0;
const EDGE: f32 = 26.0;

/// What Windows is set to, for whoever wants the same.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Windows {
    pub dark: bool,
    /// Nothing should move.
    pub still: bool,
}

pub struct Page {
    pub ui: Ui,
    /// The keys that are held, and which press of a double-click this is.
    pub mods: Mods,
    pub clicks: u32,
    ask: Box<dyn Fn(Ask)>,
    windows: Windows,
    settings: Settings,
    at: At,
    /// What is said above the page, and whether it is about waiting for
    /// something else.
    message: String,
    waits: bool,
    drives: Option<Vec<Drive>>,
    /// A scan is about to start by itself.
    opening: bool,
    scan: Option<storage::Scan>,
    found: Option<Rc<Found>>,
    /// Folders can be opened.
    ready: bool,
    /// Whether the part that reads drives has administrator rights, and which
    /// drive to scan once it does.
    admin: bool,
    again: Option<String>,
    pours: storage::Pours,
    piles: space::Piles,
    mixing: paints::Mixing,
    cut: storage::Cut,
    tree: Option<tree::Tree>,
    pop: Option<inside::Pop>,
    asking: Option<delete::Asking>,
    /// Goes up with every question, so that a late one isn't shown.
    questions: u32,
    find: search::Find,
    copies: copies::Copies,
    space: space::Space,
    tags: tags::Tags,
    tagger: Option<tags::Tagger>,
    news: news::News,
    startup: Option<(Start, bool)>,
    /// How much room the remembered drives take.
    room: Option<u64>,
}

/// How far along something is, for the button on the taskbar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Far {
    Nothing,
    /// It isn't known how much there is to do.
    Unknown,
    Part(f32),
}

impl Page {
    /// `first` says whether something is scanned as soon as the window is there.
    pub fn new(ui: Ui, settings: Settings, windows: Windows, first: bool, ask: impl Fn(Ask) + 'static) -> Page {
        let mut page = Page {
            ui,
            mods: Mods::default(),
            clicks: 0,
            ask: Box::new(ask),
            windows,
            settings,
            at: At::Storage,
            message: String::new(),
            waits: false,
            drives: None,
            opening: first,
            scan: None,
            found: None,
            ready: false,
            admin: false,
            again: None,
            pours: Default::default(),
            piles: Default::default(),
            mixing: Default::default(),
            cut: Default::default(),
            tree: None,
            pop: None,
            asking: None,
            questions: 0,
            find: Default::default(),
            copies: Default::default(),
            space: Default::default(),
            tags: Default::default(),
            tagger: None,
            news: Default::default(),
            startup: None,
            room: None,
        };
        page.dress();
        page.ask(Ask::Drives);
        page.ask(Ask::Tags);
        page.ask_for_news();
        page
    }

    fn ask(&self, what: Ask) {
        (self.ask)(what);
    }

    /// Windows has other colours now, or wants things to stand still.
    pub fn windows(&mut self, now: Windows) {
        if self.windows != now {
            self.windows = now;
            self.dress();
        }
    }

    /// The colours that were chosen, apart from those of the stack.
    fn slate(&self) -> Slate {
        let dark = match self.settings.colour {
            Wish::Windows => self.windows.dark,
            Wish::Light => false,
            Wish::Dark => true,
        };
        let all = match self.settings.finish {
            Finish::Slate => [LIGHT, DARK],
            Finish::Frosted => [GLASS_LIGHT, GLASS_DARK],
        };
        all[dark as usize]
    }

    /// Takes on the colours and the movement that were chosen.
    fn dress(&mut self) {
        self.ui.calm = match self.settings.motion {
            Motion::Windows => self.windows.still,
            Motion::On => false,
            Motion::Off => true,
        };
        self.ui.recolour(self.painted(self.slate()));
        self.mark_map();
        self.ui.stale();
    }

    /// Keeps what was just changed in the settings.
    fn save(&mut self) {
        self.ask(Ask::Save(self.settings));
        self.dress();
    }

    fn go(&mut self, to: At) {
        let place = |at: At| MENU.iter().position(|m| m.0 == at).unwrap_or(0) as f32;
        let way = (place(to) - place(self.at)).clamp(-1.0, 1.0);
        self.pop = None;
        self.tagger = None;
        self.at = to;
        self.message.clear();
        self.ui.blur();
        self.ui.stale();
        match to {
            At::Space => self.ask(Ask::Tools),
            At::Settings => {
                self.ask(Ask::Room);
                self.ask(Ask::Startup { start: None, menu: None });
            }
            At::Search => self.open_search(),
            At::Changes => self.grow_changes(),
            // One may have been put in since.
            At::Copies => self.ask(Ask::Drives),
            _ => {}
        }
        self.arrive(way);
    }

    /// The page that was just opened comes in from the side its button is on.
    fn arrive(&mut self, way: f32) {
        self.ui.scroll_to(id("main"), 0.0);
        self.ui.settle(id("main"));
        self.ui.play(id("main"), Play::new(Pose::moved(0.0, way * 8.0).a(0.0), Pose::STILL));
    }

    /// Installs the newer version, and shows how that goes.
    #[cfg(windows)]
    pub fn update_now(&mut self) {
        self.close_question();
        if self.at != At::Settings {
            self.go(At::Settings);
        }
        self.ui.reveal(id("updates"));
        self.install_update();
    }

    /// Asks whether there is a newer version, if it was a day ago.
    pub fn ask_for_news(&self) {
        if self.settings.updates {
            self.ask(Ask::Check { now: false });
        }
    }

    /// How far along something is that takes a while.
    pub fn far(&self) -> Far {
        let part = |done: u64, all: u64| if all > 0 { Far::Part((done as f32 / all as f32).min(1.0)) } else { Far::Unknown };
        if self.news.at == news::Doing::Getting {
            return part(self.news.got, self.news.size);
        }
        if let Some(asking) = self.asking.as_ref().filter(|asking| asking.runs()) {
            return part(asking.bytes, asking.all());
        }
        if let Some(scan) = &self.scan {
            return part(scan.bytes, scan.all());
        }
        if self.copies.working { Far::Unknown } else { self.space.far(part) }
    }

    /// Whether there is anything to see yet.
    pub fn is_filled(&self) -> bool {
        self.drives.is_some() || self.scan.is_some()
    }

    // ---- What the program says ------------------------------------------------

    pub fn hear(&mut self, told: Told) {
        self.ui.stale();
        match told {
            Told::Drives { drives } => self.drives = Some(drives),
            Told::Scanning { base, drive, whole, quicker } => self.scanning(base, drive, whole, quicker),
            Told::Progress { bytes, files } => self.progress(bytes, files),
            Told::Stopped {} => {
                self.scan = None;
                self.ask(Ask::Drives);
            }
            Told::Found(found) => self.found(*found),
            Told::Ready {} => {
                self.ready = true;
                self.start_tree();
            }
            Told::Kids { node, kids } => {
                if let Some(kids) = self.pop_kids(&node, kids) {
                    self.tree_kids(node, kids);
                }
            }
            Told::Map { node, map } => self.got_map(node, map),
            Told::Peek { node, time, full } => self.got_peek(&node, time, full),
            Told::Inside(inside) => self.got_inside(inside),
            Told::Room { bytes } => self.room = Some(bytes),
            Told::Message { text, busy } => {
                if self.news.at == news::Doing::Asking {
                    self.news.at = news::Doing::Nothing;
                }
                self.say(text);
                self.waits = busy;
                // The scan it was opened for didn't begin after all.
                self.opening = false;
            }
            Told::Admin { on, text } => {
                self.admin = on;
                // Asking twice would be a nuisance.
                if let Some(scan) = &mut self.scan {
                    scan.quicker = false;
                }
                if let Some(text) = text {
                    self.say(text);
                }
                // Asked for beside a scan that couldn't see everything.
                if let Some(drive) = self.again.take().filter(|_| on) {
                    self.ask(Ask::Scan { drive });
                }
            }
            Told::Startup { start, menu, problem } => {
                self.startup = Some((start, menu));
                if let Some(problem) = problem {
                    self.say(problem);
                }
            }
            Told::Failed {} => {
                self.news.at = news::Doing::Nothing;
                self.close_question();
                (self.scan, self.opening) = (None, false);
                self.space.working = space::Job::Nothing;
                self.copies.working = false;
                self.find.reading.clear();
                self.say("Something went wrong, so that was stopped. Your files are fine. Try again.");
            }
            Told::Idle {} => {
                // It is done now, so there is nothing to wait for.
                if std::mem::take(&mut self.waits) {
                    self.say("");
                }
                self.space.working = space::Job::Nothing;
                self.copies.working = false;
            }
            Told::Doomed(doomed) => self.doomed(doomed),
            Told::Spared {} => self.close_question(),
            Told::Deleted(deleted) => self.deleted(deleted),
            Told::Hits(hits) => self.got_hits(hits),
            Told::Indexing { base } => {
                self.find.reading = base;
                self.seek(false);
            }
            Told::Indexed { stopped } => {
                self.find.reading.clear();
                // Stopped to let something else go first, so it still has to be
                // done.
                self.find.tried = stopped != Some(true);
                self.seek(false);
            }
            Told::Comparing { bytes } => (self.copies.comparing, self.copies.goal) = (true, bytes),
            Told::Dupes(dupes) => self.got_dupes(dupes),
            Told::Tags { tags } => self.got_tags(tags),
            Told::Update { .. } | Told::Updating { .. } | Told::Updated { .. } => self.got_news(told),
            told => self.space_hears(told),
        }
    }

    /// The running totals of whatever is going on.
    fn progress(&mut self, bytes: u64, files: u64) {
        if self.news.at == news::Doing::Getting {
            self.news.got = bytes;
        } else if let Some(asking) = &mut self.asking {
            asking.progress(bytes, files);
        } else if let Some(scan) = &mut self.scan {
            (scan.bytes, scan.files) = (bytes, files);
        } else if self.copies.working {
            (self.copies.bytes, self.copies.files) = (bytes, files);
        } else {
            (self.space.bytes, self.space.files) = (bytes, files);
        }
    }

    // ---- What is on the page ----------------------------------------------------

    /// Presses something, as if somebody did.
    pub fn press(&mut self, of: Id) {
        if let Some(act) = self.ui.act_of(of) {
            act(self);
        }
    }

    /// Something was pressed at a point, which may be beside a small box that is
    /// open.
    pub fn pressed_beside(&mut self, at: Point) {
        if self.tagger.is_some() && !self.ui.rect(id("tagger")).is_some_and(|r| r.has(at)) {
            self.close_tagger();
        }
    }

    /// One step back: closes what is open, or leaves the page, or lets go of the
    /// drive.
    pub fn back(&mut self) {
        self.ui.hush();
        if self.tagger.is_some() {
            self.close_tagger();
        } else if self.asking.is_some() {
            self.dismiss();
        } else if self.pop.is_some() && !self.pop_leaves() {
            self.pop_out();
        } else if self.at != At::Storage {
            self.go(At::Storage);
        } else if !self.zoom_out() {
            self.to_drives();
        }
    }

    /// Keys that mean something on the whole page. Says whether this one did.
    pub fn hotkey(&mut self, key: Key, mods: Mods) -> bool {
        match key {
            Key::Letter('F') if mods.ctrl && !mods.alt => {
                if self.at == At::Search {
                    self.focus_search();
                } else {
                    self.go(At::Search);
                }
                true
            }
            Key::F(5) if self.at == At::Storage => self.scan_again(),
            Key::Escape => self.zoom_out(),
            _ => false,
        }
    }

    /// The room that a page has, without its edges.
    fn room(&self) -> f32 {
        self.ui.size.0 - ASIDE - 2.0 * EDGE
    }

    pub fn write(&mut self) -> El {
        let body = row((self.menu(), self.right())).id(id("body"));
        let pop = self.pop();
        let asking = self.question();
        let tagger = self.tag_box();
        layers((body, pop, asking, tagger)).id(id("window"))
    }

    fn menu(&mut self) -> El {
        let c = self.ui.c;
        let here = MENU.iter().position(|m| m.0 == self.at).unwrap_or(0);
        // Slides to the page that is open.
        let mark = self.ui.rect(id(("menu", here))).map(|r| {
            let y = self.ui.ease(id("mark"), r.y, LONG, Curve::Travel);
            let h = self.ui.ease(id("mark high"), r.h, LONG, Curve::Travel);
            col(()).pin(Some(y), Some(11.0), None, Some(10.0)).h(h).radius(8.0).back(c.raised).left_strip(3.0, c.press)
        });
        if mark.is_none() {
            self.ui.stale();
        }
        let new = self.news.is_out();
        let line = col(()).pin(Some(0.0), Some(0.0), Some(0.0), None).w(1.0).back(c.edge);
        let mut all = if c.glass { vec![] } else { vec![line] };
        all.extend(mark);
        for (n, (at, path, name)) in MENU.into_iter().enumerate() {
            let of = id(("menu", n));
            let over = self.ui.over(of).max(self.ui.ease(id((of, "here")), (n == here) as u8 as f32, 130.0, Curve::Ease));
            let ink = c.soft.mix(c.ink, over);
            let dot = (new && at == At::Settings).then(|| {
                drawn(13.0, 13.0, move |g, r: Rect| {
                    g.oval(r.middle(), (6.5, 6.5), 0.0, c.panel);
                    g.oval(r.middle(), (4.5, 4.5), 0.0, c.press);
                })
                .pin(Some(7.0), Some(15.0), None, None)
            });
            all.push(
                col((icon(path, 24.0, ink), text(name, Font::new(12.0, 15.0), ink).middle(), dot))
                    .id(of)
                    .across(Place::Middle)
                    .gap(5.0)
                    .pads(11.0, 2.0, 9.0, 2.0)
                    .radius(8.0)
                    .press(move |page| {
                        // Pressed once more, it goes back to where it starts.
                        if at == At::Storage && page.at == at { page.to_drives() } else { page.go(at) }
                    }),
            );
        }
        let menu = col(all).gap(6.0).back(c.panel);
        if c.glass {
            // A pane of its own.
            return menu.w(ASIDE - 10.0).margins(4.0, 0.0, 10.0, 10.0).pads(14.0, 4.0, 14.0, 4.0).border(c.edge).lip(c.lip).radius(16.0);
        }
        menu.w(ASIDE).pads(18.0, 11.0, 18.0, 10.0)
    }

    fn right(&mut self) -> El {
        let c = self.ui.c;
        let message = (!self.message.is_empty()).then(|| {
            p(self.message.as_str(), c.ink)
                .selectable()
                .margins(14.0, EDGE, 0.0, EDGE)
                .pads(10.0, 14.0, 10.0, 14.0)
                .back(c.raised)
                .border(c.edge)
                .left_strip(4.0, c.yours)
                .radius(7.0)
                .id(id("message"))
        });
        let tree = matches!(self.settings.look, Look::Tree);
        let (page, fixed) = match self.at {
            At::Storage if self.scan.as_ref().is_some_and(|s| s.shown) => (self.scan_page(), false),
            At::Storage if self.found.is_none() => (self.start_page(), false),
            At::Storage if tree => (self.tree_page(), true),
            At::Storage => (self.cut_page(), true),
            At::Search => (self.search_page(), true),
            At::Changes => (self.changes_page(), false),
            At::Copies => (self.copies_page(), false),
            At::Space => (self.space_page(), false),
            At::Settings => (self.settings_page(), false),
        };
        let main = col(page).id(id("main")).whole().pads(24.0, EDGE, 24.0, EDGE).grow();
        col((message, if fixed { main } else { main.scrolls() })).id(id("right")).grow()
    }

    /// Whether something is going on that everything else has to wait for.
    fn is_working(&self) -> bool {
        self.copies.working || self.space.working != space::Job::Nothing
    }

    fn sheet_width(&self) -> f32 {
        let bar = if self.ui.scroll(id("main")).overflows() { BAR } else { 0.0 };
        (self.room() - bar).min(960.0)
    }

    /// A page that only gets so wide, and then stays in the middle.
    fn sheet(&self, kids: impl Parts) -> El {
        col(kids).most(960.0, f32::INFINITY).own(Place::Centre)
    }
}
