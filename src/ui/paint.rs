//! Draws a page that has been laid out.

use super::colour::Colour;
use super::el::{El, Field, Id, Now, What, Words};
use super::gfx::Gfx;
use super::motion::{Curve, Pose};
use super::shape::{Point, Rect};
use super::text::{Font, Letters, Shaped, Side, Wrap};
use super::Ui;
use std::rc::Rc;

/// How long the colours take to change.
const FADE: f64 = 260.0;

/// Text the way it is drawn in a width, and how far from the left it begins.
pub fn placed(letters: &mut Letters, words: &Words, w: f32) -> (Rc<Shaped>, f32) {
    let whole = letters.shape(&words.text, words.font, None, words.wrap, words.side, &words.marks);
    if whole.w <= w + 0.01 {
        let free = (w - whole.w).max(0.0);
        let x = match words.side {
            Side::Left => 0.0,
            Side::Middle => free / 2.0,
            Side::Right => free,
        };
        return (whole, x);
    }
    (letters.shape(&words.text, words.font, Some(w), words.wrap, words.side, &words.marks), 0.0)
}

impl Ui {
    /// Draws one picture. An error means that the graphics card is gone. Says
    /// whether anybody could see it.
    pub fn paint(&mut self) -> super::gfx::Result<bool> {
        self.moving = false;
        let done = match self.gfx.take() {
            Some(mut g) => {
                let done = self.paint_with(&mut g);
                if done.is_ok() {
                    self.gfx = Some(g);
                }
                done
            }
            None => Ok(true),
        };
        self.letters.turn();
        let now = self.now;
        self.plays.retain(|_, list| {
            // Whatever put those that hold there takes them away again.
            list.retain(|p| !p.over(if p.holds { now - 60_000.0 } else { now }));
            !list.is_empty()
        });
        self.ghosts.retain(|ghost| self.plays.get(&ghost.el.id).is_some_and(|list| list.iter().any(|p| !p.over(now))));
        self.moving |= self.plays.values().flatten().any(|p| !p.over(now)) || !self.ghosts.is_empty();
        done
    }

    fn paint_with(&mut self, g: &mut Gfx) -> super::gfx::Result<bool> {
        g.begin(self.c.ground);
        self.paint_all(g);
        self.paint_tip(g);
        self.paint_card(g);
        if let Some((picture, start)) = &self.was {
            let t = ((self.now - start) / FADE) as f32;
            if t < 1.0 {
                let (w, h) = (picture.w, picture.h);
                g.show(picture, &Rect::new(0.0, 0.0, w, h), 1.0 - Curve::Ease.at(t));
                self.moving = true;
            } else {
                self.was = None;
            }
        }
        g.end()
    }

    pub(super) fn paint_all(&mut self, g: &mut Gfx) {
        let tree = std::mem::replace(&mut self.tree, El::new(What::Box));
        self.el(g, &tree, &Rect::new(0.0, 0.0, self.size.0, self.size.1));
        self.tree = tree;
    }

    fn el(&mut self, g: &mut Gfx, el: &El, clip: &Rect) {
        let pose = self.pose(el.id);
        let alpha = pose.alpha * el.s.alpha;
        if alpha <= 0.0 {
            return;
        }
        let moved = (pose.x, pose.y, pose.wide) != (0.0, 0.0, 1.0);
        // What is on its way can be somewhere else than where it belongs.
        let far = Rect::new(-1e6, -1e6, 2e6, 2e6);
        let clip = if moved { &far } else { clip };
        if el.s.clips && !el.rect.touches(clip) && pose.cut.is_none() {
            return;
        }
        let group = el.s.whole && (alpha < 1.0 || pose.cut.is_some());
        let was = g.put(if group { 1.0 } else { alpha }, if moved { pose.matrix(&el.rect) } else { Pose::STILL.matrix(&el.rect) });
        if group {
            let cut = pose.cut.map(|(edges, radius)| {
                let [top, right, bottom, left] = edges;
                (Rect::new(el.rect.x + left, el.rect.y + top, el.rect.w - left - right, el.rect.h - top - bottom), radius)
            });
            g.layer(alpha, cut.as_ref().map(|(r, radius)| (r, *radius)));
        }
        self.surface(g, el, clip);
        if pose.flash > 0.0 {
            g.fill(&el.rect, el.s.radius, self.c.press.a(0.22 * pose.flash));
        }
        self.inside(g, el, clip);
        let line = if el.s.border.is_some() { el.s.border_width } else { 0.0 };
        let inner = if el.s.clips { clip.both(&el.rect.inset(line)) } else { *clip };
        // Round corners take more work, so only where there are any.
        let round = el.s.clips && el.s.radius > 3.0;
        if round {
            g.layer(1.0, Some((&el.rect.inset(line), el.s.radius - line)));
        } else if el.s.clips {
            g.clip(&el.rect.inset(line));
        }
        for kid in &el.kids {
            // Shadows and marks can reach a little further than the thing.
            if kid.rect.inset(-60.0).touches(&inner) || kid.s.pinned.is_some() || self.plays.contains_key(&kid.id) {
                self.el(g, kid, &inner);
            }
        }
        if round {
            g.unlayer();
        } else if el.s.clips {
            g.unclip();
        }
        if el.s.scrolls && let Some(bar) = self.scroll(el.id).bar(&el.rect.inset(line)) {
            let lively = self.under.contains(&el.id) && self.mouse.is_some_and(|p| p.0 >= bar.x);
            let thin = if lively { 2.0 } else { 2.5 };
            let bar = bar.within([2.0, thin, 2.0, thin]);
            g.fill(&bar, bar.w / 2.0, if lively { self.c.edge.mix(self.c.soft, 0.4) } else { self.c.edge });
        }
        if self.lit(el.id) && el.s.ring.is_finite() {
            let out = if el.s.ring < 0.0 { 0.0 } else { el.s.ring + 2.0 };
            g.outline(&el.rect.inset(-out), el.s.radius + out, 2.0, self.c.press);
        }
        self.ghosts(g, el.id);
        if group {
            g.unlayer();
        }
        g.back(was);
    }

