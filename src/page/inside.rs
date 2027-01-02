//! Pressing something in the list makes it pop out, with everything that is in
//! it and how much each part takes up: as another stack, or as a list if that is
//! what Settings says. Folders in there open in the same place.

use super::bits::{size as size_of, *};
use super::map::{colour_of_type, type_of};
use super::pieces::{LINE as TEXT, Piece, Pieces, Tint, Way};
use super::storage::{place_of, row_of, tag_item, together, verdict};
use super::tags::Tagged;
use super::told::{Away, How, Inside, Kids, Node};
use super::{At, Page, icons};
use crate::scan::SEP;
use crate::app::{Ask, Thing};
use crate::explain::{Item, Tool, Verdict};
use crate::settings;
use crate::ui::clipboard;
use crate::ui::colour::Colour;
use crate::ui::el::{Act, El, Id, Place, Poke, canvas, col, drawn, icon, id, layers, row, space, text};
use crate::ui::gfx::Gfx;
use crate::ui::motion::{Curve, LONG, Play, Pose, QUICK, SOON};
use crate::ui::shape::Rect;
use crate::ui::text::{Font, Wrap};
use crate::ui::{Fresh, Key, Mods, Pointer};
use std::cell::RefCell;
use std::rc::Rc;

/// A folder that was opened on the way in.
#[derive(Clone)]
struct Step {
    key: String,
    name: String,
    path: String,
    node: Node,
    size: u64,
    files: u64,
}

/// Something in what is open.
#[derive(Clone)]
pub struct Line {
    key: String,
    name: String,
    size: u64,
    files: u64,
    node: Node,
    path: String,
    /// Where it is, when they are all somewhere else.
    about: Option<String>,
    picture: &'static str,
    file: bool,
    open: bool,
    /// It was deleted, and is only still shown.
    gone: bool,
    kind: Is,
}

#[derive(Clone, Copy, PartialEq)]
enum Is {
    Thing,
    /// Everything too small to be named.
    Small,
}

/// Something was deleted, so the figures have to be brought up to date.
struct Again {
    trail: Vec<Step>,
    cuts: Vec<Away>,
    told: Option<Inside>,
}

pub struct Pop {
    item: Item,
    /// What it is shown as, which a tag can change.
    kind: Verdict,
    pub i: usize,
    told: Inside,
    /// The way in.
    trail: Vec<Step>,
    /// What is in the last folder of that.
    kids: Option<Kids>,
    /// Where to go once it is known what is there, whether that is further in,
    /// and what to go through.
    wait: Option<(Vec<Step>, bool, Option<String>)>,
    again: Option<Again>,
    /// On its way back into its row.
    going: bool,
    lines: Rc<Vec<Line>>,
    stack: Option<Rc<RefCell<Pieces>>>,
    /// How large that is.
    size: (f32, f32),
    /// Which line the pointer is on, here or in the stack.
    over: Option<usize>,
    /// The blank explanation was copied, or couldn't be.
    copied: Option<bool>,
}

impl Pop {
    /// Whether there is anything in it to show.
    fn has_parts(&self) -> bool {
        self.told.parts.len() > 1 || self.told.kids.as_ref().is_some_and(|k| !k.shown.is_empty() || k.rest > 0)
    }

    /// Everything in what is open, the largest first.
    fn parts(&self) -> Vec<Line> {
        let (from, inside) = match (self.trail.last(), &self.told.parts[..]) {
            (Some(step), _) => (Some((&step.node, &step.path)), self.kids.as_ref()),
            (None, [only]) if !only.gone => (Some((&only.node, &only.path)), self.told.kids.as_ref()),
            _ => (None, None),
        };
        let mut all: Vec<Line> = match (from, inside) {
            (Some((node, path)), Some(kids)) => kids
                .shown
                .iter()
                .map(|k| {
                    let path = format!("{path}{SEP}{}", k.name);
                    let picture = if k.file { icons::DOC } else { icons::FOLDER };
                    let node = [&node[..], &[k.at]].concat();
                    Line { key: path.clone(), name: k.name.clone(), size: k.size, files: k.files, node, path, about: None, picture, file: k.file, open: k.open, gone: k.gone, kind: Is::Thing }
                })
                .collect(),
            _ => {
                // One of many places, such as each game of a launcher.
                let apart = !together(&self.item);
                let line = |k: &super::told::Part| Line {
                    key: k.path.clone(),
                    name: k.name.clone(),
                    size: k.size,
                    files: k.files,
                    node: k.node.clone(),
                    path: k.path.clone(),
                    about: apart.then(|| around(&k.path).to_string()),
                    picture: if k.file { icons::DOC } else { icons::named(&self.item.icon) },
                    file: k.file,
                    open: k.open,
                    gone: k.gone,
                    kind: Is::Thing,
                };
                self.told.parts.iter().map(line).collect()
            }
        };
        if let Some(kids) = inside.filter(|k| k.rest > 0) {
            let (size, files) = (kids.rest, kids.rest_files);
            all.push(Line { key: "small".into(), name: "Smaller files".into(), size, files, node: vec![], path: String::new(), about: None, picture: icons::LAYERS, file: false, open: false, gone: false, kind: Is::Small });
            all.sort_by_key(|k| std::cmp::Reverse(k.size));
        }
        all
    }

    /// From where to where a line is, in the stack or in the list.
    fn place(&self, n: usize) -> (f32, f32) {
        match &self.stack {
            Some(stack) => stack.borrow().around(n),
            None => {
                let high = line_height(&self.lines[n]);
                (n as f32 * high, (n + 1) as f32 * high)
            }
        }
    }

