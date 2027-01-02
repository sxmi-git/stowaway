//! What the pointer and the keyboard do, passed on to what is on the page.

use super::edit::{Did, Edit};
use super::el::{El, Id, Poke, What};
use super::shape::Point;
use super::{Drag, Key, Mods, Pointer, Ui, clipboard, paint, text};
use crate::page::Page;
use std::cell::RefCell;
use std::rc::Rc;

/// What is at a point, from the outside in.
fn hit(el: &El, p: Point, path: &mut Vec<Id>) -> bool {
    if el.s.clips && !el.rect.has(p) {
        return false;
    }
    path.push(el.id);
    if el.kids.iter().rev().any(|kid| hit(kid, p, path)) {
        return true;
    }
    let solid = el.answers() || el.named || el.modal || el.s.back.a > 0.0 || el.on.menu.is_some() || matches!(el.what, What::Text(_));
    if solid && el.rect.has(p) {
        return true;
    }
    path.pop();
    false
}

/// The way to something, from the outside in.
fn way<'a>(el: &'a El, to: Id, path: &mut Vec<&'a El>) -> bool {
    path.push(el);
    if el.id == to || el.kids.iter().any(|kid| way(kid, to, path)) {
        return true;
    }
    path.pop();
    false
}

/// What lies on top and lets nothing below it be reached, or everything.
fn reach(tree: &El) -> &El {
    tree.kids.iter().rev().find(|k| k.modal).unwrap_or(tree)
}

/// Everything the keyboard can go to, in order.
fn stops(el: &El, all: &mut Vec<Id>) {
    if el.stops && !el.off {
        all.push(el.id);
    }
    el.kids.iter().for_each(|kid| stops(kid, all));
}

impl Ui {
    /// The innermost thing under the pointer that fits.
    fn inner(&self, fits: impl Fn(&El) -> bool) -> Option<&El> {
        self.under.iter().rev().filter_map(|id| self.tree.find(*id)).find(|el| fits(el))
    }

    fn edit_of(&self, of: Id) -> Option<Rc<RefCell<Edit>>> {
        match &self.tree.find(of)?.what {
            What::Field(field) => Some(field.edit.clone()),
            _ => None,
        }
    }

    /// Whether what has the keyboard is still there.
    fn check_focus(&mut self) {
        if self.focus.is_some_and(|f| self.tree.find(f).is_none()) {
            self.focus = None;
        }
    }
}

impl Page {
    /// Draws the window as it is at a time. Says whether anybody could see it;
    /// an error means that the graphics card is gone.
    pub fn frame(&mut self, now: f64) -> super::gfx::Result<bool> {
        self.ui.passed = (now - self.ui.now).clamp(0.0, 50.0) as f32;
        self.ui.now = now;
        for act in self.ui.due() {
            act(self);
        }
        let (passed, calm) = (self.ui.passed, self.ui.calm);
        let mut rolled = false;
        for scroll in self.ui.scrolls.values_mut() {
            rolled |= scroll.step(passed, calm);
        }
        self.ui.stale |= rolled;
        if std::mem::take(&mut self.ui.stale) {
            let tree = self.write();
            self.ui.lay(tree);
            for act in std::mem::take(&mut self.ui.after) {
                act(self);
            }
            self.ui.check_focus();
            // Something else can be under the pointer now.
            self.look_under();
            if rolled && self.ui.drag.is_none() {
                self.pointer_moves(self.ui.mouse);
            }
        }
        self.ui.paint()
    }

    /// Finds out what the pointer is on, and tells whatever wants to know.
    fn look_under(&mut self) {
        let mut path = vec![];
        if let Some(p) = self.ui.mouse {
            hit(&self.ui.tree, p, &mut path);
        }
        if path == self.ui.under {
            return;
        }
        let was = std::mem::replace(&mut self.ui.under, path);
        let now = &self.ui.under;
        let left: Vec<Id> = was.iter().filter(|id| !now.contains(id)).copied().collect();
        let came: Vec<Id> = now.iter().filter(|id| !was.contains(id)).copied().collect();
        self.ui.stale |= left.iter().chain(&came).any(|id| self.ui.watched.contains(id));
        let acts = |list: &[Id]| -> Vec<_> { list.iter().filter_map(|id| self.ui.tree.find(*id)).map(|el| (el.on.over.clone(), el.on.poke.clone())).collect() };
        let (left, came) = (acts(&left), acts(&came));
        for (over, poke) in left {
            if let Some(over) = over {
                over(self, false);
            }
            if let Some(poke) = poke {
                poke(self, Poke::Out, (0.0, 0.0));
            }
        }
        for over in came.into_iter().filter_map(|c| c.0) {
            over(self, true);
        }
    }

