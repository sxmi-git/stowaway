//! A drive as a stack of slabs, each as thick as the space it stands for.

use super::bits::size;
use super::slate::{Carved, Cut, Dice, FLAT, Lean, above, carved, ghost, landed, shadow};
use crate::explain::Verdict;
use crate::ui::colour::{Colour, DARK, LIGHT, Slate};
use crate::ui::el::{Canvas, Now};
use crate::ui::gfx::Gfx;
use crate::ui::paint::strike;
use crate::ui::shape::{Point, Rect};
use crate::ui::text::{Font, Letters, Side, Wrap};

/// What a slab is about. Nothing for everything that isn't in the list.
pub type Kind = Option<Verdict>;

pub fn colour_of(kind: Kind, c: &Slate) -> Colour {
    match kind {
        Some(Verdict::Safe) => c.safe,
        Some(Verdict::Yours) => c.yours,
        Some(Verdict::Keep) => c.keep,
        Some(Verdict::Unknown) => c.unknown,
        None if !c.glass => c.edge,
        None if c.dark => DARK.edge,
        None => LIGHT.edge,
    }
}

#[derive(Clone)]
pub struct Layer {
    pub kind: Kind,
    pub name: String,
    pub size: u64,
    /// Which item it is, if it is one.
    pub id: Option<usize>,
    /// It was deleted, and is only still shown.
    pub gone: bool,
}

struct Slab {
    is: Layer,
    seed: u32,
    lean: Lean,
    /// How far it has faded, while others are looked at.
    dull: f32,
    /// How far it has turned red, once it is gone.
    red: f32,
    thick: f32,
    top: f32,
    at: Point,
    /// How far above its place it is, and from how far it comes down. Below
    /// nothing if it comes up, because another one has become smaller.
    up: f32,
    lift: f32,
    plain: Option<Carved>,
    lit: Option<Carved>,
    faint: Option<Carved>,
    dead: Option<Carved>,
}

/// A slab that isn't there any more, on its way out.
struct Gone {
    plain: Option<Carved>,
    at: Point,
    /// The slab it rested on, if it wasn't the lowest.
    on: Option<usize>,
}

pub struct Stack {
    slabs: Vec<Slab>,
    free: Option<u64>,
    hover: Option<usize>,
    /// The item that is open.
    pub picked: Option<usize>,
    /// Draws attention to one kind.
    pub only: Kind,
    /// The stack is laid once, when a scan finishes.
    laying: bool,
    born: Option<f64>,
    /// The stack this one takes over from, when something was deleted.
    was: Vec<Slab>,
    gone: Vec<Gone>,
    left: Option<f64>,
    names: f32,
    last: Option<f64>,
    size: (f32, f32),
    look: Option<Colour>,
    a: f32,
    x: f32,
    gap: f32,
    roof: f32,
    labels: bool,
}

/// How long a slab takes to slide away, in seconds.
const AWAY: f32 = 0.24;
/// How long a deleted one takes to turn red.
const REDDEN: f32 = 0.3;

impl Stack {
    pub fn new(layers: Vec<Layer>, free: Option<u64>, settle: bool, was: Option<Stack>) -> Stack {
        let slabs = join(layers, 24)
            .into_iter()
            .enumerate()
            .map(|(i, is)| Slab {
                red: is.gone as u8 as f32, is, seed: i as u32 * 7 + 3, lean: Lean::default(), dull: 0.0, thick: 0.0, top: 0.0, at: (0.0, 0.0), up: 0.0, lift: 0.0, plain: None, lit: None, faint: None, dead: None,
            })
            .collect();
        Stack {
            slabs, free: free.filter(|f| *f > 0), hover: None, picked: None, only: None, laying: settle, born: None, was: was.map_or(vec![], |w| w.slabs), gone: vec![], left: None,
            names: if settle { 0.0 } else { 1.0 }, last: None, size: (0.0, 0.0), look: None, a: 0.0, x: 0.0, gap: 0.0, roof: 0.0, labels: true,
        }
    }

