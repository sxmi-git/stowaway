//! Choosing what to scan, watching that, and what was found: the drive as a
//! stack beside a list that explains it.

use super::bits::*;
use super::slate::Pour;
use super::stack::{Kind, Layer, Stack, colour_of};
use super::tags::{Tagged, Tags};
use super::told::{Away, Found};
use super::{At, Page, icons};
use crate::app::{Ask, Thing};
use crate::explain::{Item, Verdict};
use crate::scan::{Drive, called};
use crate::ui::el::{El, Id, Place, Poke, Track, canvas, col, icon, id, layers, row, text};
use crate::ui::motion::{Curve, LONG, Play, QUICK, SOON};
use crate::ui::text::{Font, Wrap};
use crate::ui::{Fresh, Pointer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// To see what the system keeps to itself.
pub const ALL: &str = here!("Scan as administrator", "Full Disk Access");

/// What is being looked through.
pub struct Scan {
    pub base: String,
    drive: Option<Drive>,
    whole: bool,
    pub bytes: u64,
    pub files: u64,
    /// A drive that is remembered is done before anyone could read the page.
    pub shown: bool,
    /// It would take less time with administrator rights, and whether it has
    /// taken long enough by now to say so.
    pub quicker: bool,
    slow: bool,
    pour: Rc<RefCell<Pour>>,
}

impl Scan {
    /// How much there is to look through, or 0 for a folder: nobody knows yet.
    pub fn all(&self) -> u64 {
        self.drive.as_ref().filter(|_| self.whole).map_or(0, |d| d.total.saturating_sub(d.free))
    }
}

/// The picture of each drive, with how full it was when that was drawn.
pub type Pours = HashMap<String, (u64, Rc<RefCell<Pour>>)>;

/// The list with explanations, and the stack beside it.
#[derive(Default)]
pub struct Cut {
    /// Show only these.
    filter: Kind,
    /// Which one has popped out.
    pub open: Option<usize>,
    stack: Option<Rc<RefCell<Stack>>>,
    /// The scan has just come in.
    settle: bool,
    /// Which scan it is about.
    scan: u32,
}

impl Cut {
    pub fn filter_hides(&self, v: Verdict) -> bool {
        self.filter.is_some_and(|f| f != v)
    }

    pub fn show_all(&mut self) {
        self.filter = None;
    }
}

pub fn verdict(v: Verdict) -> &'static str {
    match v {
        Verdict::Safe => "Safe to delete",
        Verdict::Yours => "Your call",
        Verdict::Keep => "Leave alone",
        Verdict::Unknown => "Not explained yet",
    }
}

/// Tells an item from the others, also after some of it was deleted.
fn key(item: &Item) -> (&str, Option<&String>) {
    (&item.name, item.paths.first())
}

pub fn row_of(item: &Item) -> Id {
    id(("row", key(item)))
}

/// Whether all of its folders are in the same one.
pub fn together(item: &Item) -> bool {
    item.paths.len() > 1 && item.paths.iter().all(|path| around(path) == around(&item.paths[0]))
}

/// Where an item is: its folder, or the one that holds all of its folders.
pub fn place_of(item: &Item) -> String {
    match &item.paths[..] {
        [] => String::new(),
        [only] => only.clone(),
        [first, ..] if together(item) => around(first).to_string(),
        [first, rest @ ..] => format!("{first} and {}", count(rest.len() as u64, "more place")),
    }
}

/// What was scanned, its size, and for a folder where it is.
pub fn heading(f: &Found) -> (String, Option<String>) {
    match &f.drive {
        Some(d) if f.whole => (format!("{} has {} free of {}", called(&f.base), size(d.free), size(d.total)), None),
        _ => (format!("{} takes up {}", name_of(&f.base), size(f.counted)), Some(f.base.clone())),
    }
}

fn layers_of(f: &Found, tags: &Tags) -> Vec<Layer> {
    let mut all: Vec<Layer> = f
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| Layer { kind: Some(tags.look(item).0), name: item.name.clone(), size: item.size, id: Some(i), gone: item.gone })
        .collect();
    let rest = used(f).saturating_sub(all.iter().filter(|l| !l.gone).map(|l| l.size).sum());
    if rest > 0 {
        all.push(Layer { kind: None, name: "Everything else".into(), size: rest, id: None, gone: false });
    }
    all
}