    fn ghosts(&mut self, g: &mut Gfx, host: Id) {
        let (here, others) = std::mem::take(&mut self.ghosts).into_iter().partition::<Vec<_>, _>(|ghost| ghost.host == host);
        self.ghosts = others;
        for ghost in here {
            g.clip(&ghost.clip);
            self.el(g, &ghost.el, &ghost.clip);
            g.unclip();
            self.ghosts.push(ghost);
        }
    }

    /// What a box looks like: its shadow, its colour and its edge.
    fn surface(&mut self, g: &mut Gfx, el: &El, clip: &Rect) {
        let (r, s) = (&el.rect, &el.s);
        for (down, blur, c) in &s.shadows {
            if r.inset(-blur * 1.5 - down).touches(clip) {
                g.shadow(r, s.radius, *down, *blur, *c);
            }
        }
        if s.back.a > 0.0 {
            g.fill(r, s.radius, s.back);
        }
        if let Some((high, c)) = s.top_strip {
            g.clip(&Rect::new(r.x, r.y, r.w, high + 1.0));
            g.fill(r, s.radius, c);
            g.unclip();
        }
        if let Some((wide, c)) = s.left_strip {
            g.strip(r, s.radius, wide, c);
        }
        if let Some(c) = s.border {
            let left = s.left_strip.map_or(0.0, |(wide, _)| wide);
            g.clip(&Rect::new(r.x + left, r.y, r.w - left, r.h));
            g.outline(r, s.radius, s.border_width, c);
            g.unclip();
        }
        if let Some(c) = s.lip {
            // As far down as the corners face up.
            let turn = s.radius * 0.293;
            g.clip(&Rect::new(r.x + turn, r.y, r.w - turn * 2.0, turn.max(1.0) + 0.5));
            g.outline(r, s.radius, s.border_width, c);
            g.unclip();
        }
    }

    fn inside(&mut self, g: &mut Gfx, el: &El, clip: &Rect) {
        let r = el.inner();
        match &el.what {
            What::Box => {}
            What::Text(words) => self.words(g, el.id, words, &r),
            What::Icon(path, c, inside) => g.icon(path, &r, *c, *inside),
            What::Drawn(how) => how(g, r),
            What::Canvas(canvas) => {
                let (now, c) = (Now { ms: self.now, calm: self.calm, seen: *clip }, self.c);
                self.moving |= canvas.borrow_mut().draw(g, &mut self.letters, r, now, &c);
            }
            What::Field(field) => self.typed(g, el.id, field, &r),
        }
    }

    fn words(&mut self, g: &mut Gfx, of: Id, words: &Words, r: &Rect) {
        let (shaped, x) = placed(&mut self.letters, words, r.w);
        if let Some((_, from, to)) = self.chosen.filter(|c| c.0 == of && c.1 != c.2) {
            for b in shaped.boxes(from.min(to), from.max(to)) {
                g.fill(&b.moved((r.x + x, r.y)), 0.0, self.c.press.a(0.3));
            }
        }
        for &(from, to) in &shaped.marks {
            for b in shaped.boxes(from, to) {
                underline(g, (r.x + x + b.x, r.y + b.y + shaped.base + 3.0), b.w, 2.0, words.mark);
            }
        }
        if words.underlined {
            let high = words.font.line;
            for line in 0..(shaped.h / high).round() as usize {
                let y = r.y + line as f32 * high + shaped.base + 3.0;
                underline(g, (r.x + x, y), shaped.w, 1.0, words.colour);
            }
        }
        g.letters(&shaped, (r.x + x, r.y), words.colour);
        if words.struck > 0.0 {
            strike(g, (r.x + x, r.y + shaped.base), shaped.w * words.struck.min(1.0), words.font.size, words.colour);
        }
    }

