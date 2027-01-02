//! A small toolkit for the window: `el.rs` is what pages are made of,
//! `layout.rs` puts that in its place, `paint.rs` draws it with `gfx.rs`, and
//! `events.rs` passes on what the pointer and the keyboard do.

pub mod card;
#[cfg_attr(target_os = "macos", path = "../mac/clipboard.rs")]
pub mod clipboard;
pub mod colour;
pub mod edit;
pub mod el;
mod events;
#[cfg_attr(target_os = "macos", path = "../mac/gfx.rs")]
pub mod gfx;
#[cfg(windows)]
mod glyphs;
mod layout;
#[cfg_attr(target_os = "macos", path = "../mac/matrix.rs")]
pub mod matrix;
pub mod motion;
pub mod paint;
mod path;
#[cfg_attr(target_os = "macos", path = "../mac/setter.rs")]
mod setter;
pub mod shape;
mod soft;
pub mod text;

use card::Shown;
use colour::{Colour, LIGHT, Slate, TINT};
use el::{Act, El, Id, What, id};
use gfx::{Gfx, Picture};
pub use layout::BAR;
use motion::{Curve, Ease, Play, Pose, QUICK};
use shape::{EVERYWHERE, Point, Rect};
use crate::page::Page;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use text::Letters;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Space,
    Tab,
    Escape,
    Backspace,
    Delete,
    /// No Mac has this one.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Insert,
    Menu,
    F(u8),
    /// In upper case.
    Letter(char),
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// How the pointer looks.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Pointer {
    #[default]
    Arrow,
    Hand,
    Text,
    /// For what can be moved up and down, or to the sides.
    Down,
    Across,
}

/// Where something that scrolls is.
#[derive(Default, Clone, Copy, Debug)]
pub struct Scroll {
    at: f32,
    goal: f32,
    /// How much of it can be seen, and how much there is.
    pub view: f32,
    pub all: f32,
}

impl Scroll {
    pub fn at(&self) -> f32 {
        self.at
    }

    /// Whether there is more than can be seen, and so a bar.
    pub fn overflows(&self) -> bool {
        self.all > self.view + 0.5
    }

    fn end(&self) -> f32 {
        (self.all - self.view).max(0.0)
    }

    fn measured(&mut self, view: f32, all: f32) {
        (self.view, self.all) = (view, all);
        (self.at, self.goal) = (self.at.clamp(0.0, self.end()), self.goal.clamp(0.0, self.end()));
    }

    pub fn jump(&mut self, to: f32) {
        (self.at, self.goal) = (to.max(0.0), to.max(0.0));
    }

    fn glide(&mut self, to: f32) {
        self.goal = to.clamp(0.0, self.end());
    }

    /// Says whether it is still on its way.
    fn step(&mut self, passed: f32, calm: bool) -> bool {
        if self.at == self.goal {
            return false;
        }
        self.at += (self.goal - self.at) * (1.0 - (-passed / 55.0).exp());
        if calm || (self.goal - self.at).abs() < 0.4 {
            self.at = self.goal;
        }
        true
    }

    /// The bar and the part of it that can be moved, along the right of a box.
    fn bar(&self, r: &Rect) -> Option<Rect> {
        if !self.overflows() || self.view <= 0.0 {
            return None;
        }
        let long = (self.view * self.view / self.all).max(24.0).min(self.view);
        let y = (self.view - long) * self.at / self.end().max(1.0);
        Some(Rect::new(r.right() - layout::BAR, r.y + y, layout::BAR, long))
    }
}

/// What to do with the new things in a list whose others move over.
#[derive(Clone, Copy, PartialEq)]
pub enum Fresh {
    Leave,
    Appear,
    Flash,
}

/// Something that is no longer on the page but still goes away.
struct Ghost {
    /// What it is drawn over.
    host: Id,
    el: El,
    clip: Rect,
}