    /// Works out what is shown, and makes a stack of it. `way` says how the last
    /// one goes over into it, if it does, and `from` how far down that was
    /// scrolled.
    fn fill(&mut self, stacked: bool, size: (f32, f32), way: impl Fn(&[Line]) -> Option<Way>, from: f32, wait: f32) {
        self.lines = Rc::new(self.parts());
        self.size = size;
        self.over = None;
        if !stacked || self.lines.is_empty() {
            self.stack = None;
            return;
        }
        // Slabs of the same colour are told apart by being lighter or darker.
        const TONES: [f32; 5] = [1.0, 0.86, 1.12, 0.93, 1.05];
        let layers = self.lines.iter().enumerate().map(|(n, k)| Piece {
            key: k.key.clone(),
            size: k.size,
            tint: match k.kind {
                _ if k.gone => Tint::Gone,
                Is::Thing if k.file => Tint::Own(colour_of_type(&type_of(&k.name))),
                Is::Thing => Tint::Tone(Some(self.kind), TONES[n % 5]),
                _ => Tint::Tone(Some(Verdict::Unknown), TONES[n % 5]),
            },
        });
        let layers: Vec<Piece> = layers.collect();
        let way = way(&self.lines);
        let still = way.is_none() && wait == 0.0;
        match &self.stack {
            Some(stack) => {
                let was = stack.replace(Pieces::new(vec![], size, None, 0.0, true));
                stack.replace(Pieces::new(layers, size, way.map(|way| (was, way, from)), wait, still));
            }
            None => self.stack = Some(Rc::new(RefCell::new(Pieces::new(layers, size, None, wait, still)))),
        }
    }

    fn whole(&self) -> (u64, u64) {
        let there = || self.told.parts.iter().filter(|k| !k.gone);
        (there().map(|k| k.size).sum(), there().map(|k| k.files).sum())
    }
}

/// Between the edge of the box and where that of its row would be.
const INSET: f32 = 11.0;
/// Nothing cut off, and room for the shadow.
const OUT: Pose = Pose { cut: Some(([-90.0; 4], 12.0)), ..Pose::STILL };

/// How the box has to be moved and cut to lie exactly on its row, and how far
/// the size in it is from its place then.
fn folded(row: Rect, pop: Rect) -> (Pose, f32) {
    let (right, bottom) = ((pop.w - INSET - row.w).max(0.0), (pop.h - INSET - row.h).max(0.0));
    let pose = Pose { cut: Some(([INSET, right, bottom, INSET], 8.0)), ..Pose::moved(row.x - pop.x - INSET, row.y - pop.y - INSET) };
    (pose, (41.0 - right).min(0.0))
}

fn line_id(line: &Line) -> Id {
    id(("piece", &line.key))
}

fn tag_line(line: &Line) -> Tagged {
    Tagged { name: line.name.clone(), paths: vec![line.path.clone()], what: Thing::Node(line.node.clone()) }
}

impl Page {
    fn stacked(&self) -> bool {
        matches!(self.settings.inside, settings::Inside::Stack)
    }

    pub(super) fn open_item(&mut self, i: usize) {
        let Some(f) = self.found.clone().filter(|_| self.pop.is_none()) else { return };
        let Some(item) = f.items.get(i).filter(|item| !item.gone) else { return };
        if self.cut.filter_hides(self.tags.look(item).0) {
            self.cut.show_all();
            self.ui.glide(id("list"), Fresh::Appear);
        }
        self.ui.reveal(row_of(item));
        self.cut.open = Some(i);
        // It pops out once it is known what is in it, so that it has its full
        // size.
        self.ask(Ask::Inside { item: i });
    }

    pub(super) fn got_inside(&mut self, told: Inside) {
        if self.pop.as_ref().is_some_and(|pop| pop.again.is_some()) {
            return self.pop_again(told);
        }
        let Some(f) = self.found.clone().filter(|_| self.at == At::Storage && self.pop.is_none()) else { return };
        let Some(item) = f.items.get(told.item).filter(|_| self.cut.open == Some(told.item)) else { return };
        let mut pop = Pop {
            item: item.clone(),
            kind: self.tags.look(item).0,
            i: told.item,
            told,
            trail: vec![],
            kids: None,
            wait: None,
            again: None,
            going: false,
            lines: Rc::default(),
            stack: None,
            size: (0.0, 0.0),
            over: None,
            copied: None,
        };
        let stacked = self.stacked();
        pop.fill(stacked, self.list_size(), |_| None, 0.0, SOON);
        let bare = !pop.has_parts();
        self.pop = Some(pop);
        self.ui.scroll_to(id("parts"), 0.0);
        self.ui.scroll_to(id(("pop", "aside")), 0.0);
        let first = self.first_open(0.0).unwrap_or(id(("small", "shut")));
        self.ui.focus(first);
        self.ui.settle(id("pop"));
        self.ui.after(move |page| {
            let Some(pop) = &page.pop else { return };
            let row = row_of(&pop.item);
            // It grows out of its row, whose place is empty for as long as it is
            // out.
            match page.folded_onto(row) {
                Some((pose, figure)) => {
                    page.ui.play(id("pop"), Play::new(pose, OUT).time(LONG).curve(Curve::Travel));
                    page.ui.play(id("pop figure"), Play::new(Pose::moved(figure, 0.0), Pose::STILL).time(LONG).curve(Curve::Travel));
                    for part in ["within", "aside", "shut"] {
                        page.ui.play(id(("pop", part)), Play::appear().wait(QUICK));
                    }
                }
                None => page.ui.play(id("pop"), Play::appear()),
            }
            page.ui.play(id("pop shade"), Play::appear().time(LONG));
            if bare {
                return;
            }
            if stacked { page.show_lines(SOON + 60.0) } else { page.grow_bars(QUICK) }
        });
    }

    /// The first that can be opened, of those that can be seen.
    fn first_open(&self, from: f32) -> Option<Id> {
        let pop = self.pop.as_ref()?;
        let seen = |n: &usize| pop.place(*n).1 > from && pop.place(*n).0 < from + pop.size.1;
        (0..pop.lines.len()).filter(seen).map(|n| &pop.lines[n]).find(|l| l.open).map(line_id)
    }

    /// Gives what is open its new colour, if a tag changed that.
    pub(super) fn colour_pop(&mut self) {
        let (stacked, from) = (self.stacked(), self.ui.scroll(id("parts")).at());
        let Some(pop) = self.pop.as_mut().filter(|pop| !pop.going) else { return };
        let kind = self.tags.look(&pop.item).0;
        if std::mem::replace(&mut pop.kind, kind) != kind {
            pop.fill(stacked, pop.size, |_| Some(Way::Same), from, 0.0);
        }
    }

