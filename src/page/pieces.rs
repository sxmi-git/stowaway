//! What is in something, as a stack of its own. Every slab has a line of text
//! beside it, and a slab that is opened unfolds into what is in there.

use super::slate::{Carved, Cut, Dice, FLAT, Lean, above, carved, landed, shadow};
use super::stack::{Kind, colour_of};
use crate::ui::colour::{Colour, Slate};
use crate::ui::el::{Canvas, Now};
use crate::ui::gfx::Gfx;
use crate::ui::motion::{between, span};
use crate::ui::shape::{Point, Rect};
use crate::ui::text::Letters;

/// How much room the text beside a slab needs.
pub const LINE: f32 = 36.0;
const UNFOLD: f32 = 420.0;

/// Sets off gently, gets going quickly and settles.
fn swing(t: f32) -> f32 {
    let s = 1.0 - (1.0 - t).powi(3);
    s * s * (3.0 - 2.0 * s)
}

/// The colour of a slab: of its own, or a tone of what the thing it is in has.
#[derive(Clone, Copy, PartialEq)]
pub enum Tint {
    Own(Colour),
    Tone(Kind, f32),
}

pub struct Piece {
    pub key: String,
    pub size: u64,
    pub tint: Tint,
}

struct Slab {
    is: Piece,
    lean: Lean,
    top: f32,
    thick: f32,
    /// How thick its picture is, which can be more.
    made: f32,
    /// Where its text is.
    say: f32,
    aside: f32,
    width: f32,
    tone: f32,
    seed: u32,
    plain: Option<Carved>,
    lit: Option<Carved>,
    at: Point,
    seen: f32,
}

/// Which way the stack was entered.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// Into the slab of the last stack that has this place.
    In(usize),
    /// Out of this slab of the new stack.
    Out(usize),
    /// The same place, with other things in it.
    Same,
}

#[derive(Clone, Copy)]
enum Whose {
    New(usize),
    Old(usize),
}

/// How much of a slab can be seen while the stacks change.
#[derive(Clone, Copy)]
enum Show {
    Always,
    Later,
    /// Slides out from between the others.
    Leaves,
    Opens,
    Beside,
    /// The slab that unfolds, before it does or after it was folded up.
    Folded,
    FoldedAgain,
}

struct Part {
    whose: Whose,
    from: (f32, f32),
    to: (f32, f32),
    show: Show,
}

pub struct Pieces {
    slabs: Vec<Slab>,
    old: Vec<Slab>,
    /// From the bottom up.
    parts: Vec<Part>,
    /// Whether it unfolds or folds up.
    back: bool,
    same: bool,
    goes: bool,
    laying: bool,
    wait: f32,
    born: Option<f64>,
    last: Option<f64>,
    hover: Option<usize>,
    look: Option<Colour>,
    pub size: (f32, f32),
    a: f32,
    x: f32,
    /// Where the text begins.
    pub left: f32,
    top: f32,
    high: f32,
}

pub fn most(high: f32) -> usize {
    (((high - 24.0) / LINE) as usize).max(3)
}

impl Pieces {
    /// `was` is the stack this one takes over from. Without one it is laid,
    /// unless it is `still`.
    pub fn new(pieces: Vec<Piece>, size: (f32, f32), was: Option<(Pieces, Way)>, wait: f32, still: bool) -> Pieces {
        let slabs = pieces
            .into_iter()
            .enumerate()
            .map(|(i, is)| Slab {
                is, lean: Lean::default(), top: 0.0, thick: 0.0, made: 0.0, say: 0.0, aside: 0.0, width: 0.0, tone: 1.0, seed: i as u32 * 11 + 5, plain: None, lit: None, at: (0.0, 0.0), seen: 0.0,
            })
            .collect();
        let mut new = Pieces {
            slabs, old: vec![], parts: vec![], back: false, same: false, goes: false, laying: was.is_none() && !still, wait, born: None, last: None, hover: None, look: None, size, a: 0.0, x: 0.0, left: 0.0,
            top: 0.0, high: 0.0,
        };
        new.arrange();
        new.parts = new.rest();
        if let Some((was, way)) = was
            && was.size == size
        {
            new.turn(was, way);
        }
        new
    }

    fn rest(&self) -> Vec<Part> {
        (0..self.slabs.len()).rev().map(|i| self.still(i, Show::Always)).collect()
    }

    fn still(&self, i: usize, show: Show) -> Part {
        let at = (self.slabs[i].top, self.slabs[i].thick);
        Part { whose: Whose::New(i), from: at, to: at, show }
    }