/// A press that goes on.
enum Drag {
    /// How far down the bar it was taken.
    Bar(Id, f32),
    Text(Id, u32),
    Field(Id),
    /// Where it was taken, from its corner.
    Pull(Id, Point),
}

pub struct Ui {
    pub gfx: Option<Gfx>,
    pub letters: Letters,
    pub c: Slate,
    /// Of the window.
    pub size: (f32, f32),
    pub now: f64,
    /// Since the last picture, at most 50.
    pub passed: f32,
    pub calm: bool,
    pub pointer: Pointer,
    /// Whether the window has the keyboard.
    pub awake: bool,
    tree: El,
    scrolls: HashMap<Id, Scroll>,
    eases: HashMap<Id, (Ease, u32)>,
    follows: HashMap<Id, (f32, u32)>,
    plays: HashMap<Id, Vec<Play>>,
    ghosts: Vec<Ghost>,
    leaving: Vec<(Id, Id, Play)>,
    glides: Vec<(Id, Fresh)>,
    reveals: Vec<Id>,
    later: Vec<(f64, Act)>,
    after: Vec<Act>,
    /// The page has to be written anew.
    stale: bool,
    moving: bool,
    turn: u32,
    mouse: Option<Point>,
    /// What the pointer is on, from the outside in.
    under: Vec<Id>,
    held: Option<Id>,
    drag: Option<Drag>,
    focus: Option<Id>,
    /// The focus came from the keyboard, so it is shown.
    keyed: bool,
    watched: HashSet<Id>,
    chosen: Option<(Id, u32, u32)>,
    /// Since when the pointer is still, and the tip that is shown.
    still: f64,
    tip: Option<(String, Point)>,
    /// The card beside the pointer. Nothing is shown after a press until the
    /// pointer moves again.
    shown: Option<Shown>,
    quiet: bool,
    was: Option<(Picture, f64)>,
    /// Whether what is behind the window can be seen through it.
    through: bool,
    /// Whether anything was blurred yet.
    warm: bool,
    /// Something to see through it in a picture.
    #[cfg(test)]
    pub scene: bool,
    #[cfg(test)]
    drawn: Option<(Colour, Picture)>,
}

impl Ui {
    pub fn new(gfx: Option<Gfx>, scale: f32, size: (f32, f32)) -> gfx::Result<Ui> {
        Ok(Ui {
            gfx,
            letters: Letters::new(scale)?,
            c: LIGHT,
            size,
            now: 0.0,
            passed: 0.0,
            calm: false,
            pointer: Pointer::Arrow,
            awake: true,
            tree: El::new(What::Box),
            scrolls: HashMap::new(),
            eases: HashMap::new(),
            follows: HashMap::new(),
            plays: HashMap::new(),
            ghosts: vec![],
            leaving: vec![],
            glides: vec![],
            reveals: vec![],
            later: vec![],
            after: vec![],
            stale: true,
            moving: false,
            turn: 0,
            mouse: None,
            under: vec![],
            held: None,
            drag: None,
            focus: None,
            keyed: false,
            watched: HashSet::new(),
            chosen: None,
            still: 0.0,
            tip: None,
            shown: None,
            quiet: false,
            was: None,
            through: false,
            warm: false,
            #[cfg(test)]
            scene: false,
            #[cfg(test)]
            drawn: None,
        })
    }

    /// Something has changed, so the page is written anew.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    // ---- What moves -----------------------------------------------------------

    /// A number that travels to `goal` whenever that changes. The first time it
    /// is there already.
    pub fn ease(&mut self, of: Id, goal: f32, time: f32, curve: Curve) -> f32 {
        self.ease_from(of, goal, goal, time, curve)
    }