    /// Where the box is when it lies on its row, if that can be seen.
    fn folded_onto(&self, row: Id) -> Option<(Pose, f32)> {
        let (row, list, pop) = (self.ui.rect(row)?, self.ui.rect(id("list"))?, self.ui.rect(id("pop"))?);
        (row.bottom() > list.y && row.y < list.bottom()).then(|| folded(row, pop))
    }

    /// Back into its row.
    fn pop_back(&mut self) {
        let Some(pop) = self.pop.as_mut().filter(|pop| !pop.going) else { return };
        pop.going = true;
        // The row shows the thing itself, not a folder in it.
        let row = row_of(&pop.item);
        self.close_tagger();
        self.ui.stale();
        let mut time = SOON;
        match self.folded_onto(row) {
            Some((pose, figure)) => {
                for part in ["body", "shut"] {
                    self.ui.play(id(("pop", part)), Play::new(Pose::STILL, Pose::GONE).time(QUICK).curve(Curve::Out).holds());
                }
                self.ui.play(id("pop figure"), Play::new(Pose::STILL, Pose::moved(figure, 0.0)).curve(Curve::Travel).holds());
                self.ui.play(id("pop shade"), Play::new(Pose::STILL, Pose::GONE).curve(Curve::Out).holds());
                self.ui.play(id("pop"), Play::new(OUT, pose).curve(Curve::Travel).holds());
            }
            None => {
                time = QUICK;
                self.ui.play(id("pop shade"), Play::new(Pose::STILL, Pose::GONE).time(QUICK).curve(Curve::Travel).holds());
                self.ui.play(id("pop"), Play::new(Pose::STILL, Pose::GONE).time(QUICK).curve(Curve::Travel).holds());
            }
        }
        let gone: Act = Rc::new(move |page: &mut Page| {
            if page.pop.as_ref().is_some_and(|pop| pop.going) {
                page.pop_done();
                page.ui.focus(row);
            }
        });
        if self.ui.calm { gone(self) } else { self.ui.later(time, gone) }
    }

    pub(super) fn pop_done(&mut self) {
        (self.pop, self.cut.open) = (None, None);
        for part in ["pop", "pop figure", "pop shade"] {
            self.ui.settle(id(part));
        }
        for part in ["body", "shut", "within", "aside"] {
            self.ui.settle(id(("pop", part)));
        }
        self.ui.stale();
    }

    fn pop_keys(&mut self, key: Key, mods: Mods) -> bool {
        let Some(pop) = self.pop.as_ref().filter(|pop| !pop.going) else { return false };
        let deep = pop.trail.len();
        match key {
            Key::Escape => self.pop_out(),
            Key::Backspace if deep > 0 => self.pop_out(),
            Key::Up | Key::Down if !mods.ctrl && !mods.alt && !pop.lines.is_empty() => {
                let held = self.held_line().filter(|of| self.ui.lit_within(*of));
                let at = held.and_then(|of| pop.lines.iter().position(|l| line_id(l) == of));
                let last = pop.lines.len() - 1;
                let next = match (at, key) {
                    // Nothing is marked yet: the first one that can be seen.
                    (None, _) => {
                        let from = self.ui.scroll(id("parts")).at();
                        (0..last).find(|n| pop.place(*n).1 - TEXT / 2.0 >= from).unwrap_or(last)
                    }
                    (Some(at), Key::Up) => at.saturating_sub(1),
                    (Some(at), _) => (at + 1).min(last),
                };
                let (of, place) = (line_id(&pop.lines[next]), pop.place(next));
                self.ui.focus_seen(of);
                self.ui.slide_part(id("parts"), place);
            }
            _ => return false,
        }
        true
    }

    /// The line that has the keyboard, or a button in it.
    fn held_line(&self) -> Option<Id> {
        self.ui.focused_in(id("lines")).or(self.ui.focused())
    }

    // ---- Further in, and back out ---------------------------------------------

    /// Opens something in there. It is shown once its contents have arrived.
    fn pop_into(&mut self, line: &Line) {
        let Some(pop) = self.pop.as_mut().filter(|pop| !pop.going && pop.wait.is_none()) else { return };
        let step = Step { key: line.key.clone(), name: line.name.clone(), path: line.path.clone(), node: line.node.clone(), size: line.size, files: line.files };
        let mut trail = pop.trail.clone();
        trail.push(step);
        pop.wait = Some((trail, true, Some(line.key.clone())));
        self.ask(Ask::Kids { node: line.node.clone() });
    }

    /// Whether it is on its way out already.
    pub(super) fn pop_leaves(&self) -> bool {
        self.pop.as_ref().is_some_and(|pop| pop.going)
    }

    /// Out of one folder, or closed if it shows the thing itself.
    pub(super) fn pop_out(&mut self) {
        match self.pop.as_ref().map(|pop| pop.trail.len()) {
            None => {}
            Some(0) => self.pop_back(),
            Some(deep) => self.pop_to(deep - 1),
        }
    }

    /// Back out, to so many folders deep.
    fn pop_to(&mut self, deep: usize) {
        let Some(pop) = self.pop.as_mut().filter(|pop| !pop.going && pop.wait.is_none()) else { return };
        let Some(through) = pop.trail.get(deep).map(|step| step.key.clone()) else { return };
        let trail = pop.trail[..deep].to_vec();
        let folder = trail.last().map(|step| step.node.clone());
        pop.wait = Some((trail, false, Some(through)));
        match folder {
            Some(node) => self.ask(Ask::Kids { node }),
            None => self.turn_pop(None),
        }
    }

    /// Takes what is in a folder if that is what this waits for.
    pub(super) fn pop_kids(&mut self, node: &Node, kids: Kids) -> Option<Kids> {
        let same = |trail: &[Step]| trail.last().is_some_and(|step| step.node == *node);
        let Some(pop) = &mut self.pop else { return Some(kids) };
        if pop.again.as_ref().is_some_and(|again| again.told.is_some() && same(&again.trail)) {
            self.pop_shows(Some(kids));
        } else if pop.wait.as_ref().is_some_and(|wait| same(&wait.0)) {
            self.turn_pop(Some(kids));
        } else {
            return Some(kids);
        }
        None
    }

