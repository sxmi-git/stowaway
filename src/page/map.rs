//! Draws folders as nested blocks sized by how much space they take (a
//! "squarified" treemap, after Bruls, Huizing and van Wijk).

use super::bits::size;
use super::told::Block;
use crate::ui::colour::{Colour, Slate};
use crate::ui::dot;
use crate::ui::el::{Canvas, Now};
use crate::ui::gfx::{Gfx, Picture};
use crate::ui::motion::{Curve, LONG, between};
use crate::ui::paint::strike;
use crate::ui::shape::{Point, Rect};
use crate::ui::text::{Font, Letters, Side, Wrap};
use std::collections::HashMap;
use crate::ui::matrix::Matrix3x2;

const TYPES: [(Colour, &str); 7] = [
    (Colour::hex(0xc08b77), "mp4 mkv avi mov wmv webm m4v ts bik bk2 usm"),
    (Colour::hex(0xc2af82), "jpg jpeg png gif webp heic bmp tif tiff psd raw dds svg car icns"),
    (Colour::hex(0xae92b2), "mp3 flac wav m4a ogg opus aac wma wem bnk fsb aif aiff caf"),
    (Colour::hex(0x7f9fbb), "exe dll sys msi msix ocx drv node pyd so dylib dylddata a"),
    (Colour::hex(0x8db298), "zip 7z rar gz xz cab iso vhd vhdx vmdk wim esd bz2 zst jar tar tgz dmg pkg xip ipa apk sparseimage"),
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
pub struct Spot {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub file: bool,
    /// It stands for everything in its folder that is too small for a block.
    pub small: bool,
    /// It was deleted, and is only still shown.
    pub gone: bool,
    pub r: Rect,
    /// Which spot is around it, and its number in there.
    up: usize,
    at: usize,
    fill: Fill,
    /// The names in its title, when it has room for one.
    title: Vec<String>,
    /// It has no box of its own, because the one around it holds nothing else.
    joined: bool,
    deep: usize,
}

enum Fill {
    /// Other blocks.
    Blocks,
    Plain(Colour),
    /// What was deleted.
    Gone,
    /// How much of it is in which colour, the most first.
    Grains(Vec<(Colour, f32)>),
}

const TITLE: f32 = 19.0;

/// How long somebody holds still before the map is drawn in its new size.
const STILL: f64 = 70.0;

impl Block {
    /// How large its block is. What is gone keeps its room, so that the others
    /// stay where they are.
    fn room(&self) -> u64 {
        self.size + self.lost
    }
}

/// The only folder in a block, if there is next to nothing beside it.
fn only(b: &Block) -> Option<&Block> {
    match &b.kids[..] {
        [one] if !one.file && !one.gone && one.room() as f64 >= b.room() as f64 * 0.97 => Some(one),
        _ => None,
    }
}

/// What a folder has in it that is too small for a block: how much that is, and
/// how many files.
fn rest(b: &Block) -> (u64, u64) {
    if b.gone {
        return (0, 0);
    }
    let known = b.kids.iter().filter(|kid| !kid.gone).fold((0, 0), |sum, kid| (sum.0 + kid.size, sum.1 + kid.files));
    (b.size.saturating_sub(known.0), b.files.saturating_sub(known.1))
}

/// The colours of what is too small for a block, the most first.
fn grains(b: &Block) -> Vec<(Colour, f32)> {
    let whole = rest(b).0.max(1) as f32;
    let mut all: Vec<(Colour, f32)> = vec![];
    let named: f32 = b.rest.iter().map(|(_, size)| *size as f32 / whole).sum();
    let known = b.rest.iter().map(|(kind, size)| (colour_of_type(kind), *size as f32 / whole));
    for (colour, part) in known.chain([(OTHER, (1.0 - named).max(0.0))]) {
        match all.iter_mut().find(|(c, _)| *c == colour) {
            Some((_, sum)) => *sum += part,
            None => all.push((colour, part)),
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all
}

/// What a folder looks like that there is no room to look into.
fn in_one(b: &Block) -> Fill {
    match b.kids.first() {
        _ if b.gone => Fill::Gone,
        _ if b.file => Fill::Plain(colour_of_type(&type_of(&b.name))),
        Some(kid) if kid.room() >= rest(b).0 => in_one(kid),
        _ => Fill::Plain(grains(b).first().map_or(OTHER, |g| g.0)),
    }
}

/// Works out where every block goes. Folders come before what is in them. When
/// all of a folder is one other folder they share a title, as in "a \ b", so
/// that a long way down doesn't use up the room.
fn lay_out(b: &Block, r: Rect, up: usize, (deep, joined): (usize, bool), out: &mut Vec<Spot>) {
    let here = out.len();
    let fill = if b.file || b.gone || r.w < 4.0 || r.h < 4.0 { in_one(b) } else { Fill::Blocks };
    let whole = !matches!(fill, Fill::Blocks);
    out.push(Spot { name: b.name.clone(), size: b.size, files: b.files, file: b.file, small: false, gone: b.gone, r, up, at: b.at, fill, title: vec![], joined, deep });
    if whole {
        return;
    }
    let inner = deep > 0 && !joined;
    let titled = inner && r.w > 46.0 && r.h > 38.0;
    if titled {
        let mut title = vec![b.name.clone()];
        let mut next = only(b);
        while let Some(b) = next {
            title.push(b.name.clone());
            next = only(b);
        }
        out[here].title = title;
    }
    let pad = match r.w.min(r.h) {
        _ if !inner => 0.0,
        30.0.. => 3.0,
        12.0.. => 1.0,
        _ => 0.0,
    };
    let r = r.within([if titled { TITLE } else { pad }, pad, pad, pad]);
    if let Some(alone) = only(b).filter(|_| titled || joined) {
        return lay_out(alone, r, here, (deep + 1, true), out);
    }
    // What is too small for a block goes where its size puts it, so that
    // nothing is left empty.
    let (size, files) = rest(b);
    let mut parts: Vec<(u64, Option<&Block>)> = b.kids.iter().map(|kid| (kid.room(), Some(kid))).collect();
    if size > 0 {
        parts.insert(parts.partition_point(|part| part.0 >= size), (size, None));
    }
    let divide = |parts: &[(u64, Option<&Block>)]| squarify(&parts.iter().map(|part| part.0 as f64).collect::<Vec<_>>(), r);
    let mut places = divide(&parts);
    // Next to nothing would only be a thin line along the edge, so the others
    // share its room.
    if let Some(n) = parts.iter().position(|part| part.1.is_none())
        && parts.len() > 1
        && size < b.room() / 50
        && places[n].w.min(places[n].h) < 3.0
    {
        parts.remove(n);
        places = divide(&parts);
    }
    for ((size, kid), r) in parts.into_iter().zip(places) {
        match kid {
            Some(kid) => lay_out(kid, r, here, (deep + 1, false), out),
            None => out.push(Spot { name: String::new(), size, files, file: false, small: true, gone: false, r, up: here, at: 0, fill: Fill::Grains(grains(b)), title: vec![], joined: false, deep: deep + 1 }),
        }
    }
}

/// Each folder is a shade further from the panel than the one around it.
fn shade_of(deep: usize, c: &Slate) -> Colour {
    if deep == 0 { c.panel } else { c.panel.mix(c.ink, 0.05 + (deep - 1).min(8) as f32 * 0.035) }
}

/// The same number every time, for things that should look as if by chance.
fn chance(n: usize) -> f32 {
    let n = (n as u32).wrapping_mul(0x9E37_79B1);
    ((n ^ n >> 15).wrapping_mul(0x85EB_CA77) >> 16) as f32 / 65536.0
}

/// Many small files: a grain for each of them, or as many as there is room for,
/// with `behind` showing between them.
fn gravel(g: &mut Gfx, r: Rect, files: u64, colours: &[(Colour, f32)], behind: Colour) {
    let r = if r.w < 11.0 || r.h < 11.0 { r } else { r.inset(1.0) };
    let grain = (r.w * r.h / files.max(1) as f32).sqrt().clamp(5.0, 14.0);
    let [across, down] = [r.w, r.h].map(|long| (long / grain).round().max(1.0));
    let (w, h) = (r.w / across, r.h / down);
    // The colours follow each other along the longer side, the most first.
    // Drawing a row of grains at once is much quicker than one by one.
    let long = r.w >= r.h;
    let (rows, each) = if long { (across, down) } else { (down, across) };
    let all = across * down;
    let some = |g: &mut Gfx, row: f32, rows: f32, from: f32, n: f32, c: Colour| {
        let one = if long { Rect::new(r.x + row * w, r.y + from * h, rows * w, n * h) } else { Rect::new(r.x + from * w, r.y + row * h, n * w, rows * h) };
        g.fill(&one, 0.0, c);
    };
    let (mut at, mut sum) = (0.0f32, 0.0);
    for (n, (colour, part)) in colours.iter().enumerate() {
        sum += part;
        let end = if n + 1 == colours.len() { all } else { (sum * all).round().clamp(at, all) };
        let colour = colour.shade(0.95);
        while at < end {
            let (row, from) = ((at / each).floor(), at % each);
            // Whole rows together, and what is left of one by itself.
            let whole = if from == 0.0 { ((end - at) / each).floor() } else { 0.0 };
            let n = if whole > 0.0 { whole * each } else { (each - from).min(end - at) };
            some(g, row, whole.max(1.0), from, if whole > 0.0 { each } else { n }, colour);
            at += n;
        }
    }
    // A few are darker than the others.
    for n in (0..all as usize).filter(|n| chance(*n) < 0.2) {
        some(g, (n as f32 / each).floor().min(rows - 1.0), 1.0, n as f32 % each, 1.0, Colour::hex(0).a(0.13));
    }
    if w.min(h) >= 4.0 {
        let thin = g.thin();
        (1..across as usize).for_each(|n| g.fill(&Rect::new(g.snap(r.x + n as f32 * w) - thin, r.y, thin, r.h), 0.0, behind));
        (1..down as usize).for_each(|n| g.fill(&Rect::new(r.x, g.snap(r.y + n as f32 * h) - thin, r.w, thin), 0.0, behind));
    }
}

/// A file: a flat piece of slate, a little lighter along the top.
pub fn tile(g: &mut Gfx, letters: Option<&mut Letters>, spot: (&str, u64), r: Rect, colour: Colour, less: f32) {
    // Neighbours stand apart by what shows between them.
    if r.w < 11.0 || r.h < 11.0 {
        let gap = if r.w > 3.0 && r.h > 3.0 { g.thin() } else { 0.0 };
        return g.fill(&r.within([0.0, gap, gap, 0.0]), 0.0, colour);
    }
    let r = r.inset(1.0);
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

/// Something that was deleted: only its outline, and its name with a line
/// through it.
fn gone_tile(g: &mut Gfx, letters: &mut Letters, spot: (&str, u64), r: Rect, c: &Slate) {
    if r.w < 11.0 || r.h < 11.0 {
        let gap = if r.w > 3.0 && r.h > 3.0 { g.thin() } else { 0.0 };
        return g.fill(&r.within([0.0, gap, gap, 0.0]), 0.0, c.panel.mix(c.gone, 0.62));
    }
    let r = r.inset(1.0);
    let radius = 4.0f32.min(r.w / 6.0).min(r.h / 6.0);
    g.fill(&r, radius, c.panel.mix(c.gone, 0.2));
    g.outline(&r, radius, 1.5, c.gone);
    if spot.0.is_empty() || r.w < 44.0 || r.h < 20.0 {
        return;
    }
    if let Some((w, base)) = fit(g, letters, spot.0, BOLD, (r.x + 7.0, r.y + 4.0), r.w - 14.0, c.gone) {
        strike(g, (r.x + 7.0, r.y + 4.0 + base), w, BOLD.size, c.gone);
    }
    if r.h >= 38.0 && r.w >= 54.0 {
        fit(g, letters, &size(spot.1), THIN, (r.x + 7.0, r.y + 19.0), r.w - 14.0, c.gone.a(0.85));
    }
}

const BOLD: Font = Font { weight: 600, ..Font::new(11.5, 16.0) };
const THIN: Font = Font::new(11.0, 16.0);

/// Writes as much of it as there is room for. Gives how wide that is and where
/// its letters stand.
fn fit(g: &mut Gfx, letters: &mut Letters, text: &str, font: Font, at: Point, most: f32, c: Colour) -> Option<(f32, f32)> {
    let mut shaped = letters.shape(text, font, None, Wrap::Cut, Side::Left, &vec![]);
    if shaped.w > most {
        // Two letters say nothing.
        if most <= 20.0 {
            return None;
        }
        shaped = letters.shape(text, font, Some(most), Wrap::Cut, Side::Left, &vec![]);
    }
    g.letters(&shaped, at, c);
    Some((shaped.w.min(most), shaped.base))
}

const BETWEEN: &str = here!(" \\ ", " / ");

/// Of a long way down the first and the last folder say the most.
fn fit_title(g: &mut Gfx, letters: &mut Letters, names: &[String], at: Point, most: f32, c: Colour) {
    let last = names.last().map_or("", |n| n.as_str());
    let mut ways = vec![names.join(BETWEEN)];
    if names.len() > 2 {
        ways.push(format!("{}{BETWEEN}…{BETWEEN}{last}", names[0]));
    }
    if names.len() > 1 {
        ways.push(format!("…{BETWEEN}{last}"));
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
    /// Says whether that changed anything.
    fn arrange(&mut self, size: (f32, f32)) -> bool {
        if self.size == size {
            return false;
        }
        self.size = size;
        self.spots.clear();
        lay_out(&self.block, Rect::new(0.0, 0.0, size.0, size.1), 0, (0, false), &mut self.spots);
        self.picture = None;
        true
    }

    fn paint(&self, g: &mut Gfx, letters: &mut Letters, c: &Slate, tagged: &HashMap<String, Colour>) {
        for (n, s) in self.spots.iter().enumerate() {
            let r = s.r;
            let roomy = !tagged.is_empty() && !s.small && !s.gone && r.w > 16.0 && r.h > 16.0;
            let tag = if roomy { tagged.get(&self.path(n).to_lowercase()) } else { None };
            match &s.fill {
                Fill::Grains(colours) => gravel(g, r, s.files, colours, self.face(s.up, c)),
                Fill::Gone => gone_tile(g, letters, (&s.name, s.size), r, c),
                Fill::Plain(colour) => {
                    // So that small ones beside each other can be told apart.
                    let colour = if r.w < 11.0 || r.h < 11.0 { colour.shade(0.9 + 0.1 * chance(n)) } else { *colour };
                    tile(g, Some(letters), (&s.name, s.size), r, colour, if tag.is_some() { 14.0 } else { 0.0 });
                    if let Some(tag) = tag {
                        dot(g, (r.right() - 10.0, r.y + 12.0), *tag, Some(Colour::hex(0x12181d).a(0.75)));
                    }
                }
                Fill::Blocks if s.deep == 0 || s.joined => {}
                Fill::Blocks => self.paint_folder(g, letters, s, tag, c),
            }
        }
    }

    /// What is behind the blocks in a folder.
    fn face(&self, mut spot: usize, c: &Slate) -> Colour {
        while self.spots[spot].joined {
            spot = self.spots[spot].up;
        }
        shade_of(self.spots[spot].deep, c)
    }

    fn paint_folder(&self, g: &mut Gfx, letters: &mut Letters, s: &Spot, tag: Option<&Colour>, c: &Slate) {
        let r = s.r;
        let gap = if r.w > 12.0 && r.h > 12.0 { 1.0 } else { 0.0 };
        g.fill(&r.inset(gap), 6.0f32.min(r.w / 6.0).min(r.h / 6.0), shade_of(s.deep, c));
        if s.title.is_empty() {
            return;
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

    /// The same in a box of another size.
    fn stretch(&mut self, g: &mut Gfx, letters: &mut Letters, r: &Rect, alpha: f32, c: &Slate, tagged: &HashMap<String, Colour>) {
        if alpha <= 0.0 {
            return;
        }
        let (x, y) = (r.w / self.size.0.max(1.0), r.h / self.size.1.max(1.0));
        if (r.w - self.size.0).abs() <= 0.5 && (r.h - self.size.1).abs() <= 0.5 {
            return self.show(g, letters, r, alpha, c, tagged);
        }
        let was = g.put(1.0, Matrix3x2 { M11: x, M12: 0.0, M21: 0.0, M22: y, M31: r.x, M32: r.y });
        self.show(g, letters, &Rect::new(0.0, 0.0, r.w, r.h), alpha, c, tagged);
        g.back(was);
    }

    /// Which spot a place in the tree has.
    fn spot(&self, node: &[usize]) -> Option<usize> {
        let mut here = 0;
        for at in node.strip_prefix(&self.root[..])? {
            here = (here + 1..self.spots.len()).find(|n| self.spots[*n].up == here && self.spots[*n].at == *at && !self.spots[*n].small)?;
        }
        (here < self.spots.len()).then_some(here)
    }

    /// The spots around one and itself, from the inside out, without the whole.
    fn around(&self, spot: usize) -> impl Iterator<Item = &Spot> {
        std::iter::successors(Some(spot), |n| Some(self.spots[*n].up)).take_while(|n| *n > 0).map(|n| &self.spots[n]).filter(|s| !s.small)
    }

    /// Where a spot is in the tree. What is too small has the place of its
    /// folder.
    fn node(&self, spot: usize) -> Vec<usize> {
        let mut way: Vec<usize> = self.around(spot).map(|s| s.at).collect();
        way.extend(self.root.iter().rev());
        way.reverse();
        way
    }

    fn path(&self, spot: usize) -> String {
        let mut names: Vec<&str> = self.around(spot).map(|s| s.name.as_str()).collect();
        names.push(&self.base);
        names.reverse();
        names.join(std::path::MAIN_SEPARATOR_STR)
    }
}

/// How the map gets from one folder to another.
#[derive(Clone, Copy, PartialEq)]
enum Flight {
    /// Into the folder that was at this place.
    In(Rect),
    Out(Rect),
    /// The same folder, with less in it or more to see.
    Same,
    /// The same in another size.
    Size,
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
    /// The size it is on its way to, if somebody else makes it larger or
    /// smaller. It is drawn for that right away and stretched until then.
    pub goal: Option<(f32, f32)>,
    /// The size that somebody is dragging it to, and since when.
    pulled: ((f32, f32), f64),
    picked: Option<Vec<usize>>,
    /// Which spots are chosen and under the pointer.
    chosen: Option<usize>,
    over: Option<usize>,
    mark: Outline,
    near: Outline,
    /// The colour of the first tag of each path that has one.
    tagged: HashMap<String, Colour>,
}

/// What a spot is about.
pub struct About {
    pub node: Vec<usize>,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub file: bool,
    pub small: bool,
    pub gone: bool,
    /// The name and size of the folder it is in, and of what the map shows.
    pub around: (String, u64),
}

impl Map {
    pub fn root(&self) -> &[usize] {
        self.now.as_ref().map_or(&[], |s| &s.root)
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_none()
    }

    /// How many blocks there is room for.
    pub fn pieces(&self) -> Option<u64> {
        let (w, h) = self.goal.unwrap_or(self.size);
        (w > 0.0 && h > 0.0).then_some((w * h / 6.0) as u64)
    }

    /// Shows a folder with what is in it. Coming from a folder around it or
    /// inside it, the view flies there.
    pub fn show(&mut self, block: Block, root: Vec<usize>, base: String) {
        let mut new = Sheet { block, root, base, spots: vec![], size: (0.0, 0.0), picture: None, look: None };
        let size = self.goal.unwrap_or(self.size);
        if size.0 > 0.0 {
            new.arrange(size);
        }
        let old = self.now.take();
        self.was = old.filter(|_| size.0 > 0.0).and_then(|old| {
            let flight = if new.root == old.root {
                Flight::Same
            } else if new.root.len() > old.root.len() {
                Flight::In(old.spots[old.spot(&new.root)?].r)
            } else {
                Flight::Out(new.spots[new.spot(&old.root)?].r)
            };
            Some((old, flight)).filter(|_| !matches!(flight, Flight::In(r) | Flight::Out(r) if r.w <= 0.0 || r.h <= 0.0))
        });
        self.now = Some(new);
        self.born = None;
        self.over = None;
        self.find_chosen();
    }

    fn find_chosen(&mut self) {
        self.chosen = self.picked.as_ref().filter(|node| !node.is_empty()).and_then(|node| self.now.as_ref()?.spot(node)).filter(|spot| *spot > 0);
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
        self.find_chosen();
    }

    /// The pointer is on a spot, or on none. Says whether that changed anything.
    pub fn point(&mut self, spot: Option<usize>) -> bool {
        std::mem::replace(&mut self.over, spot) != spot
    }

    pub fn name(&self, node: &[usize]) -> Option<&str> {
        let sheet = self.now.as_ref()?;
        Some(&sheet.spots[sheet.spot(node)?].name)
    }

    pub fn at(&self, (x, y): Point) -> Option<usize> {
        let sheet = self.now.as_ref()?;
        let p = (x * sheet.size.0 / self.size.0.max(1.0), y * sheet.size.1 / self.size.1.max(1.0));
        (1..sheet.spots.len()).rev().find(|n| sheet.spots[*n].r.has(p))
    }

    pub fn about(&self, spot: usize) -> Option<About> {
        let sheet = self.now.as_ref()?;
        let s = sheet.spots.get(spot)?;
        let up = &sheet.spots[s.up];
        let name = |n: &str| if n.is_empty() { crate::scan::called(&sheet.base) } else { n.to_string() };
        Some(About {
            node: sheet.node(spot),
            path: sheet.path(spot),
            name: name(if s.small { &up.name } else { &s.name }),
            size: s.size,
            files: s.files,
            file: s.file,
            small: s.small,
            gone: s.gone,
            around: (name(&up.name), up.size),
        })
    }
}

impl Canvas for Map {
    fn draw(&mut self, g: &mut Gfx, letters: &mut Letters, r: Rect, now: Now, c: &Slate) -> bool {
        self.size = (r.w, r.h);
        let goal = self.goal.unwrap_or(self.size);
        if self.now.is_none() || r.w < 1.0 || r.h < 1.0 {
            return false;
        }
        let first = self.born.is_none() && self.was.is_none();
        let sheet = self.now.as_mut().unwrap();
        let mut moving = first;
        let far = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() > 0.5 || (a.1 - b.1).abs() > 0.5;
        let size = if far(sheet.size, goal) {
            // Drawing it anew takes a moment, so while somebody drags it larger
            // or smaller the picture is stretched, until they hold still.
            if far(self.pulled.0, goal) {
                self.pulled = (goal, now.ms);
            }
            if self.goal.is_none() && sheet.size.0 > 0.0 && now.ms - self.pulled.1 < STILL {
                moving = true;
                sheet.size
            } else {
                let old = Some(sheet.size).filter(|size| size.0 > 0.0 && !now.calm);
                let old = old.map(|size| Sheet { block: Block::default(), root: vec![], base: String::new(), spots: vec![], size, picture: sheet.picture.take(), look: sheet.look });
                sheet.arrange(goal);
                if let Some(old) = old.filter(|old| old.picture.is_some()) {
                    self.was = Some((old, Flight::Size));
                    self.born = None;
                }
                self.over = None;
                self.find_chosen();
                goal
            }
        } else {
            sheet.size
        };
        if now.calm {
            self.was = None;
        }
        let sheet = self.now.as_mut().unwrap();
        let born = *self.born.get_or_insert(now.ms);
        let passed = ((now.ms - self.last.unwrap_or(now.ms)) / 1000.0).min(0.05) as f32;
        let age = (now.ms - born) as f32;
        g.clip(&r);
        match &mut self.was {
            None => {
                // The first one comes in.
                let t = if now.calm { 1.0 } else { Curve::Out.at(age / LONG) };
                sheet.stretch(g, letters, &r, t, c, &self.tagged);
                moving |= t < 1.0;
            }
            Some((old, flight)) => {
                let t = age / if matches!(flight, Flight::Same | Flight::Size) { LONG } else { LONG * 1.25 };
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
                    Flight::Same | Flight::Size => {
                        old.stretch(g, letters, &r, 1.0, c, &self.tagged);
                        sheet.stretch(g, letters, &r, Curve::Ease.at(t), c, &self.tagged);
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
        let still = self.was.as_ref().is_none_or(|was| was.1 == Flight::Size);
        let sheet = self.now.as_ref().unwrap();
        let (x, y) = (r.w / size.0, r.h / size.1);
        let place = |spot: Option<usize>| {
            let s = sheet.spots.get(spot.filter(|_| still)?)?.r;
            Some(Rect::new(r.x + s.x * x, r.y + s.y * y, s.w * x, s.h * y))
        };
        let (near, a) = self.near.step(place(self.over), now, passed, 0.0);
        let (mark, b) = self.mark.step(place(self.chosen), now, passed, if far(size, self.size) { 0.0 } else { 220.0 });
        if self.near.alpha > 0.0 {
            g.fill(&near, 5.0f32.min(near.w / 4.0).min(near.h / 4.0), Colour::WHITE.a(0.12 * self.near.alpha));
            g.outline(&near.inset(-0.5), 5.0f32.min(near.w / 4.0).min(near.h / 4.0), 1.5, c.ink.a(0.8 * self.near.alpha));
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

    fn file(at: usize, name: &str, size: u64) -> Block {
        Block { at, name: name.into(), size, files: 1, file: true, ..Block::default() }
    }

    fn folder(at: usize, name: &str, size: u64, files: u64, kids: Vec<Block>) -> Block {
        Block { at, name: name.into(), size, files, kids, ..Block::default() }
    }

    const BASE: &str = here!(r"C:\x", "/x");

    fn sheet(block: Block, size: (f32, f32)) -> Sheet {
        let mut sheet = Sheet { block, root: vec![7], base: BASE.into(), spots: vec![], size: (0.0, 0.0), picture: None, look: None };
        assert!(sheet.arrange(size) && !sheet.arrange(size));
        sheet
    }

    #[test]
    fn a_long_way_down_shares_one_title() {
        let deep = folder(0, "c", 100, 1, vec![file(0, "a.pak", 100)]);
        let s = sheet(folder(0, "", 100, 1, vec![folder(2, "b", 100, 1, vec![deep])]), (300.0, 200.0));
        assert_eq!(s.spots[1].title, ["b", "c"]);
        assert_eq!((s.path(1).as_str(), s.node(1)), (here!(r"C:\x\b", "/x/b"), vec![7, 2]));
        assert!(s.spots[2].joined && s.path(3) == here!(r"C:\x\b\c\a.pak", "/x/b/c/a.pak"));
        assert_eq!((s.spot(&[7, 2, 0, 0]), s.spot(&[7]), s.spot(&[7, 3]), s.spot(&[1])), (Some(3), Some(0), None, None));
    }

    /// Wherever somebody looks there is a file, or a folder's title or edge.
    #[test]
    fn nothing_is_left_empty() {
        let few = folder(0, "few", 400, 9, vec![file(0, "a.mp4", 250), file(1, "b.dll", 10)]);
        // Nothing in it is large enough, and nothing is known about this one.
        let mut fine = folder(1, "fine", 300, 5000, vec![]);
        fine.rest = vec![("dll".into(), 200), ("jpg".into(), 40)];
        let s = sheet(folder(0, "", 1000, 6000, vec![few, fine, folder(4, "none", 200, 90, vec![])]), (640.0, 300.0));
        let small: Vec<_> = s.spots.iter().filter(|s| s.small).map(|s| (s.size, s.files)).collect();
        assert_eq!(small, [(140, 7), (300, 5000), (200, 90), (100, 901)]);
        for x in 0..160 {
            for y in 0..75 {
                let p = (x as f32 * 4.0 + 1.0, y as f32 * 4.0 + 1.0);
                let on = (1..s.spots.len()).rev().find(|n| s.spots[*n].r.has(p)).unwrap_or_else(|| panic!("nothing at {p:?}"));
                if matches!(s.spots[on].fill, Fill::Blocks) {
                    let edge = s.spots[on].r;
                    assert!(p.1 < edge.y + TITLE || !edge.inset(3.1).has(p), "a hole in {} at {p:?}", s.spots[on].name);
                }
            }
        }
        // The colours of a folder add up, and the most comes first.
        let Fill::Grains(colours) = &s.spots.iter().find(|s| s.size == 300 && s.small).unwrap().fill else { panic!() };
        assert_eq!(colours[0].0, colour_of_type("dll"));
        assert!((colours.iter().map(|c| c.1).sum::<f32>() - 1.0).abs() < 0.001 && colours.len() == 3);
    }

    #[test]
    fn what_is_gone_keeps_its_place() {
        let all = |gone: bool| {
            let film = Block { gone, ..file(0, "film.mkv", 400) };
            let (size, lost) = if gone { (200, 400) } else { (600, 0) };
            let films = Block { lost, ..folder(0, "Films", size, 2, vec![film, file(1, "short.mkv", 200)]) };
            sheet(Block { lost, ..folder(0, "", size + 300, 3, vec![films, file(1, "disc.iso", 300)]) }, (600.0, 400.0))
        };
        let (was, now) = (all(false), all(true));
        let places = |s: &Sheet| s.spots.iter().map(|s| (s.name.clone(), s.r)).collect::<Vec<_>>();
        assert_eq!(places(&was), places(&now));
        let gone: Vec<_> = now.spots.iter().filter(|s| s.gone).map(|s| (s.name.as_str(), s.size, matches!(s.fill, Fill::Gone))).collect();
        assert_eq!(gone, [("film.mkv", 400, true)]);
        // The folder says what is left in it.
        assert_eq!(now.spots.iter().find(|s| s.name == "Films").unwrap().size, 200);
    }

    #[test]
    fn types_have_colours() {
        assert_eq!(type_of("Film.MP4"), "mp4");
        assert_eq!((type_of(".gitignore"), type_of("none")), (String::new(), String::new()));
        assert_ne!(colour_of_type("mp4"), OTHER);
        assert_eq!(colour_of_type(""), OTHER);
    }
}
