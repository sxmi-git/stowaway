//! Draws folders as nested blocks sized by how much space they take (a
//! "squarified" treemap, after Bruls, Huizing and van Wijk).

use super::bits::size;
use super::told::Block;
use crate::ui::colour::{Colour, Slate};
use crate::ui::dot;
use crate::ui::el::{Canvas, Now};
use crate::ui::gfx::{Gfx, Picture};
use crate::ui::motion::{Curve, LONG, between};
use crate::ui::shape::{Point, Rect};
use crate::ui::text::{Font, Letters, Side, Wrap};
use std::collections::HashMap;
use windows_numerics::Matrix3x2;

const TYPES: [(Colour, &str); 7] = [
    (Colour::hex(0xc08b77), "mp4 mkv avi mov wmv webm m4v ts bik bk2 usm"),
    (Colour::hex(0xc2af82), "jpg jpeg png gif webp heic bmp tif tiff psd raw dds svg"),
    (Colour::hex(0xae92b2), "mp3 flac wav m4a ogg opus aac wma wem bnk fsb"),
    (Colour::hex(0x7f9fbb), "exe dll sys msi msix ocx drv node pyd so"),
    (Colour::hex(0x8db298), "zip 7z rar gz xz cab iso vhd vhdx vmdk wim esd bz2 zst jar"),
    (Colour::hex(0x9ba4d0), "pak vpk ucas utoc bsa ba2 assets bundle rpf forge big wad gcf unity3d ress"),
    (Colour::hex(0x94bcbc), "pdf doc docx xls xlsx ppt pptx txt csv epub md html"),
];
const OTHER: Colour = Colour::hex(0x96a4b0);

pub fn type_of(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn colour_of_type(kind: &str) -> Colour {
    TYPES.iter().find(|(_, list)| !kind.is_empty() && list.split(' ').any(|t| t == kind)).map_or(OTHER, |t| t.0)
}

/// Splits a box between sizes, keeping the pieces as square as possible.
pub fn squarify(sizes: &[f64], r: Rect) -> Vec<Rect> {
    let [mut x, mut y, mut w, mut h] = [r.x, r.y, r.w, r.h].map(f64::from);
    let total: f64 = sizes.iter().sum();
    let mut out = Vec::with_capacity(sizes.len());
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return out;
    }
    let scale = w * h / total;
    let worst = |first: f64, last: f64, sum: f64, side: f64| ((side * side * first) / (sum * sum)).max(sum * sum / (side * side * last));
    let area = |i: usize| (sizes[i] * scale).max(1e-9);
    let mut i = 0;
    while i < sizes.len() {
        let side = w.min(h);
        let (first, mut sum, mut last) = (area(i), area(i), area(i));
        let mut next = i + 1;
        while next < sizes.len() && worst(first, area(next), sum + area(next), side) <= worst(first, last, sum, side) {
            last = area(next);
            sum += last;
            next += 1;
        }
        let thick = if side > 0.0 { sum / side } else { 0.0 };
        let mut at = 0.0;
        for i in i..next {
            let long = if thick > 0.0 { area(i) / thick } else { 0.0 };
            let [x, y, w, h] = if w >= h { [x, y + at, thick, long] } else { [x + at, y, long, thick] }.map(|v| v as f32);
            out.push(Rect::new(x, y, w, h));
            at += long;
        }
        if w >= h { (x, w) = (x + thick, w - thick) } else { (y, h) = (y + thick, h - thick) }
        i = next;
    }
    out
}

/// A block that has its place on the map.
#[derive(Clone)]
pub struct Spot {
    pub name: String,
    pub size: u64,
    pub file: bool,
    pub node: Vec<usize>,
    path: String,
    pub r: Rect,
    /// The names in its title, when it has room for one.
    title: Vec<String>,
    /// It has no box of its own, because the one around it holds nothing else.
    joined: bool,
    deep: usize,
}

const TITLE: f32 = 19.0;

/// The only folder in a block, if there is next to nothing beside it.
fn only(b: &Block) -> Option<&Block> {
    match &b.4[..] {
        [one] if !one.3 && !one.4.is_empty() && one.2 as f64 >= b.2 as f64 * 0.97 => Some(one),
        _ => None,
    }
}