    /// The same, from somewhere else the first time.
    pub fn ease_from(&mut self, of: Id, first: f32, goal: f32, time: f32, curve: Curve) -> f32 {
        let (now, calm, turn) = (self.now, self.calm, self.turn);
        let (ease, used) = self.eases.entry(of).or_insert_with(|| (Ease::at(first), turn));
        *used = turn;
        if calm {
            *ease = Ease::at(goal);
            return goal;
        }
        ease.aim(goal, now, time, curve);
        self.stale |= !ease.over(now);
        ease.value(now)
    }

    /// A number that keeps close behind `goal`, from nothing.
    pub fn follow(&mut self, of: Id, goal: f32) -> f32 {
        let (at, used) = self.follows.entry(of).or_insert((0.0, self.turn));
        *used = self.turn;
        *at = if self.calm { goal } else { motion::follow(*at, goal, self.passed) };
        self.stale |= *at != goal;
        *at
    }

    /// How much the pointer is on something, from 0 to 1.
    pub fn over(&mut self, of: Id) -> f32 {
        self.watched.insert(of);
        let on = self.under.contains(&of) && self.drag.is_none();
        self.ease(id((of, "over")), on as u8 as f32, QUICK, Curve::Ease)
    }

    /// Whether the pointer is on something right now.
    pub fn on(&mut self, of: Id) -> bool {
        self.watched.insert(of);
        self.under.contains(&of)
    }

    /// Whether something is pressed right now.
    pub fn held(&mut self, of: Id) -> bool {
        self.watched.insert(of);
        self.held == Some(of) && self.under.contains(&of)
    }

    /// Whether something is being dragged.
    pub fn pulled(&self, of: Id) -> bool {
        matches!(self.drag, Some(Drag::Pull(what, _)) if what == of)
    }

    /// Whether the keyboard is at something, and shows it.
    pub fn lit(&self, of: Id) -> bool {
        self.keyed && self.focus == Some(of)
    }

    /// The same for something in it.
    pub fn lit_within(&self, of: Id) -> bool {
        self.keyed && self.focus.is_some_and(|focus| focus == of || self.within(focus, of))
    }

    /// Whether one thing is somewhere in another.
    pub fn within(&self, inner: Id, outer: Id) -> bool {
        self.tree.find(outer).is_some_and(|el| el.find(inner).is_some())
    }

    pub fn play(&mut self, of: Id, play: Play) {
        if self.calm {
            return;
        }
        let list = self.plays.entry(of).or_default();
        if play.glides {
            list.retain(|p| !p.glides);
        }
        list.push(Play { start: self.now, ..play });
        self.moving = true;
    }

    pub fn settle(&mut self, of: Id) {
        self.plays.remove(&of);
    }

    fn pose(&self, of: Id) -> Pose {
        self.plays.get(&of).map_or(Pose::STILL, |list| list.iter().fold(Pose::STILL, |pose, p| pose.with(&p.pose(self.now))))
    }

    /// Lets something go on being seen over `host` after it is gone from the
    /// page.
    pub fn leave(&mut self, of: Id, host: Id, play: Play) {
        if !self.calm {
            self.leaving.push((of, host, play.holds()));
        }
    }

    /// Whatever moves within a list by the next change travels there.
    pub fn glide(&mut self, list: Id, fresh: Fresh) {
        if !self.calm {
            self.glides.push((list, fresh));
        }
    }

    /// Does something after a while.
    pub fn later(&mut self, ms: f32, act: Act) {
        self.later.push((self.now + ms as f64, act));
    }

    /// Does something once the page is written anew and everything has its place.
    pub fn after(&mut self, act: impl Fn(&mut Page) + 'static) {
        self.after.push(Rc::new(act));
        self.stale = true;
    }

    fn due(&mut self) -> Vec<Act> {
        let now = self.now;
        let (due, later) = std::mem::take(&mut self.later).into_iter().partition::<Vec<_>, _>(|l| l.0 <= now);
        self.later = later;
        due.into_iter().map(|l| l.1).collect()
    }

    /// What pressing something does, if it can be pressed.
    pub fn act_of(&self, of: Id) -> Option<Act> {
        self.tree.find(of).filter(|el| !el.off).and_then(|el| el.on.press.clone())
    }

