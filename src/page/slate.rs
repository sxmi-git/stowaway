//! Slabs of slate, each as thick as the space it stands for.

use crate::ui::colour::{Colour, Slate};
use crate::ui::el::{Canvas, Now};
use crate::ui::gfx::{Gfx, Picture};
use crate::ui::motion::eased;
use crate::ui::shape::{Point, Rect, inside};
use crate::ui::text::Letters;

/// The same numbers for the same seed, so a slab looks the same every time.
pub struct Dice(u32);

impl Dice {
    pub fn new(seed: u32) -> Dice {
        Dice(seed.wrapping_add(1).wrapping_mul(2_654_435_761))
    }

    /// From 0 up to 1.
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f64 / 4_294_967_296.0) as f32
    }
}

/// How far the stack is seen from above.
pub const FLAT: f32 = 0.4;
/// Into how many pieces an edge is split.
const STEPS: usize = 7;

const SHALE: Colour = Colour::hex(0x080e14);

/// How a slab is made.
#[derive(Clone, Copy)]
pub struct Cut {
    /// Half its width.
    pub a: f32,
    pub thick: f32,
    pub colour: Colour,
    pub seed: u32,
    /// How much lighter it is than usual.
    pub glow: f32,
}

type Faces = [Vec<Point>; 3];

/// Draws one slab. (x, y) is the middle of its top. Gives its three faces.
pub fn slab(g: &mut Gfx, (x, y): Point, cut: Cut) -> Faces {
    let Cut { a, thick, colour, seed, glow } = cut;
    let b = a * FLAT;
    let mut dice = Dice::new(seed);
    // Slate splits unevenly, so the edges wander a little.
    let rough = (thick / 6.0).min(1.6);
    let mut edge = || -> [f32; STEPS + 1] { std::array::from_fn(|i| if i % STEPS == 0 { 0.0 } else { (dice.roll() - 0.5) * 2.0 * rough }) };
    let [top_left, top_right, low_left, low_right] = [edge(), edge(), edge(), edge()];

    // From the outer corner to the front corner.
    let at = |side: f32, i: usize| {
        let t = i as f32 / STEPS as f32;
        (x + side * a * (1.0 - t), y + b * t)
    };
    let mut face = |side: f32, top: &[f32], low: &[f32], light: f32| {
        let mut path: Vec<Point> = (0..=STEPS).map(|i| (at(side, i).0, at(side, i).1 + top[i])).collect();
        path.extend((0..=STEPS).rev().map(|i| (at(side, i).0, at(side, i).1 + thick + low[i])));
        g.shape(&path, colour.shade(light + glow));
        if thick < 5.0 {
            return path;
        }
        g.layer_in(&path);
        // The fine layers inside the rock.
        for _ in 0..((thick / 3.2) as usize).min(26) {
            let h = dice.roll() * thick;
            let from = dice.roll() * 0.7;
            let to = from + 0.15 + dice.roll() * 0.6;
            let mut line = vec![];
            let mut t = from;
            while t <= to.min(1.0) + 0.001 {
                line.push((x + side * a * (1.0 - t), y + b * t + h + (dice.roll() - 0.5) * 1.4));
                t += 0.12;
            }
            let c = if dice.roll() > 0.45 { SHALE.a(0.08 + dice.roll() * 0.16) } else { Colour::WHITE.a(0.04 + dice.roll() * 0.1) };
            g.lines(&line, 0.6 + dice.roll() * 0.9, c);
        }
        g.unlayer();
        path
    };
    let left = face(-1.0, &top_left, &low_left, 0.86);
    let right = face(1.0, &top_right, &low_right, 0.64);

    let mut top = vec![(x - a, y)];
    top.extend((0..=STEPS).map(|i| (at(-1.0, i).0, at(-1.0, i).1 + top_left[i])));
    top.extend((0..=STEPS).rev().map(|i| (at(1.0, i).0, at(1.0, i).1 + top_right[i])));
    top.push((x, y - b));
    g.shape(&top, colour.shade(1.08 + glow));
    g.layer_in(&top);
    for _ in 0..16 {
        let middle = (x + (dice.roll() - 0.5) * 2.0 * a, y + (dice.roll() - 0.5) * 2.0 * b);
        let size = (a * (0.06 + dice.roll() * 0.3), b * (0.02 + dice.roll() * 0.09));
        let tilt = (dice.roll() - 0.5) * 0.5;
        g.oval(middle, size, tilt, if dice.roll() > 0.5 { SHALE.a(0.055) } else { Colour::WHITE.a(0.06) });
    }
    g.unlayer();
    // Light catches the front edges.
    g.lines(&top[1..top.len() - 1], 0.9, Colour::WHITE.a(0.26 + glow));
    [top, left, right]
}

