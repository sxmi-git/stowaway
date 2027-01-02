//! A card beside the pointer that says what is under it.

use super::Ui;
use super::colour::Colour;
use super::el::Id;
use super::gfx::Gfx;
use super::shape::{Point, Rect};
use super::text::{Font, Shaped, Side, Wrap};
use std::rc::Rc;

/// What a card says.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card {
    /// The colour that it has in a drawing.
    pub mark: Colour,
    pub title: String,
    /// All of it, however long it is.
    pub path: String,
    /// What each is called, and what it is.
    pub facts: Vec<(&'static str, String)>,
    /// A few words more, with a colour, a heading and the rest.
    pub note: Option<(Colour, String, String)>,
}

pub struct Shown {
    pub of: Id,
    card: Card,
    /// From when it is there, and since when it is on its way out.
    pub from: f64,
    until: Option<f64>,
    at: Point,
}

const IN: f64 = 110.0;
const OUT: f64 = 90.0;
const TITLE: Font = Font { weight: 600, ..Font::new(13.5, 19.0) };
const PATH: Font = Font::new(12.5, 17.5);
const FACT: Font = Font::new(12.5, 20.0);
const NOTE: Font = Font { weight: 600, ..Font::new(12.5, 18.0) };
const MORE: Font = Font::new(12.5, 18.0);
const EDGE: f32 = 13.0;

impl Ui {
    /// Shows a card once the pointer has been there for so long. If there is one
    /// already, it only says something else.
    pub fn explain(&mut self, of: Id, card: Card, wait: f64) {
        let Some(at) = self.mouse.filter(|_| !self.quiet) else { return };
        let from = match &self.shown {
            Some(old) if old.from <= self.now || old.of == of => old.from,
            _ => self.now + wait,
        };
        self.shown = Some(Shown { of, card, from, until: None, at });
        self.moving = true;
    }

    /// What the card is about, unless it is going away.
    pub fn explained(&self) -> Option<Id> {
        self.shown.as_ref().filter(|shown| shown.until.is_none()).map(|shown| shown.of)
    }

    /// The card that can be seen, for tests.
    #[cfg(test)]
    pub fn card(&self) -> Option<&Card> {
        self.shown.as_ref().filter(|shown| shown.until.is_none() && shown.from <= self.now).map(|shown| &shown.card)
    }

    /// Something to add to a card that is there.
    pub fn explain_more(&mut self, of: Id, more: impl FnOnce(&mut Card)) {
        if let Some(shown) = self.shown.as_mut().filter(|shown| shown.of == of) {
            more(&mut shown.card);
            self.moving = true;
        }
    }

    /// The pointer has left what the card is about.
    pub fn unexplain(&mut self, of: Id) {
        if self.shown.as_ref().is_some_and(|shown| shown.of == of) {
            self.let_card_go();
        }
    }

    /// No card until the pointer moves again.
    pub(super) fn no_card(&mut self) {
        self.quiet = true;
        self.let_card_go();
    }

    fn let_card_go(&mut self) {
        let now = self.now;
        match &mut self.shown {
            Some(shown) if shown.from <= now && !self.calm => _ = shown.until.get_or_insert(now),
            shown => *shown = None,
        }
        self.moving = true;
    }

    pub(super) fn paint_card(&mut self, g: &mut Gfx) {
        let Some(shown) = &mut self.shown else { return };
        if let Some(mouse) = self.mouse.filter(|_| shown.until.is_none()) {
            shown.at = mouse;
        }
        let (now, from, until, at) = (self.now, shown.from, shown.until, shown.at);
        if now < from {
            return;
        }
        let came = if self.calm { 1.0 } else { ((now - from) / IN).min(1.0) as f32 };
        let gone = until.map_or(0.0, |until| ((now - until) / OUT) as f32);
        if gone >= 1.0 {
            self.shown = None;
            return;
        }
        self.moving |= came < 1.0 || until.is_some();
        let card = shown.card.clone();
        self.draw_card(g, &card, at, came * (1.0 - gone));
    }