    /// Puts what has arrived in the place of what was there.
    fn turn_pop(&mut self, kids: Option<Kids>) {
        let (stacked, size, at) = (self.stacked(), self.list_size(), self.ui.scroll(id("parts")).at());
        let Some(pop) = &mut self.pop else { return };
        let Some((trail, into, through)) = pop.wait.take() else { return };
        let before = pop.lines.clone();
        (pop.trail, pop.kids) = (trail, kids);
        let find = |lines: &[Line]| lines.iter().position(|l| Some(&l.key) == through.as_ref());
        let from = find(&before);
        pop.fill(stacked, size, |lines| if into { from.map(Way::In) } else { find(lines).map(Way::Out) }, at, 0.0);
        let back = (!into).then(|| find(&pop.lines)).flatten();
        // Back to the line that was opened, in the middle.
        let start = match &pop.stack {
            Some(stack) => stack.borrow().start,
            None => back.map_or(0.0, |n| (pop.place(n).0 + pop.place(n).1 - size.1) / 2.0),
        };
        let back = back.map(|n| line_id(&pop.lines[n]));
        let to = back.or_else(|| self.first_open(start)).unwrap_or(id(("crumb", "pop", 0)));
        let side = if into { 1.0 } else { -1.0 };
        self.ui.leave(id("lines"), id("parts"), Play::new(Pose::STILL, Pose::moved(side * -26.0, 0.0).a(0.0)).time(QUICK).curve(Curve::Travel));
        self.ui.scroll_to(id("parts"), start);
        self.ui.focus(to);
        self.ui.settle(id(("pop", "aside")));
        self.ui.play(id(("pop", "aside")), Play::appear());
        if stacked {
            self.show_lines(QUICK);
        } else {
            self.ui.play(id("lines"), Play::new(Pose::moved(side * 32.0, 0.0).a(0.0), Pose::STILL));
            self.grow_bars(0.0);
        }
    }

    /// The text beside the slabs comes in once those are nearly there.
    fn show_lines(&mut self, wait: f32) {
        let Some(pop) = &self.pop else { return };
        let Some(start) = pop.stack.as_ref().map(|stack| stack.borrow().start) else { return };
        let (from, to) = (start - TEXT, start + pop.size.1 + TEXT);
        let mut n = 0.0;
        for (i, line) in pop.lines.iter().enumerate() {
            self.ui.settle(line_id(line));
            if pop.place(i).1 > from && pop.place(i).0 < to {
                self.ui.play(line_id(line), Play::new(Pose::moved(-10.0, 0.0).a(0.0), Pose::STILL).wait(wait + n * 18.0));
                n += 1.0;
            }
        }
    }

    /// The bars fill one after the other, the largest first.
    fn grow_bars(&mut self, wait: f32) {
        let Some(lines) = self.pop.as_ref().map(|pop| pop.lines.clone()) else { return };
        for (n, line) in lines.iter().take(14).enumerate() {
            let play = Play::new(Pose { wide: 0.0, ..Pose::STILL }, Pose::STILL).time(LONG + 60.0).wait(wait + n as f32 * 22.0);
            self.ui.play(id(("bar", &line.key)), play);
        }
    }

    /// After something was deleted: shows what is left, if it still is in the
    /// list.
    pub(super) fn pop_after(&mut self, cuts: &[Away]) {
        let (Some(f), Some(pop)) = (self.found.clone(), self.pop.as_mut().filter(|pop| !pop.going)) else { return };
        let Some(i) = f.items.iter().position(|it| it.name == pop.item.name && it.paths.iter().any(|p| pop.item.paths.contains(p))) else {
            return self.pop_done();
        };
        if f.items[i].gone {
            // Back into its row, which is red now.
            (pop.i, self.cut.open) = (i, Some(i));
            return self.pop_back();
        }
        let gone = |step: &Step| cuts.iter().any(|c| c.how != How::Less && step.node.starts_with(&c.node));
        let left = pop.trail.iter().position(gone).unwrap_or(pop.trail.len());
        (pop.item, pop.i, pop.wait) = (f.items[i].clone(), i, None);
        pop.again = Some(Again { trail: pop.trail[..left].to_vec(), cuts: cuts.to_vec(), told: None });
        self.cut.open = Some(i);
        self.ask(Ask::Inside { item: i });
    }

    /// The new figures of the folders on the way in, then what is in the last
    /// one.
    fn pop_again(&mut self, told: Inside) {
        let Some(again) = self.pop.as_mut().and_then(|pop| pop.again.as_mut()) else { return };
        for step in &mut again.trail {
            for cut in again.cuts.iter().filter(|cut| cut.node.starts_with(&step.node)) {
                if let Some(at) = cut.trail.get(step.node.len()) {
                    (step.size, step.files) = *at;
                }
            }
        }
        again.told = Some(told);
        match again.trail.last().map(|step| step.node.clone()) {
            Some(node) => self.ask(Ask::Kids { node }),
            None => self.pop_shows(None),
        }
    }

    fn pop_shows(&mut self, kids: Option<Kids>) {
        let (stacked, size, at) = (self.stacked(), self.list_size(), self.ui.scroll(id("parts")).at());
        let Some(pop) = &mut self.pop else { return };
        let Some(Again { trail, told: Some(told), .. }) = pop.again.take() else { return };
        (pop.trail, pop.told, pop.kids) = (trail, told, kids);
        pop.fill(stacked, size, |_| Some(Way::Same), at, 0.0);
        if let Some(stack) = &pop.stack {
            self.ui.scroll_to(id("parts"), stack.borrow().start);
        }
        self.ui.glide(id("lines"), Fresh::Appear);
    }

    // ---- What it looks like -----------------------------------------------------

    /// How wide the box is, and how much of that is for the text beside it.
    fn pop_size(&self) -> (f32, f32) {
        let (w, _) = self.ui.size;
        ((w - 56.0).min(940.0), if w <= 960.0 { 236.0 } else { 286.0 })
    }