    /// The slab at a point: which item it is, if any.
    pub fn at(&self, p: Point) -> Option<(usize, Option<usize>)> {
        if self.laying {
            return None;
        }
        let i = self.slabs.iter().position(|s| s.plain.as_ref().is_some_and(|c| c.has(p, s.at)))?;
        Some((i, self.slabs[i].is.id))
    }

    /// Says whether that changed anything.
    pub fn point(&mut self, slab: Option<usize>) -> bool {
        std::mem::replace(&mut self.hover, slab) != slab
    }

    /// The item that the pointer is on.
    pub fn pointed(&self) -> Option<usize> {
        self.slabs.get(self.hover?)?.is.id
    }

    pub fn point_item(&mut self, item: Option<usize>) {
        self.hover = item.and_then(|item| self.slabs.iter().position(|s| s.is.id == Some(item)));
    }

    fn arrange(&mut self, (w, h): (f32, f32)) {
        self.size = (w, h);
        self.labels = w > 330.0;
        self.a = (if self.labels { (w - 150.0) / 2.0 } else { w / 2.0 - 22.0 }).min(h * 0.36).min(150.0).max(10.0);
        let b = self.a * FLAT;
        self.x = if self.labels { self.a + 8.0 } else { w / 2.0 - 8.0 };
        let room = (h - b * 2.0 - 34.0).max(10.0);
        let free = self.free.unwrap_or(0) as f32;
        let total = (self.slabs.iter().map(|s| s.is.size).sum::<u64>() as f32 + free).max(1.0);
        const LEAST: f32 = 5.0;
        let thick: Vec<f32> = self.slabs.iter().map(|s| s.is.size as f32 / total * room).collect();
        let small = thick.iter().filter(|t| **t < LEAST).count() as f32 * LEAST;
        let large: f32 = thick.iter().filter(|t| **t >= LEAST).sum();
        self.gap = if self.free.is_some() { (free / total * room).max(24.0) } else { 0.0 };
        let squeeze = ((room - small - self.gap) / large.max(1.0)).clamp(0.1, 1.0);
        for (s, thick) in self.slabs.iter_mut().zip(thick) {
            s.thick = if thick < LEAST { LEAST } else { (thick * squeeze).max(LEAST) };
            (s.plain, s.lit, s.faint, s.dead) = (None, None, None, None);
        }
        self.roof = b + 10.0;
    }

    /// Works out who left and how far everybody else is from their new place.
    fn replace(&mut self) {
        let mut under = None;
        for old in std::mem::take(&mut self.was).into_iter().rev() {
            let named = |kind: bool| self.slabs.iter().position(|s| s.is.name == old.is.name && if kind { s.is.kind == old.is.kind } else { s.is.id.is_some() && old.is.id.is_some() });
            // A tag may have changed its colour.
            let same = named(true).or_else(|| named(false));
            if let Some(i) = same {
                if self.slabs[i].seed != old.seed {
                    (self.slabs[i].seed, self.slabs[i].plain) = (old.seed, None);
                }
                (self.slabs[i].lean, self.slabs[i].dull, self.slabs[i].red) = (old.lean, old.dull, old.red);
                let far = self.slabs[i].top + self.slabs[i].thick - old.top - old.thick;
                self.slabs[i].lift = if far.abs() < 0.5 { 0.0 } else { far };
                under = Some(i);
            } else {
                // Drawn right after the slab it rested on.
                self.gone.push(Gone { at: (old.at.0, old.top), plain: old.plain, on: under });
            }
        }
    }

    fn leave(&self, g: &mut Gfx, on: Option<usize>, since: f32) {
        let t = (since / AWAY).min(1.0);
        let out = t * t * self.a * 0.4;
        for gone in self.gone.iter().filter(|o| o.on == on) {
            if let Some(plain) = &gone.plain {
                plain.show(g, (gone.at.0 + out, gone.at.1 + out * FLAT), 1.0 - t);
            }
        }
    }