/// The shadow under a stack.
pub fn shadow(g: &mut Gfx, (x, y): Point, a: f32) {
    g.dusk((x, y), (a * 1.3, a * 1.3 * FLAT));
}

/// Empty space, drawn as the edges of a clear block.
pub fn ghost(g: &mut Gfx, (x, y): Point, a: f32, tall: f32, line: Colour) {
    let b = a * FLAT;
    let corners = [(x - a, y), (x, y + b), (x + a, y), (x, y - b)];
    g.shape(&corners, Colour::hex(0x96afc3).a(0.07));
    g.lines(&[corners[0], corners[1], corners[2], corners[3], corners[0]], 1.0, line);
    for (px, py) in &corners[..3] {
        g.line((*px, *py), (*px, py + tall), 1.0, line);
    }
}

/// A slab as a finished picture. Drawing one takes a while, showing it doesn't.
pub struct Carved {
    picture: Picture,
    faces: Faces,
    pub left: f32,
    pub top: f32,
}

impl Carved {
    pub fn new(g: &mut Gfx, cut: Cut) -> Option<Carved> {
        const EDGE: f32 = 5.0;
        let (left, top) = (cut.a + EDGE, cut.a * FLAT + EDGE);
        let mut faces = Faces::default();
        let picture = g.picture(left * 2.0, top * 2.0 + cut.thick, |g| faces = slab(g, (left, top), cut))?;
        Some(Carved { picture, faces, left, top })
    }

    pub fn lives(&self, g: &Gfx) -> bool {
        self.picture.lives(g)
    }

    pub fn show(&self, g: &mut Gfx, (x, y): Point, alpha: f32) {
        let p = &self.picture;
        g.show(p, &Rect::new(x - self.left, y - self.top, p.w, p.h), alpha);
    }

    /// Whether a point is on it, when its top is at (x, y).
    pub fn has(&self, (px, py): Point, (x, y): Point) -> bool {
        let at = (px - x + self.left, py - y + self.top);
        self.faces.iter().any(|face| inside(face, at))
    }
}

/// Carves it unless that was done already.
pub fn carved<'a>(slot: &'a mut Option<Carved>, g: &mut Gfx, cut: impl FnOnce() -> Cut) -> Option<&'a Carved> {
    if !slot.as_ref().is_some_and(|c| c.lives(g)) {
        *slot = Carved::new(g, cut());
    }
    slot.as_ref()
}

/// A slab comes down the last bit of the way and settles, without a bounce.
/// `t` is in seconds.
const LAND: f32 = 0.42;

pub fn above(t: f32, from: f32) -> f32 {
    if t < LAND { from * (1.0 - eased(t / LAND)) } else { 0.0 }
}

pub fn landed(t: f32) -> bool {
    t >= LAND
}

/// How far a slab has come out of its stack.
#[derive(Clone, Copy, Default)]
pub struct Lean {
    pub out: f32,
    speed: f32,
}

impl Lean {
    /// A spring that doesn't swing, in small steps so that it is the same at any
    /// rate. Says whether it still moves.
    pub fn toward(&mut self, goal: f32, passed: f32, calm: bool) -> bool {
        const STEP: f32 = 0.004;
        let mut left = if calm { 0.0 } else { passed };
        while left > 0.0 {
            let step = left.min(STEP);
            self.speed += ((goal - self.out) * 520.0 - self.speed * 45.6) * step;
            self.out += self.speed * step;
            left -= STEP;
        }
        if !calm && (goal - self.out).abs() + self.speed.abs() * 0.02 > 0.004 {
            return true;
        }
        *self = Lean { out: goal, speed: 0.0 };
        false
    }
}