    /// How much room there is for a stack.
    fn list_size(&self) -> (f32, f32) {
        let (w, aside) = self.pop_size();
        (w - 2.0 - aside, (self.ui.size.1 - 214.0).min(452.0).max(120.0))
    }

    pub(super) fn pop(&mut self) -> Option<El> {
        let (stacked, size) = (self.stacked(), self.list_size());
        let c = self.ui.c;
        let pop = self.pop.as_mut()?;
        // Another window has room for another stack.
        if pop.size != size && !pop.going {
            pop.fill(stacked, size, |_| None, 0.0, 0.0);
        }
        let (item, i, trail, going) = (pop.item.clone(), pop.i, pop.trail.clone(), pop.going);
        let (whole, told_files) = pop.whole();
        let bare = !pop.has_parts();
        let here = trail.last();

        let place = here.map_or_else(|| place_of(&item), |step| step.path.clone());
        let tags = self.tags_for(&item.paths);
        let shown = here.filter(|_| !going).map_or(item.size, |step| step.size);
        let badge = self.badge(&item);
        let shut = self.small("shut", icons::CLOSE, (34.0, 34.0, 18.0), c.ink, c.ink.a(0.08)).radius(8.0).tip("Close").press(|page| page.pop_back());
        let tagged = item.clone();
        let head = row((
            badge,
            col((
                row((one(item.name.as_str(), Font { weight: 600, ..Font::new(17.0, 22.0) }, c.ink), tags)).gap(8.0).across(Place::Middle),
                one(place, Font::new(12.5, 17.0), c.soft),
            ))
            .grow(),
            col(text(size_of(shown), figure(24.0, 29.0), c.ink)).id(id("pop figure")),
            col(shut).id(id(("pop", "shut"))),
        ))
        .gap(12.0)
        .across(Place::Middle)
        .pads(18.0, 16.0, 16.0, 18.0)
        .menu(move |page, at| page.open_tagger(tag_item(&tagged, i), at));

        let note = (!self.message.is_empty()).then(|| {
            p(self.message.as_str(), c.ink).margins(0.0, 18.0, 14.0, 18.0).pads(8.0, 12.0, 8.0, 12.0).border(c.edge).left_strip(4.0, c.yours).radius(7.0)
        });

        let (width, beside) = self.pop_size();
        let width = if bare { width.min(560.0) } else { width };
        let apart = whole.saturating_sub(item.size);
        let about = match here {
            Some(step) => self.about_folder(step),
            None => self.about(&item, i, if apart > whole / 100 { apart } else { 0 }, bare),
        };
        let aside = if bare { col(about).pads(14.0, 20.0, 20.0, 20.0) } else {
            let pad = if beside < 286.0 { [12.0, 14.0, 16.0, 14.0] } else { [14.0, 20.0, 20.0, 20.0] };
            let mut el = col(about).back(if c.glass { c.panel.a(0.5) } else { c.raised.mix(c.panel, 0.6) });
            el.s.pad = pad;
            el
        };
        let aside = aside.scrolls().id(id(("pop", "aside")));
        let body = if bare {
            col(aside)
        } else {
            let files = here.map_or(told_files, |step| step.files);
            let steps: Vec<String> = std::iter::once(item.name.clone()).chain(trail.iter().map(|s| s.name.clone())).collect();
            let crumbs = if trail.is_empty() {
                text("What's in it", SMALL, c.soft).pads(2.0, 6.0, 2.0, 6.0)
            } else {
                self.crumbs("pop", steps, |page, n| page.pop_to(n))
            };
            let head = row((crumbs.margins(0.0, 0.0, 0.0, -6.0).shrink(), text(count(files, "file"), SMALL, c.soft).wrap(Wrap::Cut)))
                .gap(16.0)
                .along(Place::Apart)
                .across(Place::Middle)
                .pads(11.0, 20.0, 7.0, 20.0);
            let parts = if stacked { self.stacked_parts(size) } else { self.listed_parts() };
            let within = col((head, parts)).w(size.0).clips().id(id(("pop", "within")));
            row((within, col(()).w(1.0).back(c.edge), aside.grow()))
        };
        let body = col((col(()).h(1.0).back(c.edge), body.shrink())).id(id(("pop", "body"))).whole().shrink();
        let most = (self.ui.size.1 - 48.0).min(690.0);
        let mut el = col((head, note, body)).back(c.sheet).border(c.edge).radius(if c.glass { 16.0 } else { 12.0 }).clips().frosts();
        el = el.when(!c.glass, |el| el.shadow(4.0, 12.0, Colour::hex(0).a(0.16)).shadow(22.0, 60.0, Colour::hex(0).a(0.3)));
        el = self.grown(id(("pop high", i, bare)), el, width, most).id(id("pop")).whole().own(Place::Middle);
        let shade = col(()).back(Colour::hex(0x0c1218).a(0.38)).id(id("pop shade")).down(|page| page.pop_back());
        Some(layers((shade, el)).modal().id(id("pop layer")).keys(|page, key, mods| page.pop_keys(key, mods)))
    }

    /// How far a line has turned red, if it was deleted.
    fn reddens(&mut self, line: &Line) -> f32 {
        self.ui.ease(id((line_id(line), "gone")), line.gone as u8 as f32, LONG, Curve::Ease)
    }

    fn portion(&self, line: &Line) -> String {
        if line.gone {
            return DELETED.into();
        }
        let pop = self.pop.as_ref();
        let all = pop.map_or(0, |pop| pop.trail.last().map_or(pop.whole().0, |step| step.size));
        percent(line.size, all)
    }

    /// The buttons on a line, which are there while the pointer is.
    fn does(&mut self, n: usize, line: &Line, shown: f32) -> Option<El> {
        let c = self.ui.c;
        if line.kind != Is::Thing || line.gone {
            return None;
        }
        let (a, b) = (line.node.clone(), line.node.clone());
        let show = self.small(("show", n), icons::FOLDER, (28.0, 25.0, 16.0), c.ink, c.raised.mix(c.ink, 0.14)).tip(here!("Show in File Explorer", "Show in Finder"));
        let toss = self.small(("toss", n), icons::BIN, (28.0, 25.0, 16.0), c.ink, c.raised.mix(c.keep, 0.3)).tip("Delete this one");
        let both = row((show.press(move |page| page.ask(Ask::OpenNode { node: a.clone() })), toss.press(move |page| page.ask(Ask::DeleteNode { node: b.clone() }))));
        Some(both.gap(3.0).across(Place::Middle).alpha(shown))
    }