    // ---- Where things are -----------------------------------------------------

    pub fn rect(&self, of: Id) -> Option<Rect> {
        self.tree.find(of).map(|el| el.rect)
    }

    pub fn scroll(&self, of: Id) -> Scroll {
        self.scrolls.get(&of).copied().unwrap_or_default()
    }

    pub fn scroll_to(&mut self, of: Id, to: f32) {
        self.scrolls.entry(of).or_default().jump(to);
        self.stale = true;
    }

    /// Scrolls just far enough to show something once the page is written.
    pub fn reveal(&mut self, of: Id) {
        self.reveals.push(of);
        self.stale = true;
    }

    /// The same for part of something that scrolls, where the first `top`
    /// pixels are covered.
    pub fn reveal_part(&mut self, of: Id, (from, to): (f32, f32), top: f32) {
        let scroll = self.scrolls.entry(of).or_default();
        if from - top < scroll.goal {
            scroll.jump(from - top);
        } else if to > scroll.goal + scroll.view {
            scroll.jump(to - scroll.view);
        }
        self.stale = true;
    }

    /// The same, but it goes there instead of jumping.
    pub fn slide_part(&mut self, of: Id, (from, to): (f32, f32)) {
        let scroll = self.scrolls.entry(of).or_default();
        if from < scroll.goal {
            scroll.glide(from);
        } else if to > scroll.goal + scroll.view {
            scroll.glide(to - scroll.view);
        }
        self.stale = true;
    }

    /// Which rows of a long list can be seen, when they are all this high and
    /// begin so far down.
    pub fn seen(&self, of: Id, top: f32, high: f32, n: usize) -> std::ops::Range<usize> {
        let scroll = self.scroll(of);
        let view = if scroll.view > 0.0 { scroll.view } else { self.size.1 };
        let from = ((scroll.at - top) / high).floor().max(0.0) as usize;
        let to = ((scroll.at + view - top) / high).ceil().max(0.0) as usize + 1;
        from.min(n)..to.min(n)
    }

    // ---- The keyboard ---------------------------------------------------------

    pub fn focused(&self) -> Option<Id> {
        self.focus
    }

    /// The part of a list that it is in.
    pub fn focused_in(&self, list: Id) -> Option<Id> {
        let focus = self.focus?;
        self.tree.find(list)?.kids.iter().find(|kid| kid.find(focus).is_some()).map(|kid| kid.id)
    }

    pub fn focus(&mut self, of: Id) {
        self.focus = Some(of);
        self.stale = true;
    }

    /// The same, and shows it if the keyboard is what is used.
    pub fn focus_seen(&mut self, of: Id) {
        self.keyed = true;
        self.focus(of);
    }

    /// No tip until the pointer moves again.
    pub fn hush(&mut self) {
        (self.tip, self.still) = (None, f64::MAX);
        self.no_card();
        self.stale = true;
    }

    pub fn blur(&mut self) {
        self.focus = None;
        self.stale = true;
    }

    // ---- One picture ----------------------------------------------------------

    /// Changes to other colours, fading over from the old ones.
    pub fn recolour(&mut self, c: Slate) {
        if self.c == c {
            return;
        }
        let (w, h) = self.size;
        if !self.calm && self.turn > 0 && let Some(mut g) = self.gfx.take() {
            let picture = g.picture(w, h, |g| {
                g.fill(&Rect::new(0.0, 0.0, w, h), 0.0, self.ground());
                self.paint_all(g);
            });
            self.was = picture.map(|p| (p, self.now));
            self.gfx = Some(g);
        }
        self.c = c;
        self.stale = true;
    }

    /// The same without fading, while somebody is choosing them.
    pub fn repaint(&mut self, c: Slate) {
        self.c = c;
        self.stale = true;
    }