/// Works out where every block goes. Folders come before what is in them. When
/// all of a folder is one other folder they share a title, as in "a \ b", so
/// that a long way down doesn't use up the room.
fn lay_out(block: &Block, node: Vec<usize>, path: String, r: Rect, (root, joined): (usize, bool), out: &mut Vec<Spot>) {
    let Block(_, name, size, file, inside) = block;
    let at = out.len();
    let deep = node.len() - root;
    out.push(Spot { name: name.clone(), size: *size, file: *file, node: node.clone(), path: path.clone(), r, title: vec![], joined, deep });
    if inside.is_empty() || r.w < 8.0 || r.h < 8.0 {
        return;
    }
    let inner = deep > 0 && !joined;
    let titled = inner && r.w > 46.0 && r.h > 38.0;
    if titled {
        let mut title = vec![name.clone()];
        let mut next = only(block);
        while let Some(b) = next {
            title.push(b.1.clone());
            next = only(b);
        }
        out[at].title = title;
    }
    let pad = if !inner { 0.0 } else if r.w > 30.0 && r.h > 30.0 { 3.0 } else { 1.0 };
    let r = r.within([if titled { TITLE } else { pad }, pad, pad, pad]);
    let step = |b: &Block| ([&node[..], &[b.0]].concat(), format!("{path}\\{}", b.1));
    if let Some(alone) = only(block).filter(|_| titled || joined) {
        let (node, path) = step(alone);
        return lay_out(alone, node, path, r, (root, true), out);
    }
    // The last piece stands for everything too small to draw.
    let known: u64 = inside.iter().map(|b| b.2).sum();
    let sizes: Vec<f64> = inside.iter().map(|b| b.2 as f64).chain([size.saturating_sub(known) as f64]).collect();
    for (b, r) in inside.iter().zip(squarify(&sizes, r)) {
        let (node, path) = step(b);
        lay_out(b, node, path, r, (root, false), out);
    }
}

/// A file: a flat piece of slate, a little lighter along the top.
pub fn tile(g: &mut Gfx, letters: Option<&mut Letters>, spot: (&str, u64), r: Rect, colour: Colour, less: f32) {
    // Neighbours stand apart by what shows between them.
    let gap = if r.w > 5.0 && r.h > 5.0 { 1.0 } else if r.w > 2.5 && r.h > 2.5 { 0.5 } else { 0.0 };
    let r = r.inset(gap);
    if r.w < 9.0 || r.h < 9.0 {
        return g.fill(&r, 0.0, colour);
    }
    let radius = 4.0f32.min(r.w / 6.0).min(r.h / 6.0);
    g.fill(&r, radius, colour);
    g.sheen(&r, radius);
    let Some(letters) = letters.filter(|_| !spot.0.is_empty() && r.w >= 44.0 && r.h >= 20.0) else { return };
    let ink = Colour::hex(0x12181d);
    fit(g, letters, spot.0, BOLD, (r.x + 7.0, r.y + 4.0), r.w - 14.0 - less, ink);
    if r.h >= 38.0 && r.w >= 54.0 {
        fit(g, letters, &size(spot.1), THIN, (r.x + 7.0, r.y + 19.0), r.w - 14.0, ink.a(0.78));
    }
}

const BOLD: Font = Font { weight: 600, ..Font::new(11.5, 16.0) };
const THIN: Font = Font::new(11.0, 16.0);

fn fit(g: &mut Gfx, letters: &mut Letters, text: &str, font: Font, at: Point, most: f32, c: Colour) {
    let whole = letters.shape(text, font, None, Wrap::Cut, Side::Left, &vec![]);
    if whole.w <= most {
        return g.letters(&whole, at, c);
    }
    // Two letters say nothing.
    if most > 20.0 {
        let cut = letters.shape(text, font, Some(most), Wrap::Cut, Side::Left, &vec![]);
        g.letters(&cut, at, c);
    }
}

/// Of a long way down the first and the last folder say the most.
fn fit_title(g: &mut Gfx, letters: &mut Letters, names: &[String], at: Point, most: f32, c: Colour) {
    let last = names.last().map_or("", |n| n.as_str());
    let mut ways = vec![names.join(" \\ ")];
    if names.len() > 2 {
        ways.push(format!("{} \\ … \\ {last}", names[0]));
    }
    if names.len() > 1 {
        ways.push(format!("… \\ {last}"));
    }
    let way = ways.iter().find(|way| letters.shape(way, BOLD, None, Wrap::Cut, Side::Left, &vec![]).w <= most);
    fit(g, letters, way.map_or(last, |w| w.as_str()), BOLD, at, most, c);
}

/// One folder as a map, drawn once.
struct Sheet {
    block: Block,
    root: Vec<usize>,
    base: String,
    spots: Vec<Spot>,
    size: (f32, f32),
    picture: Option<Picture>,
    look: Option<Colour>,
}