    /// Tells the drawing under the pointer about it.
    fn poke(&mut self, how: Poke) {
        let Some((x, y)) = self.ui.mouse else { return };
        let Some(el) = self.ui.inner(|el| el.on.poke.is_some()) else { return };
        let (act, r) = (el.on.poke.clone(), el.rect);
        if let Some(act) = act {
            act(self, how, (x - r.x, y - r.y));
        }
    }

    pub fn pointer_moves(&mut self, at: Option<Point>) {
        if self.ui.mouse != at {
            self.ui.still = self.ui.now;
            self.ui.quiet = false;
            self.ui.moving |= self.ui.shown.is_some();
            if self.ui.tip.take().is_some() {
                self.ui.moving = true;
            }
        }
        self.ui.mouse = at;
        if let (Some(p), Some(_)) = (at, &self.ui.drag) {
            return self.drag(p);
        }
        self.ui.pointer = Pointer::Arrow;
        self.look_under();
        let typed = self.ui.inner(|el| match &el.what {
            What::Field(_) => true,
            What::Text(words) => words.selectable,
            _ => el.answers(),
        });
        if typed.is_some_and(|el| matches!(el.what, What::Field(_) | What::Text(_)) && el.on.press.is_none()) {
            self.ui.pointer = Pointer::Text;
        }
        if let Some((_, pointer)) = self.ui.inner(El::answers).and_then(|el| el.on.pull.as_ref()) {
            self.ui.pointer = *pointer;
        }
        self.poke(Poke::Over);
        // A bar is lighter while the pointer is on it.
        self.ui.moving |= at.is_some_and(|p| self.bar_at(p).is_some());
    }

    /// The bar under the pointer, and what it moves.
    fn bar_at(&self, p: Point) -> Option<(Id, super::shape::Rect, super::shape::Rect)> {
        let el = self.ui.inner(|el| el.s.scrolls)?;
        let bar = self.ui.scroll(el.id).bar(&el.rect)?;
        (p.0 >= bar.x && el.rect.has(p)).then_some((el.id, bar, el.rect))
    }

    fn drag(&mut self, p: Point) {
        match self.ui.drag {
            Some(Drag::Bar(of, grip)) => {
                let Some(r) = self.ui.rect(of) else { return };
                let Some(scroll) = self.ui.scrolls.get_mut(&of) else { return };
                let Some(bar) = scroll.bar(&r) else { return };
                let part = ((p.1 - grip - r.y) / (scroll.view - bar.h).max(1.0)).clamp(0.0, 1.0);
                scroll.jump(part * scroll.end());
            }
            Some(Drag::Text(of, from)) => {
                if let Some(to) = self.letter_at(of, p) {
                    self.ui.chosen = Some((of, from, to));
                }
            }
            Some(Drag::Field(of)) => {
                if let (Some(at), Some(edit)) = (self.gap_at(of, p), self.ui.edit_of(of)) {
                    let mut edit = edit.borrow_mut();
                    (edit.caret, edit.since) = (at, self.ui.now);
                }
            }
            Some(Drag::Pull(of, grip)) => self.pull(of, (p.0 - grip.0, p.1 - grip.1), false),
            None => {}
        }
        self.ui.stale = true;
    }

    fn pull(&mut self, of: Id, to: Point, done: bool) {
        if let Some((act, _)) = self.ui.tree.find(of).and_then(|el| el.on.pull.clone()) {
            act(self, to, done);
        }
    }