    /// Where the pointer is, if it is in the window.
    pub fn mouse(&self) -> Option<Point> {
        self.mouse
    }

    /// What is behind everything else.
    fn ground(&self) -> Colour {
        if self.through && self.c.glass { self.c.ground.a(TINT) } else { self.c.ground }
    }

    /// From now on what is behind the window can be seen through it, or not any
    /// more.
    pub fn see_through(&mut self, through: bool) {
        self.through = through;
        if self.gfx.as_mut().is_some_and(|g| g.see_through(through).is_err()) {
            self.gfx = None;
        }
        self.stale = true;
    }

    pub fn is_see_through(&self) -> bool {
        self.through
    }

    /// Takes over the page as it was just written.
    fn lay(&mut self, mut tree: El) {
        let everything = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        tree.name(id("window"), 0);
        // Where rows were, with how far they have come if they are on their way.
        let mut before = vec![];
        for (list, fresh) in std::mem::take(&mut self.glides) {
            let Some(old) = self.tree.find(list) else { continue };
            let rows: HashMap<Id, f32> = old.kids.iter().map(|k| (k.id, k.rect.y - old.rect.y + self.pose(k.id).y)).collect();
            before.push((list, fresh, rows));
        }
        for (gone, host, play) in std::mem::take(&mut self.leaving) {
            let Some((el, clip)) = take(&mut self.tree, gone, EVERYWHERE) else { continue };
            let el = El { id: id((gone, "ghost", self.turn)), ..el };
            self.play(el.id, play);
            self.ghosts.push(Ghost { host, el, clip });
        }
        let bars = |scrolls: &HashMap<Id, Scroll>| scrolls.values().filter(|s| s.overflows()).count();
        let had = bars(&self.scrolls);
        tree.arrange(&mut self.letters, everything, &mut self.scrolls);
        // Some pages make room for a bar themselves.
        self.stale |= bars(&self.scrolls) != had;
        let mut again = false;
        for shown in std::mem::take(&mut self.reveals) {
            again |= bring(&tree, shown, None, &mut self.scrolls).is_some_and(|moved| moved);
        }
        if again {
            forget(&mut tree);
            tree.arrange(&mut self.letters, everything, &mut self.scrolls);
            // Long lists only have the lines in them that could be seen before.
            self.stale = true;
        }
        self.tree = tree;
        for (list, fresh, rows) in before {
            self.set_off(list, fresh, &rows);
        }
        self.turn = self.turn.wrapping_add(1);
        if self.turn.is_multiple_of(64) {
            let turn = self.turn;
            self.eases.retain(|_, (_, used)| turn.wrapping_sub(*used) < 64);
            self.follows.retain(|_, (_, used)| turn.wrapping_sub(*used) < 64);
        }
    }

    /// Lets the rows of a list travel from where they were.
    fn set_off(&mut self, list: Id, fresh: Fresh, before: &HashMap<Id, f32>) {
        let Some(now) = self.tree.find(list) else { return };
        let high = self.size.1;
        let rows: Vec<_> = now.kids.iter().filter(|k| k.rect.y < high && k.rect.bottom() > 0.0).map(|k| (k.id, k.rect.y - now.rect.y)).collect();
        for (row, y) in rows {
            match before.get(&row) {
                Some(old) if (old - y).abs() > 0.5 => self.play(row, Play::travel(0.0, (old - y).clamp(-high, high))),
                Some(_) => {}
                None if fresh == Fresh::Appear => self.play(row, Play::appear()),
                None if fresh == Fresh::Flash => {
                    self.play(row, Play::new(Pose { flash: 1.0, ..Pose::STILL }, Pose::STILL).time(1200.0).curve(Curve::Out));
                }
                None => {}
            }
        }
    }