impl Sheet {
    fn arrange(&mut self, size: (f32, f32)) {
        if self.size != size {
            self.size = size;
            self.spots.clear();
            lay_out(&self.block, self.root.clone(), self.base.clone(), Rect::new(0.0, 0.0, size.0, size.1), (self.root.len(), false), &mut self.spots);
            self.picture = None;
        }
    }

    fn paint(&self, g: &mut Gfx, letters: &mut Letters, c: &Slate, tagged: &HashMap<String, Colour>) {
        for s in &self.spots {
            if s.deep == 0 || s.joined || s.r.w < 1.0 || s.r.h < 1.0 {
                continue;
            }
            let roomy = !tagged.is_empty() && s.r.w > 16.0 && s.r.h > 16.0;
            let tag = roomy.then(|| tagged.get(&s.path.to_lowercase())).flatten();
            let r = s.r;
            if s.file {
                tile(g, Some(letters), (&s.name, s.size), r, colour_of_type(&type_of(&s.name)), if tag.is_some() { 14.0 } else { 0.0 });
                if let Some(tag) = tag {
                    dot(g, (r.right() - 10.0, r.y + 12.0), *tag, Some(Colour::hex(0x12181d).a(0.75)));
                }
                continue;
            }
            let gap = if r.w > 8.0 && r.h > 8.0 { 1.0 } else { 0.0 };
            // Each folder is a shade further from the panel than the one around it.
            let face = c.panel.mix(c.ink, 0.05 + (s.deep - 1).min(8) as f32 * 0.035);
            g.fill(&r.inset(gap), 6.0f32.min(r.w / 6.0).min(r.h / 6.0), face);
            if s.title.is_empty() {
                continue;
            }
            let mut wide = 0.0;
            if r.w > 130.0 {
                let sum = letters.shape(&size(s.size), THIN, None, Wrap::Cut, Side::Left, &vec![]);
                wide = sum.w + 14.0;
                g.letters(&sum, (r.right() - wide + 6.0, r.y + 3.0), c.soft);
            }
            let aside = if let Some(tag) = tag {
                dot(g, (r.x + 11.0, r.y + 11.0), *tag, None);
                12.0
            } else {
                0.0
            };
            fit_title(g, letters, &s.title, (r.x + 8.0 + aside, r.y + 3.0), r.w - 14.0 - wide - aside, tag.copied().unwrap_or(c.ink));
        }
    }

    fn show(&mut self, g: &mut Gfx, letters: &mut Letters, r: &Rect, alpha: f32, c: &Slate, tagged: &HashMap<String, Colour>) {
        if self.look != Some(c.ground) || self.picture.as_ref().is_none_or(|p| !p.lives(g)) {
            self.look = Some(c.ground);
            let (w, h) = self.size;
            self.picture = g.picture(w, h, |g| self.paint(g, letters, c, tagged));
        }
        if let Some(p) = &self.picture {
            g.show(p, &Rect::new(r.x, r.y, p.w, p.h), alpha);
        }
    }

    fn spot(&self, node: &[usize]) -> Option<&Spot> {
        self.spots.iter().find(|s| s.node == node)
    }
}

/// How the map gets from one folder to another.
#[derive(Clone, Copy, PartialEq)]
enum Flight {
    /// Into the folder that was at this place.
    In(Rect),
    Out(Rect),
    /// The same folder, with less in it.
    Same,
}

/// Something that goes around blocks.
#[derive(Default)]
struct Outline {
    at: Option<Rect>,
    from: Rect,
    start: f64,
    alpha: f32,
}

impl Outline {
    /// Where it is now, on its way to a block. Says whether it still moves.
    fn step(&mut self, to: Option<Rect>, now: Now, passed: f32, time: f32) -> (Rect, bool) {
        let goal = if to.is_some() { 1.0 } else { 0.0 };
        if to.is_some() && self.at != to {
            self.from = if self.alpha > 0.0 && time > 0.0 { self.place(now, time) } else { to.unwrap_or_default() };
            (self.at, self.start) = (to, now.ms);
        }
        self.alpha = if now.calm { goal } else { (self.alpha + (goal - self.alpha).signum() * passed / 0.13).clamp(0.0, 1.0) };
        let moving = self.alpha != goal || (goal > 0.0 && time > 0.0 && now.ms - self.start < time as f64);
        (if now.calm { self.at.unwrap_or_default() } else { self.place(now, time) }, moving && !now.calm)
    }