    /// Whether somebody is at a line, with the pointer or the keyboard.
    fn near(&mut self, n: usize, line: &Line) -> bool {
        let of = line_id(line);
        let by_key = self.ui.lit_within(of);
        self.ui.on(of) || by_key || self.pop.as_ref().is_some_and(|pop| pop.over == Some(n))
    }

    /// As a stack: the text of each slab goes beside it. Only the texts that can
    /// be seen are there, and the one with the keyboard.
    fn stacked_parts(&mut self, (w, h): (f32, f32)) -> El {
        let c = self.ui.c;
        let Some(pop) = &self.pop else { return col(()) };
        let (lines, stack, more) = (pop.lines.clone(), pop.stack.clone(), pop.told.more);
        let more = if pop.trail.is_empty() { more } else { 0 };
        let narrow = self.ui.size.0 <= 960.0;
        let (from, held) = (self.ui.scroll(id("parts")).at(), self.held_line());
        let mut texts = vec![];
        let (mut lit, mut tall, mut left) = (None, h, 0.0);
        if let Some(stack) = &stack {
            (tall, left) = (stack.borrow().tall, stack.borrow().left);
            for (n, line) in lines.iter().enumerate() {
                let say = stack.borrow().say(n);
                if (say < from - 3.0 * TEXT || say > from + h + 3.0 * TEXT) && held != Some(line_id(line)) {
                    continue;
                }
                let near = self.near(n, line);
                if near && (lit.is_none() || self.ui.lit_within(line_id(line))) {
                    lit = Some(n);
                }
                let seen = near as u8 as f32;
                let red = self.reddens(line);
                let mut name = one(line.name.as_str(), Font { weight: if near { 600 } else { 500 }, ..BODY }, c.ink.mix(c.gone, red)).struck(red);
                if line.kind == Is::Small && !near {
                    name = name.weight(400);
                }
                let tags = if line.path.is_empty() { None } else { self.tags_for(std::slice::from_ref(&line.path)) };
                let portion = (!narrow).then(|| {
                    let hide = if line.kind == Is::Thing && !line.gone { 1.0 - seen } else { 1.0 };
                    text(self.portion(line), SMALL, c.soft.mix(c.gone, red)).right().w(if line.gone { 50.0 } else { 44.0 }).alpha(hide)
                });
                let does = self.does(n, line, seen).map(|el| el.pin(Some(5.0), Some(if narrow { 78.0 } else { 88.0 }), Some(5.0), None).when(narrow, |el| el.back(c.raised)));
                let size = text(size_of(line.size), figure(14.5, 21.0), c.ink.mix(c.gone, red)).right().w(if narrow { 66.0 } else { 72.0 });
                let el = row((row((name, tags)).gap(8.0).across(Place::Middle).grow(), portion, size, does))
                    .gap(10.0)
                    .across(Place::Middle)
                    .pads(0.0, 10.0, 0.0, 10.0)
                    .back(c.ink.a(0.06 * seen))
                    .pin(Some(say - TEXT / 2.0), Some(10.0), None, Some(0.0))
                    .h(TEXT);
                texts.push(self.line_does(el, n, line));
            }
        }
        if let Some(stack) = &stack {
            stack.borrow_mut().point(lit);
        }
        let of = id("pieces");
        let slabs = stack.map(|stack| {
            let (poked, menus) = (stack.clone(), stack.clone());
            let (pressed, tagged) = (lines.clone(), lines.clone());
            canvas(stack)
                .id(of)
                .size(w, tall)
                .poke(move |page, how, at| {
                    let slab = poked.borrow().at(at).filter(|_| how != Poke::Out);
                    let Some(pop) = &mut page.pop else { return };
                    if std::mem::replace(&mut pop.over, slab) != slab {
                        page.ui.stale();
                    }
                    let Some(line) = slab.and_then(|n| pressed.get(n)) else { return };
                    if line.open {
                        page.ui.pointer = Pointer::Hand;
                    }
                    if how == Poke::Press {
                        if line.open { page.pop_into(line) } else { page.ui.focus_seen(line_id(line)) }
                    }
                })
                .menu(move |page, at| {
                    let Some(r) = page.ui.rect(of) else { return };
                    let slab = menus.borrow().at((at.0 - r.x, at.1 - r.y));
                    if let Some(line) = slab.and_then(|n| tagged.get(n)).filter(|l| l.kind == Is::Thing && !l.gone) {
                        page.open_tagger(tag_line(line), at);
                    }
                })
        });
        let none = lines.is_empty().then(|| text("There is nothing in here.", LINE, c.soft).pad(14.0));
        let more = (more > 0).then(|| text(format!("And {}.", count(more as u64, "smaller one")), LINE, c.soft).right().pads(0.0, 20.0, 14.0, 14.0));
        // Beside the slabs and not over them, so that those can be pressed.
        let texts = layers(texts).id(id("lines")).pin(Some(0.0), Some(0.0), Some(0.0), Some(left));
        col((layers((slabs, texts, none)).size(w, tall), more)).scrolls().id(id("parts")).size(w, h)
    }

    /// What a line does when somebody presses it, wherever it is.
    fn line_does(&mut self, el: El, n: usize, line: &Line) -> El {
        let (all, tagged) = (self.pop.as_ref().map(|pop| pop.lines.clone()).unwrap_or_default(), line.clone());
        let el = el.id(line_id(line)).radius(8.0).ring(-2.0);
        let el = if line.open {
            el.press(move |page| {
                if let Some(line) = all.get(n) {
                    page.pop_into(line);
                }
            })
        } else {
            el
        };
        if line.kind == Is::Thing && !line.gone { el.menu(move |page, at| page.open_tagger(tag_line(&tagged), at)) } else { el }
    }