    /// Where the text of each slab goes: the middle of its line.
    pub fn say(&self, i: usize) -> f32 {
        self.slabs[i].say
    }

    pub fn point(&mut self, slab: Option<usize>) {
        self.hover = slab;
    }

    pub fn at(&self, p: Point) -> Option<usize> {
        if self.goes || self.laying {
            return None;
        }
        self.slabs.iter().position(|s| s.plain.as_ref().is_some_and(|c| c.has(p, s.at)))
    }

    fn arrange(&mut self) {
        let (w, h) = self.size;
        let n = self.slabs.len() as f32;
        self.a = (w * if w < 560.0 { 0.19 } else { 0.235 }).min(h * 0.33).min(138.0).max(20.0);
        let b = self.a * FLAT;
        self.x = self.a + 18.0;
        self.left = self.x + self.a + if w < 560.0 { 32.0 } else { 46.0 };
        let floor = h - b - 16.0;
        let room = (floor - b - 12.0).min(70.0 + n * 62.0).max(20.0);
        let total = self.slabs.iter().map(|s| s.is.size).sum::<u64>().max(1) as f32;
        const LEAST: f32 = 6.0;
        let wanted: Vec<f32> = self.slabs.iter().map(|s| s.is.size as f32 / total * room).collect();
        let small = wanted.iter().filter(|t| **t < LEAST).count() as f32 * LEAST;
        let large: f32 = wanted.iter().filter(|t| **t >= LEAST).sum();
        for (s, t) in self.slabs.iter_mut().zip(&wanted) {
            s.thick = if *t < LEAST { LEAST } else { (t * (room - small) / large.max(1.0)).max(LEAST) };
            let mut dice = Dice::new(s.seed);
            (s.aside, s.width, s.tone) = ((dice.roll() - 0.5) * 7.0, self.a - dice.roll() * 7.0, 0.94 + dice.roll() * 0.1);
            s.made = s.thick;
        }
        self.high = self.slabs.iter().map(|s| s.thick).sum();
        self.top = floor - self.high;
        let mut y = self.top;
        for s in &mut self.slabs {
            s.top = y;
            y += s.thick;
        }
        let middles: Vec<f32> = self.slabs.iter().map(|s| s.top + s.thick / 2.0).collect();
        for (s, say) in self.slabs.iter_mut().zip(beside(&middles, h)) {
            s.say = say;
        }
    }

    /// Works out where every slab comes from and goes to, from the bottom up.
    fn turn(&mut self, was: Pieces, way: Way) {
        let (Way::In(at) | Way::Out(at)) = way else { return self.change(was) };
        let into = matches!(way, Way::In(_));
        let (inner, outer) = if into { (&*self, &was) } else { (&was, &*self) };
        if at >= outer.slabs.len() || inner.high <= 0.0 {
            return;
        }
        let whose = |inside: bool, i: usize| if inside == into { Whose::New(i) } else { Whose::Old(i) };
        let host = (outer.slabs[at].top, outer.slabs[at].thick);
        let small = host.1 / inner.high;
        // Both ways they are written down as if it unfolds.
        let mut inside: Vec<Part> = (0..inner.slabs.len())
            .rev()
            .map(|i| {
                let s = &inner.slabs[i];
                let from = (host.0 + (s.top - inner.top) * small, s.thick * small);
                Part { whose: whose(true, i), from, to: (s.top, s.thick), show: if into { Show::Opens } else { Show::Always } }
            })
            .collect();
        // The slabs above and below it make room, and are gone by then.
        let (rise, sink) = (inner.top - host.0 - 26.0, inner.top + inner.high - host.0 - host.1 + 26.0);
        let others = |range: std::ops::Range<usize>, by: f32| -> Vec<Part> {
            range.rev().map(|i| {
                let s = &outer.slabs[i];
                Part { whose: whose(false, i), from: (s.top, s.thick), to: (s.top + by, s.thick), show: Show::Beside }
            }).collect()
        };
        let whole = Part { whose: whose(false, at), from: host, to: host, show: if into { Show::Folded } else { Show::FoldedAgain } };
        if into { inside.insert(0, whole) } else { inside.push(whole) }
        let mut parts = others(at + 1..outer.slabs.len(), sink);
        parts.extend(inside);
        parts.extend(others(0..at, rise));
        (self.parts, self.old, self.back, self.goes, self.laying) = (parts, was.slabs, !into, true, false);
    }