    fn place(&self, now: Now, time: f32) -> Rect {
        let to = self.at.unwrap_or_default();
        let t = if time > 0.0 { Curve::Rest.at((now.ms - self.start) as f32 / time) } else { 1.0 };
        let part = |a, b| between(a, b, t);
        Rect::new(part(self.from.x, to.x), part(self.from.y, to.y), part(self.from.w, to.w), part(self.from.h, to.h))
    }
}

#[derive(Default)]
pub struct Map {
    now: Option<Sheet>,
    was: Option<(Sheet, Flight)>,
    born: Option<f64>,
    last: Option<f64>,
    size: (f32, f32),
    picked: Option<Vec<usize>>,
    over: Option<Vec<usize>>,
    mark: Outline,
    near: Outline,
    /// The colour of the first tag of each path that has one.
    tagged: HashMap<String, Colour>,
}

impl Map {
    pub fn root(&self) -> &[usize] {
        self.now.as_ref().map_or(&[], |s| &s.root)
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_none()
    }

    /// Shows a folder with what is in it. Coming from a folder around it or
    /// inside it, the view flies there.
    pub fn show(&mut self, block: Block, root: Vec<usize>, base: String) {
        let mut new = Sheet { block, root, base, spots: vec![], size: (0.0, 0.0), picture: None, look: None };
        if self.size.0 > 0.0 {
            new.arrange(self.size);
        }
        let old = self.now.take();
        self.was = old.filter(|_| self.size.0 > 0.0).and_then(|old| {
            let flight = if new.root == old.root {
                Flight::Same
            } else if new.root.len() > old.root.len() {
                Flight::In(old.spot(&new.root)?.r)
            } else {
                Flight::Out(new.spot(&old.root)?.r)
            };
            Some((old, flight)).filter(|_| !matches!(flight, Flight::In(r) | Flight::Out(r) if r.w <= 0.0 || r.h <= 0.0))
        });
        self.now = Some(new);
        self.born = None;
        self.over = None;
    }

    pub fn tag(&mut self, tagged: HashMap<String, Colour>) {
        if self.tagged != tagged {
            self.tagged = tagged;
            if let Some(sheet) = &mut self.now {
                sheet.picture = None;
            }
        }
    }

    pub fn pick(&mut self, node: &[usize]) {
        self.picked = Some(node.to_vec());
    }

    /// Says whether that changed anything.
    pub fn point(&mut self, node: Option<Vec<usize>>) -> bool {
        std::mem::replace(&mut self.over, node.clone()) != node
    }

    pub fn pointed(&self) -> Option<&Spot> {
        self.now.as_ref()?.spot(self.over.as_ref()?)
    }

    pub fn name(&self, node: &[usize]) -> Option<&str> {
        Some(&self.now.as_ref()?.spot(node)?.name)
    }

    pub fn at(&self, p: Point) -> Option<&Spot> {
        self.now.as_ref()?.spots.iter().skip(1).rev().find(|s| s.r.has(p))
    }
}