/// A clear block that slabs drop into, as far as `goal` says it is full.
pub struct Pour {
    slabs: usize,
    seed: u32,
    /// How much of the block the slabs would fill in all.
    full: f32,
    pub goal: f32,
    open: bool,
    still: bool,
    /// When each came, in milliseconds.
    drops: Vec<f64>,
    pictures: Vec<Option<Carved>>,
    last: f64,
    of: Option<(Colour, f32)>,
}

impl Pour {
    /// `still` puts the slabs there at once.
    pub fn new(slabs: usize, seed: u32, full: f32, goal: f32, still: bool) -> Pour {
        let open = full < 1.0 || goal < 1.0;
        Pour { slabs, seed, full, goal, open, still, drops: vec![], pictures: (0..slabs).map(|_| None).collect(), last: 0.0, of: None }
    }
}

impl Canvas for Pour {
    fn draw(&mut self, g: &mut Gfx, _: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool {
        if self.of != Some((c.unknown, r.w)) {
            self.of = Some((c.unknown, r.w));
            self.pictures.iter_mut().for_each(|p| *p = None);
        }
        let a = r.w * 0.4;
        let b = a * FLAT;
        let room = r.h - b * 2.0 - 14.0;
        let (x, floor) = (r.x + r.w / 2.0, r.bottom() - b - 8.0);
        let thick = room * self.full / self.slabs as f32;
        let want = ((self.goal * self.slabs as f32 + 0.001) as usize).min(self.slabs);
        let at_once = now.calm || self.still;
        // One after the other, even when a lot was found at once.
        while self.drops.len() < want && (at_once || now.ms - self.last >= 36.0) {
            self.drops.push(if at_once { -9e3 } else { now.ms });
            self.last = now.ms;
        }
        shadow(g, (x, floor), a);
        if self.open {
            ghost(g, (x, floor - room), a, room, Colour::hex(0x8ca5b9).a(0.42));
        }
        let mut moving = self.drops.len() < want;
        for (i, start) in self.drops.iter().enumerate() {
            let t = ((now.ms - start) / 1000.0) as f32;
            moving |= !landed(t);
            let cut = || Cut {
                a: a - 2.0 - ((i * 3) % 5) as f32,
                thick,
                colour: c.unknown.shade(0.82 + ((i * 7) % 5) as f32 * 0.06),
                seed: self.seed + i as u32,
                glow: 0.0,
            };
            if let Some(s) = carved(&mut self.pictures[i], g, cut) {
                let to = (x + ((i * 5) % 4) as f32 - 2.0, floor - thick * (i + 1) as f32 - above(t, 26.0));
                s.show(g, to, (t * 6.0).clamp(0.0, 1.0));
            }
        }
        moving
    }
}

/// One slab of a small pile: its colour, how thick it is, and its seed.
pub type Slab = (Colour, f32, Option<u32>);

/// Draws one or more slabs piled up.
pub fn pile(g: &mut Gfx, r: Rect, a: f32, slabs: &[Slab]) {
    let x = r.x + r.w / 2.0;
    let mut y = r.bottom() - a * FLAT - 4.0;
    shadow(g, (x, y), a);
    for (i, &(colour, thick, seed)) in slabs.iter().enumerate() {
        if thick <= 0.0 {
            continue;
        }
        y -= thick;
        let cut = Cut { a: a - (i % 3) as f32 * 3.0, thick, colour, seed: seed.unwrap_or(i as u32 + thick.round() as u32), glow: 0.0 };
        slab(g, (x + if i % 2 == 1 { 3.0 } else { -2.0 }, y), cut);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_repeat_themselves() {
        let rolls = |seed| { let mut dice = Dice::new(seed); [dice.roll(), dice.roll(), dice.roll()] };
        assert_eq!(rolls(3), rolls(3));
        assert_ne!(rolls(3), rolls(4));
        assert!((0..100).flat_map(rolls).all(|v| (0.0..1.0).contains(&v)));
    }

    #[test]
    fn a_slab_leans_out_and_stays_there() {
        let mut lean = Lean::default();
        let mut most = 0.0f32;
        for _ in 0..200 {
            lean.toward(1.0, 0.008, false);
            most = most.max(lean.out);
        }
        assert!(lean.out == 1.0 && most < 1.01);
    }
}