    /// As a list, with a bar for each.
    fn listed_parts(&mut self) -> El {
        let c = self.ui.c;
        let Some(pop) = &self.pop else { return col(()) };
        let (lines, more) = (pop.lines.clone(), if pop.trail.is_empty() { pop.told.more } else { 0 });
        let kind = super::stack::colour_of(Some(pop.kind), &c);
        let top = lines.iter().map(|l| l.size).max().unwrap_or(0).max(1);
        let high = lines.first().map_or(48.0, line_height);
        let seen = self.ui.seen(id("parts"), 0.0, high, lines.len());
        let seen = seen.start.saturating_sub(4)..(seen.end + 4).min(lines.len());
        let held = self.held_line().and_then(|of| lines.iter().position(|l| line_id(l) == of)).filter(|n| !seen.contains(n));
        let mut rows = vec![];
        for n in seen.chain(held) {
            let line = &lines[n];
            let near = self.near(n, line);
            let shown = near as u8 as f32;
            let tags = if line.path.is_empty() { None } else { self.tags_for(std::slice::from_ref(&line.path)) };
            let small = line.kind == Is::Small;
            let red = self.reddens(line);
            let (ink, soft) = (c.ink.mix(c.gone, red), c.soft.mix(c.gone, red));
            let name = col((
                row((one(line.name.as_str(), Font { weight: if small { 400 } else { 500 }, ..BODY }, ink).struck(red), tags)).gap(8.0).across(Place::Middle),
                line.about.as_ref().map(|about| one(about.as_str(), Font::new(12.5, 17.0), c.soft)),
            ));
            let part = line.size as f32 / top as f32;
            let fill = if line.file { colour_of_type(&type_of(&line.name)) } else { kind }.mix(c.gone, red);
            let full = col(()).h(5.0).back(fill).radius(2.5).grows(part).least(2.0, 0.0).id(id(("bar", &line.key)));
            let track = row((full, space().grows((1.0 - part).max(1e-4)))).h(5.0).radius(2.5).back(c.ink.a(0.08));
            let hide = if line.kind == Is::Thing && !line.gone { 1.0 - shown } else { 1.0 };
            let does = self.does(n, line, shown).map(|el| el.pin(Some(7.0), Some(96.0), Some(19.0), None));
            let el = row((
                icon(line.picture, 20.0, soft),
                col((
                    row((name.grow(), text(self.portion(line), SMALL, soft).right().w(60.0).alpha(hide), text(size_of(line.size), figure(14.5, 21.0), ink).right().w(74.0)))
                        .gap(10.0)
                        .across(Place::Middle),
                    track,
                ))
                .gap(5.0)
                .grow(),
                does,
            ))
            .gap(12.0)
            .across(Place::Middle)
            .pads(7.0, 12.0, 9.0, 12.0)
            .back(c.ink.a(if small { 0.0 } else { 0.06 * shown }).mix(c.gone.a(0.1), red))
            .pin(Some(n as f32 * high), Some(0.0), None, Some(0.0))
            .h(high);
            rows.push(self.line_does(el, n, line));
        }
        let none = lines.is_empty().then(|| text("There is nothing in here.", LINE, c.soft).pad(14.0));
        let more = (more > 0).then(|| text(format!("And {}.", count(more as u64, "smaller one")), LINE, c.soft).pad(14.0));
        let rows = col(rows).id(id("lines")).h(high * lines.len() as f32);
        let all = col((rows, none, more)).scrolls().pads(0.0, 8.0, 10.0, 8.0).id(id("parts")).shrink();
        all.least(0.0, 250.0)
    }

    /// What stands beside the contents of an item. `apart` is how much of its
    /// folder has a line of its own in the list.
    fn about(&mut self, item: &Item, i: usize, apart: u64, bare: bool) -> Vec<El> {
        let c = self.ui.c;
        let kind = self.tags.look(item).0;
        let tagged = self.tags.says(&item.paths).filter(|_| kind != item.verdict);
        let what = match (item.what.as_str(), tagged) {
            ("", Some((tag, _))) => &format!("You tagged it {tag}. Nobody has written an explanation for it yet, so look at what's in it before you delete it."),
            ("", None) => "Nobody has written an explanation for this yet. Look at what's in it before you decide, and right-click it to say what it is.",
            (what, _) => what,
        };
        let mut all = vec![part(verdict(kind), what, c)];
        for (term, words) in [("If you delete it", &item.if_deleted), ("How to do it", &item.how)] {
            if !words.is_empty() {
                all.push(part(term, words, c));
            }
        }
        if apart > 0 {
            all.push(part("Listed by itself", &format!("{} in here has its own line in the list, so it isn't counted twice.", size_of(apart)), c));
        }
        let mut some = vec![];
        if item.delete {
            let look = if item.verdict == Verdict::Safe { Look::Main } else { Look::Plain };
            let words = if item.paths.len() > 1 { "Delete all of these" } else { "Delete" };
            some.push(self.button("pop delete", look, Some(icons::BIN), words).press(move |page| page.ask(Ask::DeleteItem { item: i, path: None })));
        }
        some.push(self.button("pop show", Look::Plain, Some(icons::FOLDER), here!("Show in File Explorer", "Show in Finder")).press(move |page| page.ask(Ask::OpenItem { item: i, path: 0 })));
        if item.compress && cfg!(windows) {
            some.push(self.button("pop shrink", Look::Plain, Some(icons::SQUEEZE), "Shrink in place").press(move |page| page.aim(Ask::CompressItem { item: i })));
        }
        if item.compress && item.paths.len() == 1 {
            some.push(self.button("pop move", Look::Plain, Some(icons::MOVE), "Move to another drive").press(move |page| page.shift(Ask::MoveItem { item: i })));
        }
        if let Some(tool) = item.tool {
            let words = match tool {
                Tool::RecycleBin => "Empty it in Free up space",
                Tool::PageFile => "Limit it in Free up space",
                Tool::Hibernation => "Change it in Free up space",
            };
            some.push(self.button("pop tool", Look::Plain, Some(icons::SQUEEZE), words).press(|page| page.go(At::Space)));
        }
        if !item.pattern.is_empty() {
            let words = match self.pop.as_ref().and_then(|pop| pop.copied) {
                Some(true) => "Copied",
                Some(false) => "Couldn't copy",
                None => "Copy a blank explanation",
            };
            let file = starter(item);
            some.push(self.quiet("pop starter", words).tip("A starter file for adding this folder to Stowaway").press(move |page| {
                let done = clipboard::copy(&file);
                if let Some(pop) = &mut page.pop {
                    pop.copied = Some(done);
                }
                page.ui.stale();
            }));
        }
        vec![col(all).gap(12.0), if bare { buttons(some).above(18.0) } else { below_each_other(some) }]
    }