    /// Which letter of a text on the page is at a point.
    fn letter_at(&mut self, of: Id, (x, y): Point) -> Option<u32> {
        let el = self.ui.tree.find(of)?;
        let What::Text(words) = &el.what else { return None };
        let r = el.inner();
        let (shaped, dx) = paint::placed(&mut self.ui.letters, words, r.w);
        Some(shaped.at((x - r.x - dx, y - r.y)))
    }

    /// Between which letters of a field a point is.
    fn gap_at(&mut self, of: Id, (x, _): Point) -> Option<usize> {
        let el = self.ui.tree.find(of)?;
        let What::Field(field) = &el.what else { return None };
        let edit = field.edit.borrow();
        let shaped = self.ui.letters.shape(&edit.text(), field.font, None, text::Wrap::Cut, text::Side::Left, &vec![]);
        Some(shaped.at((x - el.inner().x + edit.shift, 2.0)) as usize)
    }

    /// `clicks` is 2 for the second press of a double-click.
    pub fn pointer_down(&mut self, at: Point, mods: Mods, clicks: u32) {
        self.pointer_moves(Some(at));
        self.ui.still = f64::MAX;
        self.pressed_beside(at);
        self.look_under();
        self.ui.keyed = false;
        self.ui.chosen = None;
        self.ui.no_card();
        self.ui.stale = true;
        if let Some((of, bar, r)) = self.bar_at(at) {
            if bar.has(at) {
                self.ui.drag = Some(Drag::Bar(of, at.1 - bar.y));
            } else if let Some(scroll) = self.ui.scrolls.get_mut(&of) {
                // A page up or down, toward the pointer.
                scroll.glide(scroll.goal + if at.1 < bar.y { -r.h } else { r.h } * 0.9);
            }
            return;
        }
        let stop = self.ui.inner(|el| el.stops && !el.off).map(|el| el.id);
        if stop.is_some() || !self.has_modal() {
            self.ui.focus = stop;
        }
        let down = self.ui.inner(|el| el.on.down.is_some() || el.answers()).and_then(|el| Some((el.on.down.clone()?, el.on.pull.is_some())));
        if let Some((act, pulls)) = down {
            act(self);
            if !pulls {
                return;
            }
        }
        if let Some(el) = self.ui.inner(El::answers).filter(|el| el.on.pull.is_some()) {
            match el.on.twice.clone().filter(|_| clicks == 2) {
                Some(twice) => twice(self),
                None => self.ui.drag = Some(Drag::Pull(el.id, (at.0 - el.rect.x, at.1 - el.rect.y))),
            }
            return;
        }
        let target = self.ui.inner(|el| el.answers() || matches!(&el.what, What::Text(w) if w.selectable)).map(|el| (el.id, el.off, el.on.press.is_some() || el.on.twice.is_some()));
        let Some((of, off, presses)) = target else { return };
        if let Some(edit) = self.ui.edit_of(of) {
            let Some(gap) = self.gap_at(of, at) else { return };
            let mut edit = edit.borrow_mut();
            edit.since = self.ui.now;
            match clicks {
                2 => return edit.choose_word(gap),
                3.. => return edit.select_all(),
                _ => {}
            }
            edit.caret = gap;
            if !mods.shift {
                edit.anchor = gap;
            }
            self.ui.drag = Some(Drag::Field(of));
        } else if presses && !off {
            self.ui.held = Some(of);
            (self.mods, self.clicks) = (mods, clicks);
        } else if let Some(from) = self.letter_at(of, at) {
            self.ui.drag = Some(Drag::Text(of, from));
        } else {
            (self.mods, self.clicks) = (mods, clicks);
            self.poke(if clicks == 2 { Poke::Twice } else { Poke::Press });
        }
    }

    pub fn pointer_up(&mut self, at: Point) {
        self.ui.still = self.ui.now;
        let drag = self.ui.drag.take();
        let dragged = drag.is_some();
        let held = self.ui.held.take();
        self.ui.stale = true;
        if let Some(Drag::Pull(of, grip)) = drag {
            self.pull(of, (at.0 - grip.0, at.1 - grip.1), true);
        }
        self.pointer_moves(Some(at));
        let Some(of) = held.filter(|of| !dragged && self.ui.under.contains(of)) else { return };
        let Some(el) = self.ui.tree.find(of).filter(|el| !el.off) else { return };
        let (press, twice) = (el.on.press.clone(), el.on.twice.clone());
        if let Some(press) = press {
            press(self);
        }
        if self.clicks == 2 && let Some(twice) = twice {
            twice(self);
        }
    }