    /// Names beside the thicker slabs, never on top of each other.
    fn label(&self, g: &mut Gfx, letters: &mut Letters, (ox, oy): Point, c: &Slate, alpha: f32) {
        const HIGH: f32 = 31.0;
        let left = self.x + self.a + 20.0;
        let wide = self.size.0 - left - 2.0;
        let mut taken: Vec<f32> = vec![];
        let mut put = |g: &mut Gfx, y: f32, name: &str, note: &str, strong: bool, red: f32| {
            taken.push(y);
            let line = if strong { 1.5 } else { 0.7 };
            g.line((ox + self.x + self.a + 3.0, oy + y), (ox + left - 5.0, oy + y), line, c.soft.a(alpha));
            let font = Font { weight: if strong { 600 } else { 400 }, ..Font::new(12.0, 16.0) };
            let name = letters.shape(name, font, Some(wide), Wrap::Cut, Side::Left, &vec![]);
            let ink = c.ink.mix(c.gone, red).a(alpha);
            g.letters(&name, (ox + left, oy + y - 3.0 - name.base), ink);
            if red > 0.0 {
                strike(g, (ox + left, oy + y - 3.0), name.w.min(wide) * red, font.size, ink);
            }
            let note = letters.shape(note, Font::new(11.0, 16.0), None, Wrap::Cut, Side::Left, &vec![]);
            g.letters(&note, (ox + left, oy + y + 11.0 - note.base), c.soft.mix(c.gone, red).a(alpha));
            taken.clone()
        };
        let fits = |taken: &[f32], y: f32| taken.iter().all(|t| (t - y).abs() >= HIGH);
        // Together with its slab, when that comes down.
        let middle = |s: &Slab| s.top + s.thick / 2.0 - s.up;
        let first = self.hover.or_else(|| self.slabs.iter().position(|s| s.is.id.is_some() && s.is.id == self.picked));
        let mut now = vec![];
        if let Some(s) = first.map(|i| &self.slabs[i]) {
            now = put(g, middle(s), &s.is.name, &size(s.is.size), true, s.red);
        }
        if let Some(free) = self.free
            && fits(&now, self.roof + self.gap / 2.0)
        {
            now = put(g, self.roof + self.gap / 2.0, "Free", &size(free), false, 0.0);
        }
        let mut order: Vec<usize> = (0..self.slabs.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(self.slabs[*i].is.size));
        for i in order {
            let s = &self.slabs[i];
            if Some(i) != first && s.thick > 9.0 && fits(&now, middle(s)) {
                now = put(g, middle(s), &s.is.name, &size(s.is.size), false, s.red);
            }
        }
    }
}