    fn about_folder(&mut self, step: &Step) -> Vec<El> {
        let c = self.ui.c;
        let nodes: [Node; 4] = std::array::from_fn(|_| step.node.clone());
        let [show, shrink, shift, delete] = nodes;
        let some = [
            Some(self.button("pop show", Look::Plain, Some(icons::FOLDER), here!("Show in File Explorer", "Show in Finder")).press(move |page| page.ask(Ask::OpenNode { node: show.clone() }))),
            cfg!(windows).then(|| self.button("pop shrink", Look::Plain, Some(icons::SQUEEZE), "Shrink in place").press(move |page| page.aim(Ask::CompressNode { node: shrink.clone() }))),
            Some(self.button("pop move", Look::Plain, Some(icons::MOVE), "Move to another drive").press(move |page| page.shift(Ask::MoveNode { node: shift.clone() }))),
            Some(self.button("pop delete", Look::Risk, Some(icons::BIN), "Delete").press(move |page| page.ask(Ask::DeleteNode { node: delete.clone() }))),
        ];
        let some = some.into_iter().flatten().collect();
        let folder = col((
            text("This folder", SMALL, c.soft),
            path(step.name.as_str(), BOLD, c.ink).selectable(),
            path(step.path.as_str(), BODY, c.soft).selectable(),
        ));
        vec![col((folder, part("Files", &number(step.files), c))).gap(12.0), below_each_other(some)]
    }

    /// The way to a folder, with a button for each one before it.
    pub(super) fn crumbs(&mut self, whose: &'static str, steps: Vec<String>, act: impl Fn(&mut Page, usize) + Clone + 'static) -> El {
        let c = self.ui.c;
        let last = steps.len() - 1;
        let mut all = vec![];
        for (n, name) in steps.into_iter().enumerate() {
            if n > 0 {
                all.push(chevron(c.soft, 0.0).margins(0.0, 3.0, 0.0, 1.0));
            }
            let of = id(("crumb", whose, n));
            let words = |ink| text(name.as_str(), SMALL, ink).wrap(Wrap::Cut).pads(2.0, 6.0, 2.0, 6.0).radius(5.0).id(of);
            if n == last {
                all.push(words(c.ink).weight(600));
                continue;
            }
            let over = self.ui.over(of);
            let act = act.clone();
            all.push(words(c.soft.mix(c.ink, over)).back(c.raised.mix(c.ink, 0.05).a(over)).ring(-2.0).press(move |page| act(page, n)));
        }
        row(all).tail().across(Place::Middle)
    }
}

#[cfg(test)]
impl Page {
    /// Where the slab with this name can be pressed, if any of it can be seen.
    pub(super) fn slab(&self, name: &str) -> Option<crate::ui::shape::Point> {
        let pop = self.pop.as_ref()?;
        let n = pop.lines.iter().position(|l| l.name == name)?;
        let (r, view) = (self.ui.rect(id("pieces"))?, self.ui.rect(id("parts"))?);
        let steps = |from: f32, long: f32| (1..(long / 3.0) as usize).map(move |n| from + n as f32 * 3.0);
        let stack = pop.stack.as_ref()?.borrow();
        let all: Vec<_> = steps(view.y, view.h).flat_map(|y| steps(r.x, r.w).map(move |x| (x, y))).filter(|p| stack.at((p.0 - r.x, p.1 - r.y)) == Some(n)).collect();
        all.get(all.len() / 2).copied()
    }

    /// The names of the folders that are open, and the line that is marked.
    pub(super) fn opened(&self) -> (Vec<&str>, Option<&str>) {
        let Some(pop) = &self.pop else { return (vec![], None) };
        let marked = pop.lines.iter().find(|l| self.ui.lit_within(line_id(l)));
        (pop.trail.iter().map(|s| s.name.as_str()).collect(), marked.map(|l| l.name.as_str()))
    }
}

/// An arrow that says there is more, pointing right or, at 1, down.
pub fn chevron(c: Colour, down: f32) -> El {
    drawn(6.0, 12.0, move |g: &mut Gfx, r: Rect| {
        let turn = down * std::f32::consts::FRAC_PI_2;
        let (x, y) = r.middle();
        let at = |dx: f32, dy: f32| (x + dx * turn.cos() - dy * turn.sin(), y + dx * turn.sin() + dy * turn.cos());
        g.lines(&[at(-1.8, -3.6), at(1.8, 0.0), at(-1.8, 3.6)], 1.5, c);
    })
}

/// How high a line is when they are in a list.
fn line_height(line: &Line) -> f32 {
    if line.about.is_some() { 64.0 } else { 48.0 }
}

fn part(term: &str, words: &str, c: crate::ui::colour::Slate) -> El {
    col((text(term, SMALL, c.soft), path(words, BODY, c.ink).selectable()))
}

fn below_each_other(some: Vec<El>) -> El {
    col(some).gap(8.0).above(18.0)
}

/// A file ready to be filled in and sent to the project.
fn starter(item: &Item) -> String {
    let quoted = |text: &str| serde_json::to_string(text).unwrap_or_default();
    [
        format!("name = {}", quoted(&item.name)),
        "verdict = \"yours\" # safe, yours or keep".into(),
        format!("paths = [{}]", quoted(&item.pattern)),
        "what = \"\"".into(),
        "if_deleted = \"\"".into(),
        "how = \"\"".into(),
        "icon = \"folder\"".into(),
        String::new(),
    ]
    .join("\n")
}