    fn change(&mut self, was: Pieces) {
        let mut parts = vec![];
        let mut stay = vec![false; was.slabs.len()];
        for i in (0..self.slabs.len()).rev() {
            let old = was.slabs.iter().position(|o| o.is.key == self.slabs[i].is.key);
            let Some(n) = old else {
                parts.push(self.still(i, Show::Later));
                continue;
            };
            stay[n] = true;
            let (o, s) = (&was.slabs[n], &mut self.slabs[i]);
            s.made = s.made.max(o.thick);
            parts.push(Part { whose: Whose::New(i), from: (o.top, o.thick), to: (s.top, s.thick), show: Show::Always });
        }
        // What was deleted slides out from between the others.
        for (n, o) in was.slabs.iter().enumerate().filter(|(n, _)| !stay[*n]) {
            let gone = Part { whose: Whose::Old(n), from: (o.top, o.thick), to: (o.top, o.thick), show: Show::Leaves };
            let on = parts.iter().position(|p| matches!(p.whose, Whose::New(_)) && p.from.0 < o.top).unwrap_or(parts.len());
            parts.insert(on, gone);
        }
        (self.parts, self.old, self.same, self.goes, self.laying) = (parts, was.slabs, true, true, false);
    }
}

/// Each text goes next to its slab, or as near as the others leave room.
/// `middles` is where the slabs are, from the top down.
fn beside(middles: &[f32], high: f32) -> Vec<f32> {
    // Where the middle of `n` lines can be without going past an edge.
    let within = |n: f32, middle: f32| {
        let half = n * LINE / 2.0 + 8.0;
        middle.min(high - half).max(half)
    };
    // How many lines go together, and where their middle is.
    let mut groups: Vec<(f32, f32)> = vec![];
    let close = |up: &(f32, f32), g: &(f32, f32)| g.1 - up.1 < (g.0 + up.0) * LINE / 2.0;
    let join = |up: (f32, f32), g: (f32, f32)| (up.0 + g.0, (up.1 * up.0 + g.1 * g.0) / (up.0 + g.0));
    for middle in middles {
        let mut g = (1.0, *middle);
        while let Some(up) = groups.pop_if(|up| close(up, &g)) {
            g = join(up, g);
        }
        // Never past the edge. A group that is moved can touch the one above.
        g.1 = within(g.0, g.1);
        if let Some(up) = groups.pop_if(|up| close(up, &g)) {
            g = join(up, g);
            g.1 = within(g.0, g.1);
        }
        groups.push(g);
    }
    groups.iter().flat_map(|&(n, middle)| (0..n as usize).map(move |k| middle + (k as f32 - (n - 1.0) / 2.0) * LINE)).collect()
}

/// A slab that is only `thin` thick for now, cut from the finished picture.
fn lay(g: &mut Gfx, picture: &Carved, s: (f32, f32), (x, y): Point, thin: f32, alpha: f32) {
    let (width, made) = s;
    if thin >= made - 0.5 {
        return picture.show(g, (x, y), alpha);
    }
    let (a, b) = (width + 2.0, width * FLAT + 2.0);
    g.layer_in(&[(x - a, y), (x, y - b), (x + a, y), (x + a, y + thin), (x, y + b + thin), (x - a, y + thin)]);
    picture.show(g, (x, y), alpha);
    g.unlayer();
}