fn free(f: &Found) -> Option<u64> {
    f.drive.as_ref().filter(|_| f.whole).map(|d| d.free)
}

fn used(f: &Found) -> u64 {
    f.drive.as_ref().filter(|_| f.whole).map_or(f.counted, |d| d.total.saturating_sub(d.free))
}

impl Page {
    // ---- What the program says ------------------------------------------------

    pub(super) fn scanning(&mut self, base: String, drive: Option<Drive>, whole: bool, quicker: bool) {
        /// So many milliseconds are a long time to wait.
        const SLOW: f32 = 5000.0;
        self.say("");
        self.opening = false;
        let pour = Rc::new(RefCell::new(Pour::new(20, 0, 1.0, 0.0, false)));
        // The same one started anew, which doesn't have to come in again.
        let shown = self.scan.as_ref().is_some_and(|s| s.shown && s.base == base);
        self.scan = Some(Scan { base, drive, whole, bytes: 0, files: 0, shown, quicker, slow: false, pour: pour.clone() });
        let this = pour.clone();
        self.ui.later(
            SLOW,
            Rc::new(move |page| {
                if let Some(scan) = page.scan.as_mut().filter(|s| Rc::ptr_eq(&s.pour, &this)) {
                    scan.slow = true;
                    page.ui.stale();
                }
            }),
        );
        if shown {
            return;
        }
        self.ui.later(
            450.0,
            Rc::new(move |page| {
                let Some(scan) = page.scan.as_mut().filter(|s| Rc::ptr_eq(&s.pour, &pour)) else { return };
                scan.shown = true;
                page.at = At::Storage;
                (page.pop, page.tagger) = (None, None);
                page.arrive(0.0);
                page.ui.stale();
            }),
        );
    }

    pub(super) fn found(&mut self, found: Found) {
        let shown = matches!(self.at, At::Storage);
        (self.scan, self.ready, self.tree, self.pop, self.tagger) = (None, false, None, None, None);
        self.found = Some(Rc::new(found));
        self.space.target = None;
        self.cut = Cut { settle: shown, scan: self.cut.scan + 1, ..Cut::default() };
        self.grow_changes();
        if shown {
            self.ui.settle(id("main"));
            self.ui.play(id("side"), Play::appear().time(LONG));
        }
    }

    /// The same place once more, or nothing if there is none.
    pub(super) fn scan_again(&mut self) -> bool {
        let can = self.found.is_some() && self.scan.is_none();
        if can {
            self.ask(Ask::Again);
        }
        can
    }

    /// Back to choosing a drive. A scan that is still going on is stopped.
    pub(super) fn to_drives(&mut self) {
        if self.scan.is_some() {
            self.ask(Ask::Stop);
        } else if self.found.is_some() {
            (self.found, self.tree, self.tagger) = (None, None, None);
            self.pop_done();
            self.say("");
            self.ask(Ask::Drives);
            self.at = At::Storage;
            self.ui.blur();
            self.arrive(0.0);
        }
    }

    // ---- Choosing what to scan ------------------------------------------------

    pub(super) fn start_page(&mut self) -> El {
        if self.opening {
            return col(());
        }
        let c = self.ui.c;
        let drives = self.drives.clone().unwrap_or_default();
        let none = (self.drives.is_some() && drives.is_empty()).then(|| p("No drives were found.", c.ink));
        let cards: Vec<El> = drives.iter().enumerate().map(|(i, d)| self.drive_card(i, d)).collect();
        let news = self.news_panel(false).map(|el| el.below(18.0));
        let folder = self.button("folder", Look::Plain, Some(icons::FOLDER), "Choose a folder").press(|page| page.ask(Ask::ScanFolder));
        let folder = wide(col((text("Just one folder", H2, c.ink), p("See what is taking up space inside any folder. You can also drop one on this window.", c.soft))), Some(folder), &c);
        let admin = self.admin_button();
        let note = here!(
            "Includes the folders Windows keeps private, and makes a first scan quicker.",
            "Mail, Messages and some other folders stay closed to every app until you allow it. macOS then has Stowaway open again."
        );
        let admin = wide(col((text(ALL, H2, c.ink), p(note, c.soft))), Some(admin), &c).above(18.0);
        col((
            text("What do you want to look through?", H1, c.ink),
            p("Scanning only reads names and sizes. Nothing is changed or sent anywhere.", c.soft),
            col(cards).grid([Track::Many(255.0)]).gap(16.0).margins(26.0, 0.0, 18.0, 0.0),
            none,
            news,
            folder,
            admin,
        ))
        .most(880.0, f32::INFINITY)
        .own(Place::Centre)
        .above(self.ui.size.1 * 0.04)
    }