    /// Whether another picture is needed: right away, after so long, or not
    /// until something happens.
    pub fn next(&self) -> Option<f64> {
        if self.stale || self.moving {
            return Some(0.0);
        }
        let tip = (self.tip.is_none() && self.shown.is_none() && self.mouse.is_some() && self.drag.is_none() && self.tip_here().is_some()).then(|| self.still + TIP);
        let card = self.shown.as_ref().map(|shown| shown.from).filter(|from| *from > self.now);
        let blink = self.field().map(|(_, since)| self.now + 530.0 - (self.now - since).rem_euclid(530.0));
        let first = self.later.iter().map(|l| l.0).chain(tip).chain(card).chain(blink).fold(f64::INFINITY, f64::min);
        first.is_finite().then(|| (first - self.now).max(1.0))
    }

    /// The field that has the keyboard, and since when its caret is there.
    fn field(&self) -> Option<(&El, f64)> {
        let el = self.tree.find(self.focus?).filter(|_| self.awake)?;
        match &el.what {
            What::Field(field) => Some((el, field.edit.borrow().since)),
            _ => None,
        }
    }

    /// Where the caret is, for windows that belong beside it.
    pub fn caret(&mut self) -> Option<Rect> {
        let (el, _) = self.field()?;
        let What::Field(field) = &el.what else { return None };
        let (edit, font, r) = (field.edit.clone(), field.font, el.inner());
        let edit = edit.borrow();
        let shaped = self.letters.shape(&edit.text(), font, None, text::Wrap::Cut, text::Side::Left, &vec![]);
        Some(Rect::new(r.x + shaped.gap(edit.caret as u32) - edit.shift, r.y, 1.0, r.h))
    }
}

#[cfg(test)]
impl Ui {
    /// Where something is written, for tests. What is on top comes first.
    pub fn find_text(&self, words: &str) -> Option<Rect> {
        fn find(el: &El, words: &str) -> Option<Rect> {
            let here = || matches!(&el.what, What::Text(w) if &*w.text == words).then_some(el.rect);
            el.kids.iter().rev().find_map(|kid| find(kid, words)).or_else(here)
        }
        find(&self.tree, words)
    }
}

/// How long the pointer has to be still for a tip.
const TIP: f64 = 550.0;

/// Takes something out of a page that isn't shown any more, with the part of
/// the window that it could be seen in.
fn take(el: &mut El, gone: Id, clip: Rect) -> Option<(El, Rect)> {
    let clip = if el.s.clips { clip.both(&el.rect) } else { clip };
    for kid in &mut el.kids {
        if kid.id == gone {
            return Some((std::mem::replace(kid, El::new(What::Box)), clip));
        }
        if let Some(found) = take(kid, gone, clip) {
            return Some(found);
        }
    }
    None
}

/// Scrolls whatever holds something, so that it can be seen. Nothing if it
/// isn't in here, and otherwise whether anything had to move.
fn bring(el: &El, shown: Id, holder: Option<&El>, scrolls: &mut HashMap<Id, Scroll>) -> Option<bool> {
    if el.id == shown {
        let Some(holder) = holder else { return Some(false) };
        let scroll = scrolls.get_mut(&holder.id)?;
        let (top, bottom) = (el.rect.y - holder.rect.y, el.rect.bottom() - holder.rect.bottom());
        let by = if top < 0.0 { top } else if bottom > 0.0 { bottom.min(top) } else { 0.0 };
        scroll.jump(scroll.at + by);
        return Some(by != 0.0);
    }
    let holder = if el.s.scrolls { Some(el) } else { holder };
    el.kids.iter().find_map(|k| bring(k, shown, holder, scrolls))
}

fn forget(el: &mut El) {
    el.known = [None; 2];
    el.kids.iter_mut().for_each(forget);
}

/// Draws a small round mark in the colour of a tag.
pub fn dot(g: &mut Gfx, middle: Point, c: Colour, around: Option<Colour>) {
    g.oval(middle, (3.5, 3.5), 0.0, c);
    if let Some(around) = around {
        g.ring(middle, 3.5, 1.5, around);
    }
}