impl Canvas for Pieces {
    fn draw(&mut self, g: &mut Gfx, _: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool {
        if self.look != Some(c.ground) {
            self.look = Some(c.ground);
            self.slabs.iter_mut().chain(&mut self.old).for_each(|s| (s.plain, s.lit) = (None, None));
        }
        if now.calm && (self.goes || self.laying) {
            (self.goes, self.laying) = (false, false);
            self.parts = self.rest();
            self.old.clear();
        }
        let born = *self.born.get_or_insert(now.ms);
        let passed = ((now.ms - self.last.unwrap_or(now.ms)) / 1000.0).min(0.04) as f32;
        let age = (now.ms - born) as f32 - self.wait;
        let t = if self.goes { span(age, 0.0, UNFOLD) } else { 1.0 };
        // How far it has unfolded, or how far those that stay have come.
        let late = swing(span(t, 0.25, 1.0));
        let open = if self.same { late } else if self.back { 1.0 - swing(t) } else { swing(t) };
        let mut moving = false;
        for (i, s) in self.slabs.iter_mut().enumerate() {
            moving |= s.lean.toward(if Some(i) == self.hover { 1.0 } else { 0.0 }, passed, now.calm);
        }
        shadow(g, (r.x + self.x, r.y + self.top + self.high), self.a);
        let step = 0.035f32.min(0.3 / self.parts.len().max(1) as f32);
        let mut falling = false;
        for (i, part) in self.parts.iter().enumerate() {
            let s = match part.whose {
                Whose::New(i) => &mut self.slabs[i],
                Whose::Old(i) => &mut self.old[i],
            };
            let mut slide = s.lean.out * self.a * 0.11;
            let mut alpha = match part.show {
                Show::Always => 1.0,
                Show::Later => late,
                Show::Leaves => {
                    let gone = span(t, 0.0, 0.45);
                    slide += gone * gone * self.a * 0.5;
                    1.0 - gone
                }
                Show::Opens => span(open, 0.0, 0.12),
                Show::Beside => 1.0 - span(open, 0.05, 0.62),
                Show::Folded => (open < 0.12) as u8 as f32,
                Show::FoldedAgain => 1.0 - span(open, 0.0, 0.12),
            };
            let mut up = 0.0;
            if self.laying {
                let since = age / 1000.0 - i as f32 * step;
                falling |= !landed(since);
                up = if since > 0.0 { above(since, 34.0) } else { 0.0 };
                alpha = (since * 14.0).clamp(0.0, 1.0);
            }
            s.seen = alpha;
            let (top, thin) = (between(part.from.0, part.to.0, open), between(part.from.1, part.to.1, open));
            s.at = (self.x + s.aside + slide, top - up + slide * FLAT);
            if alpha <= 0.0 {
                continue;
            }
            let to = (r.x + s.at.0, r.y + s.at.1);
            let colour = match s.is.tint {
                Tint::Own(c) => c,
                Tint::Tone(kind, tone) => colour_of(kind, c).shade(tone),
            };
            let (a, thick, seed, colour) = (s.width, s.made, s.seed, colour.shade(s.tone));
            let cut = |glow| move || Cut { a, thick, colour, seed, glow };
            if let Some(plain) = carved(&mut s.plain, g, cut(0.0)) {
                lay(g, plain, (a, thick), to, thin, alpha);
            }
            if s.lean.out > 0.01
                && let Some(lit) = carved(&mut s.lit, g, cut(0.1))
            {
                lay(g, lit, (a, thick), to, thin, alpha * s.lean.out.min(1.0));
            }
        }
        if self.laying && !falling {
            self.laying = false;
        }
        if self.goes && t >= 1.0 {
            // Once more without the slabs that were only there for the change.
            self.goes = false;
            self.parts = self.rest();
            self.old.clear();
            moving = true;
        }
        // From each slab to its text.
        for s in &self.slabs {
            let y = r.y + s.at.1 + s.thick / 2.0;
            let out = s.lean.out.min(1.0);
            let alpha = if self.goes { span(t, 0.6, 1.0) } else { s.seen } * between(0.55, 1.0, out);
            let way = [(r.x + s.at.0 + s.width + 3.0, y), (r.x + self.left - 18.0, y), (r.x + self.left - 5.0, r.y + s.say)];
            g.lines(&way, between(0.8, 1.6, out), c.soft.a(alpha));
        }
        moving |= self.laying || self.goes;
        self.last = moving.then_some(now.ms);
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_keep_apart_and_inside() {
        for middles in [vec![100.0, 101.0, 102.0, 300.0], vec![1.0, 2.0, 3.0], vec![440.0, 445.0, 449.0], (0..11).map(|n| 200.0 + n as f32).collect()] {
            let say = beside(&middles, 452.0);
            assert_eq!(say.len(), middles.len());
            assert!(say.windows(2).all(|w| w[1] - w[0] >= LINE - 0.01), "{say:?}");
            assert!(say[0] >= LINE / 2.0 && *say.last().unwrap() <= 452.0 - LINE / 2.0, "{say:?}");
        }
    }

    #[test]
    fn a_stack_takes_over_from_another() {
        let make = |keys: &[&str]| keys.iter().enumerate().map(|(n, k)| Piece { key: k.to_string(), size: 100 / (n as u64 + 1), tint: Tint::Tone(None, 1.0) }).collect::<Vec<_>>();
        let size = (560.0, 452.0);
        let outer = Pieces::new(make(&["a", "b", "c"]), size, None, 0.0, true);
        let inner = Pieces::new(make(&["x", "y"]), size, Some((outer, Way::In(1))), 0.0, false);
        assert!(inner.goes && !inner.laying);
        assert_eq!((inner.parts.len(), inner.old.len()), (5, 3));
        let fewer = Pieces::new(make(&["y"]), size, Some((inner, Way::Same)), 0.0, false);
        assert_eq!(fewer.parts.len(), 2);
        // One that has another size just takes its place.
        let other = Pieces::new(make(&["y"]), (300.0, 300.0), Some((fewer, Way::Same)), 0.0, false);
        assert!(!other.goes);
    }
}