    /// The right button.
    pub fn pointer_menu(&mut self, at: Point) {
        self.pointer_moves(Some(at));
        self.pressed_beside(at);
        self.look_under();
        self.ui.still = f64::MAX;
        self.ui.no_card();
        self.ui.stale = true;
        let menu = self.ui.inner(|el| el.on.menu.is_some()).and_then(|el| el.on.menu.clone());
        match menu {
            Some(menu) => menu(self, at),
            None => self.poke(Poke::Menu),
        }
    }

    pub fn wheel(&mut self, at: Point, by: f32) {
        self.pointer_moves(Some(at));
        let over: Vec<Id> = self.ui.under.iter().rev().copied().collect();
        for of in over {
            let of = match self.ui.tree.find(of) {
                Some(El { rolls: Some(other), .. }) => *other,
                Some(el) if el.s.scrolls => of,
                _ => continue,
            };
            let Some(scroll) = self.ui.scrolls.get_mut(&of) else { continue };
            let to = (scroll.goal + by).clamp(0.0, scroll.end());
            if to != scroll.goal {
                scroll.goal = to;
                self.ui.no_card();
                self.ui.stale = true;
                self.ui.still = self.ui.now;
                return;
            }
        }
    }

    pub fn has_modal(&self) -> bool {
        self.ui.tree.kids.iter().any(|k| k.modal)
    }

    /// Says whether the key meant anything.
    pub fn key(&mut self, key: Key, mods: Mods) -> bool {
        self.mods = mods;
        self.ui.hush();
        // As in a browser and in File Explorer.
        if key == Key::Left && mods.alt && !mods.ctrl && !mods.shift {
            self.back();
            return true;
        }
        // From what has the keyboard outwards, whoever wants it first.
        let from = self.ui.focus.unwrap_or(reach(&self.ui.tree).id);
        let mut path = vec![];
        way(&self.ui.tree, from, &mut path);
        let acts: Vec<_> = path.iter().rev().filter_map(|el| el.on.keys.clone()).collect();
        for act in acts {
            if act(self, key, mods) {
                return true;
            }
        }
        if let Some(edit) = self.ui.focus.and_then(|f| self.ui.edit_of(f)) {
            let did = edit.borrow_mut().key(key, mods);
            edit.borrow_mut().since = self.ui.now;
            match did {
                Did::Nothing => {}
                Did::Moved => return true,
                Did::Changed => return self.changed(),
                Did::Copy(text, changed) => {
                    clipboard::copy(&text);
                    return !changed || self.changed();
                }
                Did::Paste => {
                    let text = clipboard::paste().unwrap_or_default();
                    return edit.borrow_mut().type_in(&text) && self.changed();
                }
            }
        }
        if !self.has_modal() && self.hotkey(key, mods) {
            return true;
        }
        match key {
            Key::Tab if !mods.ctrl && !mods.alt => self.tab(!mods.shift),
            Key::Enter | Key::Space if !mods.ctrl && !mods.alt => return self.press_focused(key),
            Key::Menu => return self.menu_by_key(),
            Key::F(10) if mods.shift => return self.menu_by_key(),
            Key::Letter('C') if mods.ctrl => return self.copy_chosen(),
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End if !mods.ctrl && !mods.alt => return self.scroll_by_key(key),
            _ => return false,
        }
        true
    }

    fn changed(&mut self) -> bool {
        let change = self.ui.focus.and_then(|f| self.ui.tree.find(f)).and_then(|el| el.on.change.clone());
        if let Some(change) = change {
            change(self);
        }
        true
    }

    pub fn typed(&mut self, text: &str) {
        let Some(edit) = self.ui.focus.and_then(|f| self.ui.edit_of(f)) else { return };
        edit.borrow_mut().since = self.ui.now;
        let typed = edit.borrow_mut().type_in(text);
        self.ui.stale = true;
        if typed {
            self.changed();
        }
    }