impl Canvas for Map {
    fn draw(&mut self, g: &mut Gfx, letters: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool {
        self.size = (r.w, r.h);
        let Some(sheet) = &mut self.now else { return false };
        if r.w < 1.0 || r.h < 1.0 {
            return false;
        }
        let resized = sheet.size != self.size;
        sheet.arrange(self.size);
        let first = self.born.is_none() && self.was.is_none();
        let born = *self.born.get_or_insert(now.ms);
        let passed = ((now.ms - self.last.unwrap_or(now.ms)) / 1000.0).min(0.05) as f32;
        if resized || now.calm {
            self.was = None;
        }
        let mut moving = first;
        let age = (now.ms - born) as f32;
        g.clip(&r);
        match &mut self.was {
            None => {
                // The first one comes in.
                let t = if now.calm { 1.0 } else { Curve::Out.at(age / LONG) };
                sheet.show(g, letters, &r, t, c, &self.tagged);
                moving |= t < 1.0;
            }
            Some((old, flight)) => {
                let t = age / if *flight == Flight::Same { LONG } else { LONG * 1.25 };
                // The whole map and the folder's own map cover the same spot all
                // the way.
                let fly = |g: &mut Gfx, sheet: &mut Sheet, letters: &mut Letters, small: &Rect, t: f32, whole: bool, alpha: f32, tagged: &HashMap<String, Colour>| {
                    let (x, y) = (r.w / small.w, r.h / small.h);
                    let [sx, sy, dx, dy] = if whole {
                        [between(1.0, x, t), between(1.0, y, t), -small.x * x * t, -small.y * y * t]
                    } else {
                        [between(1.0 / x, 1.0, t), between(1.0 / y, 1.0, t), small.x * (1.0 - t), small.y * (1.0 - t)]
                    };
                    let was = g.put(1.0, Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: r.x + dx, M32: r.y + dy });
                    sheet.show(g, letters, &Rect::new(0.0, 0.0, r.w, r.h), alpha, c, tagged);
                    g.back(was);
                };
                // What is around it goes early, before its names are stretched
                // much.
                let (outer, inner) = (|t: f32| (1.0 - t / 0.5).max(0.0), |t: f32| (t / 0.55).min(1.0));
                match *flight {
                    Flight::Same => {
                        old.show(g, letters, &r, 1.0, c, &self.tagged);
                        sheet.show(g, letters, &r, Curve::Ease.at(t), c, &self.tagged);
                    }
                    Flight::In(small) => {
                        let t = Curve::Travel.at(t);
                        fly(g, old, letters, &small, t, true, outer(t), &self.tagged);
                        fly(g, sheet, letters, &small, t, false, inner(t), &self.tagged);
                    }
                    Flight::Out(small) => {
                        let t = 1.0 - Curve::Travel.at(t);
                        fly(g, sheet, letters, &small, t, true, outer(t), &self.tagged);
                        fly(g, old, letters, &small, t, false, inner(t), &self.tagged);
                    }
                }
                moving = true;
                if t >= 1.0 {
                    self.was = None;
                }
            }
        }
        // The outlines lie on top, so choosing a block doesn't draw them all
        // again.
        let still = self.was.is_none();
        let sheet = self.now.as_ref();
        let spot = |node: &Option<Vec<usize>>| node.as_ref().filter(|n| still && !n.is_empty()).and_then(|n| sheet?.spot(n)).map(|s| s.r.moved((r.x, r.y)));
        let (near, a) = self.near.step(spot(&self.over), now, passed, 0.0);
        let (mark, b) = self.mark.step(spot(&self.picked), now, passed, 220.0);
        if self.near.alpha > 0.0 {
            g.fill(&near, 5.0, Colour::WHITE.a(0.12 * self.near.alpha));
            g.outline(&near, 5.0, 1.5, c.ink.a(0.7 * self.near.alpha));
        }
        if self.mark.alpha > 0.0 {
            g.outline(&mark.inset(-1.0), 7.0, 1.0, c.ground.a(self.mark.alpha));
            g.outline(&mark, 6.0, 2.0, c.ink.a(self.mark.alpha));
        }
        g.unclip();
        moving |= a || b;
        self.last = moving.then_some(now.ms);
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_fill_their_box_and_share_it_fairly() {
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let out = squarify(&sizes, Rect::new(0.0, 0.0, 600.0, 400.0));
        assert_eq!(out.len(), sizes.len());
        for (size, r) in sizes.iter().zip(&out) {
            assert!((r.w * r.h - *size as f32 * 10_000.0).abs() < 20.0, "{r:?}");
            assert!(r.w / r.h < 4.0 && r.h / r.w < 4.0);
        }
        assert!(squarify(&[0.0], Rect::new(0.0, 0.0, 10.0, 10.0)).is_empty());
    }

    #[test]
    fn a_long_way_down_shares_one_title() {
        let file = Block(0, "a.pak".into(), 100, true, vec![]);
        let deep = Block(0, "c".into(), 100, false, vec![file]);
        let folder = Block(2, "b".into(), 100, false, vec![deep]);
        let root = Block(0, "".into(), 100, false, vec![folder]);
        let mut spots = vec![];
        lay_out(&root, vec![], "C:".into(), Rect::new(0.0, 0.0, 300.0, 200.0), (0, false), &mut spots);
        assert_eq!(spots[1].title, ["b", "c"]);
        assert_eq!((spots[1].path.as_str(), spots[1].node.as_slice()), (r"C:\b", &[2][..]));
        assert!(spots[2].joined && spots[3].path == r"C:\b\c\a.pak");
    }

    #[test]
    fn types_have_colours() {
        assert_eq!(type_of("Film.MP4"), "mp4");
        assert_eq!((type_of(".gitignore"), type_of("none")), (String::new(), String::new()));
        assert_ne!(colour_of_type("mp4"), OTHER);
        assert_eq!(colour_of_type(""), OTHER);
    }
}