    fn draw_card(&mut self, g: &mut Gfx, card: &Card, (x, y): Point, alpha: f32) {
        let most = (self.size.0 - 60.0).clamp(120.0, 370.0);
        let letters = &mut self.letters;
        let mut shape = |text: &str, font: Font, most: f32, wrap: Wrap| -> Rc<Shaped> {
            let whole = letters.shape(text, font, None, wrap, Side::Left, &vec![]);
            if whole.w > most { letters.shape(text, font, Some(most), wrap, Side::Left, &vec![]) } else { whole }
        };
        let title = shape(&card.title, TITLE, most - 19.0, Wrap::Cut);
        let path = shape(&card.path, PATH, most, Wrap::Anywhere);
        let names: Vec<_> = card.facts.iter().map(|(name, _)| shape(name, FACT, most, Wrap::Cut)).collect();
        let aside = names.iter().map(|name| name.w).fold(0.0, f32::max) + 16.0;
        let facts: Vec<_> = card.facts.iter().map(|(_, what)| shape(what, FACT, most - aside, Wrap::Words)).collect();
        let note = card.note.as_ref().map(|(c, head, more)| (*c, shape(head, NOTE, most - 16.0, Wrap::Cut), shape(more, MORE, most, Wrap::Words)));

        let mut w = (title.w + 19.0).max(path.w).max(facts.iter().map(|fact| fact.w).fold(0.0, f32::max) + aside);
        let mut h = title.h + 3.0 + path.h + 17.0 + facts.iter().map(|fact| fact.h).sum::<f32>();
        if let Some((_, head, more)) = &note {
            w = w.max(head.w + 16.0).max(more.w);
            h += 17.0 + head.h + more.h;
        }
        let (w, h) = (w.min(most).ceil() + EDGE * 2.0, h.ceil() + EDGE * 2.0 - 3.0);
        // On the other side of the pointer if there is no room.
        let beside = |at: f32, long: f32, room: f32, far: f32| if at + far + long <= room - 8.0 { at + far } else { (at - long - 10.0).max(8.0).min((room - long - 8.0).max(8.0)) };
        let r = Rect::new(beside(x, w, self.size.0, 16.0), beside(y, h, self.size.1, 18.0), w, h);
        self.frost(g, &r, 9.0, alpha);
        let (c, was) = (self.c, g.put(alpha, super::motion::Pose::STILL.matrix(&r)));
        if !c.glass {
            g.shadow(&r, 9.0, 6.0, 18.0, Colour::hex(0).a(if c.dark { 0.42 } else { 0.2 }));
        }
        g.fill(&r, 9.0, c.sheet);
        g.outline(&r, 9.0, 1.0, c.edge.mix(c.soft, 0.25));

        let (x, mut y) = (r.x + EDGE, r.y + EDGE - 2.0);
        g.fill(&Rect::new(x, y + 4.0, 11.0, 11.0), 3.0, card.mark);
        g.letters(&title, (x + 19.0, y), c.ink);
        y += title.h + 3.0;
        g.letters(&path, (x, y), c.ink.mix(c.soft, 0.55));
        y += path.h + 8.0;
        let line = |g: &mut Gfx, y: f32| g.fill(&Rect::new(x, y, w - EDGE * 2.0, g.thin()), 0.0, c.edge.mix(c.soft, 0.25));
        line(g, y);
        y += 9.0;
        for (name, fact) in names.iter().zip(&facts) {
            g.letters(name, (x, y), c.soft);
            g.letters(fact, (x + aside, y), c.ink);
            y += fact.h;
        }
        if let Some((colour, head, more)) = note {
            line(g, y + 7.0);
            y += 16.0;
            g.oval((x + 4.0, y + 9.0), (4.0, 4.0), 0.0, colour);
            g.letters(&head, (x + 16.0, y), c.ink);
            g.letters(&more, (x, y + head.h), c.soft);
        }
        g.back(was);
    }
}