    fn drive_card(&mut self, i: usize, d: &Drive) -> El {
        let c = self.ui.c;
        let full = 1.0 - d.free as f32 / d.total.max(1) as f32;
        // They fill up the first time only.
        let seen = self.pours.get(&d.letter).map(|(free, _)| *free);
        if seen != Some(d.free) {
            let pour = Pour::new(6, i as u32 * 11, full, 1.0, seen.is_some());
            self.pours.insert(d.letter.clone(), (d.free, Rc::new(RefCell::new(pour))));
        }
        let picture = self.pours[&d.letter].1.clone();
        let of = id(("drive", &d.letter));
        let over = self.ui.over(of);
        let on = self.ui.on(of) as u8 as f32;
        let up = 4.0 * self.ui.ease(id((of, "up")), on, SOON, Curve::Rest);
        let letter = d.letter.clone();
        let card = panel(
            (
                canvas(picture).size(210.0, 165.0).own(Place::Middle).margins(-up, 0.0, 8.0 + up, 0.0),
                text(d.name(), figure(16.0, 24.0), c.ink),
                p(format!("{} free of {}", size(d.free), size(d.total)), c.soft),
            ),
            &c,
        );
        card.pads(14.0, 18.0, 18.0, 18.0)
            .back(c.panel.mix(c.raised, over))
            .border(c.edge.mix(c.soft, over))
            .lip(c.lip.mix(c.soft, over))
            .id(of)
            .press(move |page| {
                if page.scan.is_none() {
                    page.ask(Ask::Scan { drive: letter.clone() });
                }
            })
    }

    /// The window itself never has those rights. Windows gives them to a second,
    /// smaller part that only reads drives.
    pub(super) fn admin_button(&mut self) -> El {
        if self.admin {
            return p(here!("On until you close Stowaway", "On"), self.ui.c.soft).wrap(Wrap::Cut);
        }
        self.button("admin", Look::Plain, Some(icons::SHIELD), "Turn on").press(|page| page.ask(Ask::Admin))
    }

    // ---- Scanning -------------------------------------------------------------