    fn typed(&mut self, g: &mut Gfx, of: Id, field: &Field, r: &Rect) {
        let (ink, soft, press) = field.colours;
        let mut edit = field.edit.borrow_mut();
        let shaped = self.letters.shape(&edit.text(), field.font, None, Wrap::Cut, Side::Left, &vec![]);
        let focused = self.focus == Some(of);
        let caret = shaped.gap(edit.caret as u32);
        let most = (r.w - 2.0).max(1.0);
        edit.shift = edit.shift.min(caret).max(caret - most).min((shaped.w - most).max(0.0)).max(0.0);
        let x = r.x - edit.shift;
        g.clip(&Rect::new(r.x - 1.0, r.y, r.w + 2.0, r.h));
        let (from, to) = edit.chosen();
        if from != to && focused {
            let (a, b) = (shaped.gap(from as u32), shaped.gap(to as u32));
            g.fill(&Rect::new(x + a, r.y, b - a, r.h), 0.0, press.a(0.3));
        }
        if edit.is_empty() {
            let hint = self.letters.shape(field.hint, field.font, Some(r.w), Wrap::Cut, Side::Left, &vec![]);
            g.letters(&hint, (r.x, r.y), soft);
        } else {
            g.letters(&shaped, (x, r.y), ink);
        }
        // It blinks, beginning with being there.
        if focused && self.awake && (((self.now - edit.since) / 530.0) as i64) % 2 == 0 {
            let high = field.font.size * 1.35;
            g.fill(&Rect::new(g.snap(x + caret), r.y + (r.h - high) / 2.0, 1.0, high), 0.0, ink);
        }
        g.unclip();
    }

    /// The whole of a text that is cut off, beside the pointer.
    fn paint_tip(&mut self, g: &mut Gfx) {
        if self.tip.is_none() && self.shown.is_none() && self.mouse.is_some() && self.drag.is_none() && self.held.is_none() && self.now - self.still >= super::TIP {
            self.tip = self.tip_here().zip(self.mouse);
        }
        let Some((text, (x, y))) = self.tip.clone() else { return };
        const FONT: Font = Font::new(12.0, 17.0);
        let shaped = self.letters.shape(&text, FONT, None, Wrap::Anywhere, Side::Left, &vec![]);
        let most = (self.size.0 - 32.0).clamp(60.0, 520.0);
        let shaped = if shaped.w > most { self.letters.shape(&text, FONT, Some(most), Wrap::Anywhere, Side::Left, &vec![]) } else { shaped };
        let (w, h) = (shaped.w.min(most) + 16.0, shaped.h + 10.0);
        let x = x.min(self.size.0 - w - 8.0).max(8.0);
        let y = if y + 20.0 + h > self.size.1 - 6.0 { y - h - 6.0 } else { y + 20.0 };
        let r = Rect::new(x, y, w, h);
        g.shadow(&r, 5.0, 2.0, 8.0, Colour { a: 0.22, ..Colour::default() });
        g.fill(&r, 5.0, self.c.raised);
        g.outline(&r, 5.0, 1.0, self.c.edge);
        g.letters(&shaped, (x + 8.0, y + 5.0), self.c.ink);
    }

    /// The tip for what the pointer is on, if there is something to say.
    pub(super) fn tip_here(&self) -> Option<String> {
        let mut el = &self.tree;
        let mut tip = None;
        loop {
            if let Some(text) = &el.tip {
                tip = Some(text.clone());
            }
            if let What::Text(words) = &el.what
                && words.wrap == Wrap::Cut
                && self.letters.is_cut(words, el.inner().w)
            {
                tip = Some(words.text.clone());
            }
            let Some(next) = el.kids.iter().rev().find(|k| self.under.contains(&k.id)) else { return tip };
            el = next;
        }
    }
}

fn underline(g: &mut Gfx, (x, y): Point, w: f32, high: f32, c: Colour) {
    let y = g.snap(y);
    g.fill(&Rect::new(x, y, w, high), 0.0, c);
}

/// A line through letters of this size that stand on `y`.
pub fn strike(g: &mut Gfx, (x, y): Point, w: f32, size: f32, c: Colour) {
    underline(g, (x, y - size * 0.31), w, 1.0, c);
}

impl Letters {
    /// Whether a text on one line had to be cut off to fit. Only looks at what
    /// was drawn before.
    fn is_cut(&self, words: &Words, w: f32) -> bool {
        self.known(&words.text, words.font, words.wrap, words.side, &words.marks).is_some_and(|whole| whole > w + 0.5)
    }
}