impl Canvas for Stack {
    fn draw(&mut self, g: &mut Gfx, letters: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool {
        if r.w < 40.0 || r.h < 60.0 {
            return false;
        }
        if self.size != (r.w, r.h) {
            self.arrange((r.w, r.h));
        }
        if self.look != Some(c.ground) {
            self.look = Some(c.ground);
            self.slabs.iter_mut().for_each(|s| (s.plain, s.lit, s.faint, s.dead) = (None, None, None, None));
        }
        if now.calm {
            (self.laying, self.names) = (false, 1.0);
            self.was.clear();
        }
        let born = *self.born.get_or_insert(now.ms);
        // After a rest the clock starts again, so nothing jumps.
        let passed = ((now.ms - self.last.unwrap_or(now.ms)) / 1000.0).min(0.04) as f32;
        let (a, x) = (self.a, r.x + self.x);
        let mut moving = false;

        let mut y = self.roof + self.gap;
        for (i, s) in self.slabs.iter_mut().enumerate() {
            s.top = y;
            y += s.thick;
            let kind = self.only.is_none() || s.is.kind == self.only;
            let chosen = Some(i) == self.hover || (s.is.id.is_some() && s.is.id == self.picked);
            let goal = if chosen { 1.0 } else if self.only.is_some() && kind { 0.4 } else { 0.0 };
            moving |= s.lean.toward(goal, passed, now.calm);
            let dull = if kind { 0.0 } else { 1.0 };
            s.dull += if now.calm { dull - s.dull } else { (dull - s.dull) * (1.0 - (-passed * 14.0).exp()) };
            if (dull - s.dull).abs() > 0.01 { moving = true } else { s.dull = dull }
            let red = s.is.gone as u8 as f32;
            s.red = if now.calm { red } else { (s.red + passed / REDDEN).min(red) };
            moving |= s.red < red;
        }
        shadow(g, (x, r.y + y), a);
        if !self.was.is_empty() {
            self.replace();
            self.left = None;
        }
        let since = ((now.ms - *self.left.get_or_insert(now.ms)) / 1000.0) as f32;
        if since > AWAY {
            self.gone.clear();
        }

        // From the bottom up, so that each slab rests on the one below.
        let age = ((now.ms - born) / 1000.0) as f32;
        let n = self.slabs.len();
        let mut falling = false;
        self.leave(g, None, since);
        for i in (0..n).rev() {
            if i + 1 < n {
                self.leave(g, Some(i + 1), since);
            }
            let s = &mut self.slabs[i];
            let mut dice = Dice::new(s.seed);
            let (aside, width, tone) = ((dice.roll() - 0.5) * 7.0, a - dice.roll() * 7.0, 0.93 + dice.roll() * 0.12);
            let colour = colour_of(s.is.kind, c).shade(tone);
            let (thick, seed) = (s.thick, s.seed);
            let cut = |colour, glow| move || Cut { a: width, thick, colour, seed, glow };
            let (mut up, mut alpha) = (0.0, 1.0);
            if self.laying {
                let t = age - (n - 1 - i) as f32 * 0.02;
                falling |= !landed(t);
                if t <= 0.0 {
                    continue;
                }
                up = above(t, 30.0);
                alpha = (t * 6.0).min(1.0);
            }
            if s.lift != 0.0 {
                let t = (since - AWAY * 0.6).max(0.0);
                up = above(t, s.lift);
                if landed(t) {
                    s.lift = 0.0;
                }
                moving = true;
            }
            s.up = up;
            let slide = s.lean.out * a * 0.11;
            s.at = (self.x + aside + slide, s.top - up + slide * FLAT);
            let to = (r.x + s.at.0, r.y + s.at.1);
            if let Some(plain) = carved(&mut s.plain, g, cut(colour, 0.0)) {
                plain.show(g, to, alpha);
            }
            if s.lean.out > 0.01
                && let Some(lit) = carved(&mut s.lit, g, cut(colour, 0.1))
            {
                lit.show(g, to, alpha * s.lean.out.min(1.0));
            }
            if s.red > 0.0
                && let Some(dead) = carved(&mut s.dead, g, cut(c.gone.mix(c.ground, 0.22).shade(tone), 0.0))
            {
                dead.show(g, to, alpha * s.red);
            }
            if s.dull > 0.0
                && let Some(faint) = carved(&mut s.faint, g, cut(if s.is.gone { c.gone } else { colour }.mix(c.ground, 0.78), 0.0))
            {
                faint.show(g, to, s.dull);
            }
        }
        self.leave(g, Some(0), since);
        moving |= !self.gone.is_empty();
        if self.laying && !falling {
            self.laying = false;
        }
        if self.free.is_some() {
            ghost(g, (x, r.y + self.roof), a, self.gap, Colour::hex(0x96afc3).a(0.38));
        }
        if self.labels && !self.laying {
            self.names = (self.names + passed * 5.0).min(1.0);
            self.label(g, letters, (r.x, r.y), c, self.names);
            moving |= self.names < 1.0;
        }
        moving |= self.laying;
        self.last = moving.then_some(now.ms);
        moving
    }
}

/// The largest on top. Too many thin slabs would not fit, so the smallest of
/// each kind are joined.
fn join(mut layers: Vec<Layer>, most: usize) -> Vec<Layer> {
    layers.sort_by_key(|l| std::cmp::Reverse(l.size));
    let small = layers.split_off(most.min(layers.len()));
    let mut joined: Vec<(Layer, usize)> = vec![];
    for layer in small {
        match joined.iter_mut().find(|(all, _)| (all.kind, all.gone) == (layer.kind, layer.gone)) {
            Some((all, n)) => (all.size, *n) = (all.size + layer.size, *n + 1),
            None => joined.push((Layer { id: None, ..layer }, 1)),
        }
    }
    let name = |n| if n == 1 { "1 smaller thing".into() } else { format!("{n} smaller things") };
    layers.extend(joined.into_iter().map(|(all, n)| Layer { name: name(n), ..all }));
    layers.sort_by_key(|l| std::cmp::Reverse(l.size));
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_of_each_kind_are_joined() {
        let layer = |kind, n: usize, size| Layer { kind: Some(kind), name: format!("{n}"), size, id: Some(n), gone: false };
        let mut layers: Vec<Layer> = (0..20).map(|n| layer(Verdict::Safe, n, 100 - n as u64)).collect();
        layers.extend((20..40).map(|n| layer(Verdict::Keep, n, 200 - n as u64)));
        let all: u64 = layers.iter().map(|l| l.size).sum();
        let out = join(layers, 24);
        assert_eq!(out.iter().map(|l| l.size).sum::<u64>(), all);
        let joined: Vec<(Kind, &str)> = out.iter().filter(|l| l.id.is_none()).map(|l| (l.kind, l.name.as_str())).collect();
        assert_eq!(joined, [(Some(Verdict::Safe), "16 smaller things")]);
        assert_eq!(out[0].name, "16 smaller things", "together they are the largest");
        assert!(out.is_sorted_by_key(|l| std::cmp::Reverse(l.size)));
        assert_eq!(out.len(), 25);
    }

    #[test]
    fn everybody_goes_to_a_new_place_after_a_deletion() {
        let layer = |name: &str, size| Layer { kind: Some(Verdict::Yours), name: name.into(), size, id: Some(0), gone: false };
        let stand = |stack: &mut Stack| {
            stack.arrange((400.0, 700.0));
            let mut y = stack.roof + stack.gap;
            for s in &mut stack.slabs {
                (s.top, y) = (y, y + s.thick);
            }
        };
        let names = |stack: &Stack| stack.slabs.iter().map(|s| s.is.name.clone()).collect::<Vec<_>>();
        let mut was = Stack::new(vec![layer("c", 100), layer("a", 300), layer("b", 200), layer("d", 50)], Some(350), false, None);
        stand(&mut was);
        assert_eq!(names(&was), ["a", "b", "c", "d"]);
        let old: Vec<f32> = was.slabs.iter().map(|s| s.top + s.thick).collect();
        // The lowest is gone, and there is less of the first.
        let mut now = Stack::new(vec![layer("a", 150), layer("b", 200), layer("c", 100)], Some(550), false, Some(was));
        stand(&mut now);
        now.replace();
        assert_eq!(names(&now), ["b", "a", "c"]);
        let from: Vec<f32> = now.slabs.iter().map(|s| s.top + s.thick - s.lift).collect();
        for (from, old) in from.iter().zip([old[1], old[0], old[2]]) {
            assert!((from - old).abs() < 0.6, "{from} instead of {old}");
        }
        assert_eq!((now.gone.len(), now.gone[0].on), (1, None));
    }
}