    pub(super) fn scan_page(&mut self) -> El {
        let c = self.ui.c;
        let Some(scan) = &self.scan else { return col(()) };
        let (bytes, files) = (scan.bytes, scan.files);
        let bytes = self.ui.follow(id(("scanned", &scan.base)), bytes as f32);
        let files = self.ui.follow(id(("scanned files", &scan.base)), files as f32);
        // A folder's size isn't known yet, so its block fills ever more slowly.
        let goal = match scan.all() {
            0 => 1.0 - 1.0 / (1.0 + files / 20_000.0),
            all => bytes / all as f32,
        };
        scan.pour.borrow_mut().goal = goal.min(1.0);
        let line = format!("{} so far, taking up {}.", count(files.round() as u64, "file"), size(bytes as u64));
        let (picture, title) = (scan.pour.clone(), format!("Looking through {}", called(&scan.base)));
        let quicker = (scan.quicker && scan.slow).then(|| scan.base.clone());
        let stop = self.button("stop scan", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop));
        col((
            canvas(picture).size(300.0, 300.0),
            path(title, H1, c.ink).middle(),
            p(line, c.soft).middle(),
            buttons(vec![stop]),
            quicker.map(|drive| self.quicker(drive)),
        ))
        .across(Place::Middle)
        .gap(4.0)
        .above(self.ui.size.1 * 0.05)
    }

    /// For those who didn't know that it can take a fraction of the time.
    fn quicker(&mut self, drive: String) -> El {
        let c = self.ui.c;
        let of = id("quicker");
        if self.ui.rect(of).is_none() {
            self.ui.play(of, Play::appear().time(LONG));
        }
        let button = self.button("quicker button", Look::Plain, Some(icons::SHIELD), ALL).press(move |page| page.ask(Ask::Quicker { drive: drive.clone() }));
        let note = "As administrator, Stowaway can read the drive's own list of files instead of opening every folder. Windows asks you first.";
        wide(col((text("This can go a lot faster", H2, c.ink), p(note, c.soft))), Some(button), &c).most(640.0, f32::INFINITY).above(26.0).id(of)
    }

    // ---- What was found, explained ----------------------------------------------

    /// The heading of a scan, with a way back.
    pub(super) fn top(&mut self, f: &Found, more: Option<String>) -> El {
        let c = self.ui.c;
        let (title, place) = heading(f);
        let again = self.button("again", Look::Plain, Some(icons::AGAIN), "Scan again").tip(here!("Or press F5", "Or press Command and R")).press(|page| _ = page.scan_again());
        let other = self.button("else", Look::Plain, Some(icons::DRIVE), "Scan something else").tip("Or press the back button of your mouse").press(Page::to_drives);
        let words = col((
            path(title, H1, c.ink),
            place.map(|place| path(place, BODY, c.soft).above(3.0).selectable()),
            more.map(|more| p(more, c.soft).above(3.0)),
        ));
        row((words.shrink(), row((again, other)).gap(10.0))).gap(20.0).along(Place::Apart).across(Place::Start).below(18.0)
    }

    pub(super) fn cut_page(&mut self) -> El {
        let Some(f) = self.found.clone() else { return col(()) };
        let kinds: Vec<Verdict> = f.items.iter().map(|i| self.tags.look(i).0).collect();
        let totals = [Verdict::Safe, Verdict::Yours, Verdict::Keep, Verdict::Unknown]
            .map(|v| (v, f.items.iter().zip(&kinds).filter(|(i, kind)| **kind == v && !i.gone).map(|(i, _)| i.size).sum::<u64>()));
        let safe = match totals[0].1 {
            0 => "Nothing large here is known to be safe to delete.".to_string(),
            safe => format!("{} of what's here is safe to delete.", size(safe)),
        };
        let top = self.top(&f, Some(safe));
        let stack = self.stack_beside(&f);
        let totals = self.totals(totals);
        let list = self.list(&f);
        let left = (self.room() * 0.41).max(250.0);
        let side = col((totals, list)).id(id("side")).grow();
        col((top, row((stack.w(left), side)).gap(24.0).grow())).grow()
    }

    fn stack_beside(&mut self, f: &Rc<Found>) -> El {
        let stack = match &self.cut.stack {
            Some(stack) => stack.clone(),
            None => {
                let stack = Rc::new(RefCell::new(Stack::new(layers_of(f, &self.tags), free(f), self.cut.settle, None)));
                (self.cut.stack, self.cut.settle) = (Some(stack.clone()), false);
                stack
            }
        };
        {
            let mut stack = stack.borrow_mut();
            (stack.picked, stack.only) = (self.cut.open, self.cut.filter);
        }
        let of = id("stack");
        let (found, those) = (f.clone(), f.clone());
        canvas(stack)
            .id(of)
            .rolls(id("list"))
            .poke(move |page, how, at| {
                let Some(stack) = page.cut.stack.clone() else { return };
                let slab = stack.borrow().at(at).filter(|_| how != Poke::Out);
                let item = slab.and_then(|s| s.1);
                if stack.borrow_mut().point(slab.map(|s| s.0)) {
                    page.ui.stale();
                }
                let item = item.filter(|item| !found.items[*item].gone);
                if item.is_some() {
                    page.ui.pointer = Pointer::Hand;
                }
                if let (Poke::Press, Some(item)) = (how, item) {
                    page.open_item(item);
                }
            })
            .menu(move |page, at| {
                let (Some(stack), Some(r)) = (page.cut.stack.clone(), page.ui.rect(of)) else { return };
                let slab = stack.borrow().at((at.0 - r.x, at.1 - r.y));
                if let Some(item) = slab.and_then(|s| s.1).filter(|item| !those.items[*item].gone) {
                    page.open_tagger(tag_item(&those.items[item], item), at);
                }
            })
    }

    /// The middle of a layer of the stack beside the list.
    #[cfg(test)]
    pub(super) fn layer(&self, name: &str) -> Option<crate::ui::shape::Point> {
        let (stack, r, items) = (self.cut.stack.as_ref()?.borrow(), self.ui.rect(id("stack"))?, &self.found.as_ref()?.items);
        let named = |y: &f32| stack.at((r.w * 0.4, *y)).and_then(|s| s.1).is_some_and(|i| items[i].name == name);
        let all: Vec<f32> = (0..(r.h / 3.0) as usize).map(|n| n as f32 * 3.0).filter(named).collect();
        all.get(all.len() / 2).map(|y| (r.x + r.w * 0.4, r.y + y))
    }

    /// How much there is of each kind. Pressing one shows only those.
    fn totals(&mut self, totals: [(Verdict, u64); 4]) -> El {
        let c = self.ui.c;
        let mut all = vec![];
        for (v, bytes) in totals.into_iter().filter(|t| t.1 > 0) {
            let of = id(("total", v as u8));
            let kind = colour_of(Some(v), &c);
            let over = self.ui.over(of);
            let on = self.ui.ease(id((of, "on")), (self.cut.filter == Some(v)) as u8 as f32, QUICK, Curve::Ease);
            // After a deletion the figures go down together with the stack.
            let now = self.rolling((of, self.cut.scan), bytes, LONG * 1.5);
            let words = (text(size(now), figure(20.0, 26.0), c.ink), text(verdict(v), SMALL, c.soft.mix(c.ink, on)));
            let mut el = panel(words, &c)
                .pads(11.0, 13.0, 10.0, 13.0)
                .back(c.panel.mix(c.raised, over).mix(c.panel.mix(kind, 0.24), on))
                .border(c.edge.mix(kind, on))
                .top_strip(4.0, kind)
                .id(of)
                .press(move |page| {
                    page.cut.filter = (page.cut.filter != Some(v)).then_some(v);
                    page.ui.glide(id("list"), Fresh::Appear);
                    page.ui.stale();
                });
            el.s.lip = None;
            all.push(el);
        }
        let columns = if self.ui.size.0 <= 960.0 { 2 } else { all.len().max(1) };
        col(all).grid(vec![Track::Share(1.0); columns]).gap(10.0).below(14.0)
    }

    fn list(&mut self, f: &Rc<Found>) -> El {
        let c = self.ui.c;
        let mut all: Vec<El> = vec![];
        for (i, item) in f.items.iter().enumerate() {
            if !self.cut.filter_hides(self.tags.look(item).0) {
                let first = all.is_empty();
                all.push(self.item(f, i, item).above(if first { 0.0 } else { 2.0 }));
            }
        }
        if self.cut.filter.is_none() {
            let used = used(f);
            let unseen = if free(f).is_some() { used.saturating_sub(f.counted) } else { 0 };
            // Rounding and disk blocks always leave a little; only mention a lot.
            let much = unseen > used / 100;
            let small = (f.small > 0).then(|| format!("Smaller things add up to {}.", size(f.small)));
            let rest = much.then(|| {
                let unseen = size(unseen);
                if f.all {
                    format!(here!("Another {} isn't in any file, such as the drive's own records.", "Another {} isn't in any file, such as snapshots and what macOS has set aside."), unseen)
                } else {
                    format!(
                        here!(
                            "Another {} is in places Windows keeps private, such as restore points and other accounts.",
                            "Another {} is in places macOS keeps private, or in snapshots and what it has set aside."
                        ),
                        unseen
                    )
                }
            });
            let words = small.into_iter().chain(rest).collect::<Vec<_>>().join(" ");
            let base = f.base.clone();
            let see = (much && !f.all).then(|| {
                self.button("see all", Look::Plain, Some(icons::SHIELD), ALL)
                    .press(move |page| page.see_all(base.clone()))
                    .margins(0.0, 0.0, 14.0, 14.0)
                    .own(Place::Start)
            });
            if !words.is_empty() {
                all.push(col((text(words, LINE, c.soft).pad(14.0), see)).id(id("end")));
            }
        }
        raise(col(all).scrolls().back(c.panel), &c).pad(6.0).id(id("list")).grow()
    }

    /// Windows asks first, if it hasn't yet, and then the drive is read again.
    fn see_all(&mut self, drive: String) {
        if self.admin {
            return self.ask(Ask::Scan { drive });
        }
        self.again = Some(drive);
        self.ask(Ask::Admin);
    }

    fn item(&mut self, f: &Rc<Found>, i: usize, item: &Item) -> El {
        let c = self.ui.c;
        let of = row_of(item);
        let whole = id(("item", key(item)));
        if self.cut.open == Some(i) && self.pop.is_some() {
            // Its place in the list while it has popped out.
            let inner = self.item_row(f, i, item).alpha(0.0);
            return col(inner).id(whole).radius(8.0).back(c.ink.a(0.06));
        }
        let near = self.cut.stack.as_ref().is_some_and(|s| s.borrow().pointed() == Some(i)) && !self.ui.on(of);
        let near = self.ui.ease(id((of, "near")), near as u8 as f32, QUICK, Curve::Ease);
        let over = self.ui.over(of).max(near);
        let back = if item.gone { c.gone.a(0.1 + 0.05 * over) } else { c.raised.a(over) };
        col(self.item_row(f, i, item).back(back)).id(whole)
    }

    fn item_row(&mut self, f: &Rc<Found>, i: usize, item: &Item) -> El {
        let c = self.ui.c;
        let of = row_of(item);
        let red = self.ui.ease(id((of, "gone")), item.gone as u8 as f32, LONG, Curve::Ease);
        let (ink, soft) = (c.ink.mix(c.gone, red), c.soft.mix(c.gone, red));
        let tags = if item.gone { Some(text(DELETED, SMALL, soft).wrap(Wrap::Cut).alpha(red)) } else { self.tags_for(&item.paths) };
        let name = col((
            row((one(item.name.as_str(), BOLD, ink).struck(red), tags)).gap(8.0).across(Place::Middle),
            one(place_of(item), Font::new(12.5, 17.0), soft),
        ));
        let found = f.clone();
        let el = row((self.badge(item), name.grow(), text(size(item.size), figure(16.0, 24.0), ink)))
            .id(of)
            .gap(12.0)
            .across(Place::Middle)
            .pads(8.0, 14.0, 8.0, 8.0)
            .radius(8.0)
            .over(move |page, on| {
                if let Some(stack) = &page.cut.stack {
                    stack.borrow_mut().point_item(on.then_some(i));
                    page.ui.stale();
                }
            });
        if item.gone {
            // Nothing can be done with it any more.
            return el;
        }
        el.ring(-2.0).press(move |page| page.open_item(i)).menu(move |page, at| page.open_tagger(tag_item(&found.items[i], i), at))
    }

    pub(super) fn badge(&self, item: &Item) -> El {
        let c = self.ui.c;
        let (kind, picture) = self.tags.look(item);
        let kind = if item.gone { c.gone } else { colour_of(Some(kind), &c) };
        layers(icon(picture, 20.0, if item.gone { c.gone } else { c.ink }).own(Place::Middle))
            .size(38.0, 38.0)
            .radius(8.0)
            .back(c.panel.mix(kind, 0.34))
            .border(kind.a(0.55))
    }

    /// Shows the list again with what was deleted in red.
    pub(super) fn recut(&mut self, f: &Rc<Found>, cuts: &[Away]) {
        self.cut.open = None;
        self.stack_again(f);
        self.prune(cuts);
    }

    fn stack_again(&mut self, f: &Found) {
        self.ui.glide(id("list"), Fresh::Appear);
        if !f.items.iter().any(|i| !i.gone && Some(self.tags.look(i).0) == self.cut.filter) {
            self.cut.filter = None;
        }
        if let Some(stack) = &self.cut.stack {
            let was = stack.replace(Stack::new(vec![], None, false, None));
            let was = Some(was).filter(|_| !self.ui.calm);
            stack.replace(Stack::new(layers_of(f, &self.tags), free(f), false, was));
        }
    }

    /// Shows everything in its colour again, once a tag says what something is.
    pub(super) fn show_kinds(&mut self) {
        let Some(f) = self.found.clone() else { return };
        self.stack_again(&f);
        self.colour_pop();
        self.ui.stale();
    }
}

/// What a right-click on an item is about.
pub fn tag_item(item: &Item, i: usize) -> Tagged {
    Tagged { name: item.name.clone(), paths: item.paths.clone(), what: Thing::Item(i, None) }
}