    fn tab(&mut self, on: bool) {
        let mut all = vec![];
        stops(reach(&self.ui.tree), &mut all);
        if all.is_empty() {
            return;
        }
        let at = self.ui.focus.and_then(|f| all.iter().position(|id| *id == f));
        let next = match at {
            Some(at) => (at + if on { 1 } else { all.len() - 1 }) % all.len(),
            None if on => 0,
            None => all.len() - 1,
        };
        self.ui.focus_seen(all[next]);
        self.ui.reveal(all[next]);
        // What is typed next replaces what is in the field.
        if let Some(edit) = self.ui.edit_of(all[next]) {
            edit.borrow_mut().select_all();
            edit.borrow_mut().since = self.ui.now;
        }
    }

    fn press_focused(&mut self, key: Key) -> bool {
        let Some(el) = self.ui.focus.and_then(|f| self.ui.tree.find(f)).filter(|el| !el.off) else {
            return key == Key::Space && self.scroll_by_key(Key::PageDown);
        };
        let Some(press) = el.on.press.clone() else { return false };
        self.ui.keyed = true;
        self.clicks = 1;
        press(self);
        true
    }

    /// The menu key does the same as the right button, beside what has the
    /// keyboard.
    fn menu_by_key(&mut self) -> bool {
        let Some(focus) = self.ui.focus else { return false };
        let mut path = vec![];
        way(&self.ui.tree, focus, &mut path);
        let Some(r) = path.last().map(|el| el.rect) else { return false };
        let Some(menu) = path.iter().rev().find_map(|el| el.on.menu.clone()) else { return false };
        menu(self, (r.x + 24.0, r.bottom()));
        true
    }

    fn copy_chosen(&mut self) -> bool {
        let Some((of, from, to)) = self.ui.chosen else { return false };
        let Some(What::Text(words)) = self.ui.tree.find(of).map(|el| &el.what) else { return false };
        let letters: Vec<u16> = words.text.encode_utf16().collect();
        let (from, to) = (from.min(to) as usize, (from.max(to) as usize).min(letters.len()));
        from < to && clipboard::copy(&String::from_utf16_lossy(&letters[from..to]))
    }

    fn scroll_by_key(&mut self, key: Key) -> bool {
        // Not one that shows all it has.
        let can = |el: &El| el.s.scrolls && self.ui.scroll(el.id).overflows();
        fn first(el: &El, can: &dyn Fn(&El) -> bool) -> Option<Id> {
            if can(el) { Some(el.id) } else { el.kids.iter().find_map(|kid| first(kid, can)) }
        }
        let mut path = vec![];
        if let Some(focus) = self.ui.focus {
            way(&self.ui.tree, focus, &mut path);
        }
        let of = path.iter().rev().find(|el| can(el)).map(|el| el.id).or_else(|| first(reach(&self.ui.tree), &can));
        let Some(scroll) = of.and_then(|of| self.ui.scrolls.get_mut(&of)) else { return false };
        let page = scroll.view * 0.9;
        let to = match key {
            Key::Up => scroll.goal - 40.0,
            Key::Down => scroll.goal + 40.0,
            Key::PageUp => scroll.goal - page,
            Key::PageDown => scroll.goal + page,
            Key::Home => 0.0,
            _ => f32::MAX,
        };
        scroll.glide(to);
        true
    }

    /// The window got the keyboard, or lost it.
    pub fn woke(&mut self, awake: bool) {
        self.ui.awake = awake;
        self.ui.stale = true;
        if !awake {
            self.ui.tip = None;
            self.ui.no_card();
            self.let_go();
        }
    }

    /// Whatever is being pressed or dragged isn't any more.
    pub fn let_go(&mut self) {
        (self.ui.held, self.ui.drag) = (None, None);
        self.ui.stale = true;
    }

    /// The window has another size, or is on a screen with another scale.
    pub fn resized(&mut self, size: (f32, f32), scale: f32) {
        self.ui.size = size;
        self.ui.letters.rescale(scale);
        self.ui.stale = true;
    }
}
