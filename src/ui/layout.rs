//! Works out how large everything is and where it goes. The rules are those of
//! web pages, as far as they are needed here.

use super::Scroll;
use super::el::{El, Flow, Id, Place, Track, What};
use super::shape::Rect;
use super::text::{Letters, Wrap};
use std::collections::HashMap;

/// How much room a scroll bar takes.
pub const BAR: f32 = 10.0;

/// Something in a line that wants room: what it starts from and can't do
/// without, how much it wants of what is left, and whether it can do with less.
#[derive(Clone, Copy)]
struct Part {
    base: f32,
    least: f32,
    grows: f32,
    shrinks: bool,
}

/// How the room is divided between things in a line.
fn share(room: f32, parts: &[Part]) -> Vec<f32> {
    let mut sizes: Vec<Option<f32>> = vec![None; parts.len()];
    loop {
        let sum = |of: &dyn Fn(&Part) -> f32| parts.iter().zip(&sizes).filter(|(_, size)| size.is_none()).map(|(part, _)| of(part)).sum::<f32>();
        let left = room - sizes.iter().flatten().sum::<f32>() - sum(&|p| p.base);
        let (wants, gives) = (sum(&|p| p.grows), sum(&|p| if p.shrinks { p.base } else { 0.0 }));
        let now: Vec<f32> = parts
            .iter()
            .map(|p| match left {
                _ if left > 0.0 && wants > 0.0 => p.base + left * p.grows / wants,
                _ if left < 0.0 && p.shrinks && gives > 0.0 => (p.base + left * p.base / gives).max(0.0),
                _ => p.base,
            })
            .collect();
        // Those that would get too little have what they need, and the others
        // share the rest.
        let mut more = false;
        for ((size, part), now) in sizes.iter_mut().zip(parts).zip(&now) {
            if size.is_none() && *now < part.least {
                (*size, more) = (Some(part.least), true);
            }
        }
        if !more {
            return sizes.iter().zip(now).map(|(size, now)| size.unwrap_or(now)).collect();
        }
    }
}

/// Where the first thing goes, and how much further apart they all are.
fn spread(left: f32, along: Place, n: usize) -> (f32, f32) {
    match along {
        Place::Middle => (left / 2.0, 0.0),
        Place::End => (left, 0.0),
        Place::Apart if n > 1 => (0.0, left.max(0.0) / (n - 1) as f32),
        _ => (0.0, 0.0),
    }
}

impl El {
    /// The border and what is kept clear inside it: top, right, bottom, left.
    fn edges(&self) -> [f32; 4] {
        let line = if self.s.border.is_some() { self.s.border_width } else { 0.0 };
        let strip = self.s.left_strip.map_or(0.0, |(w, _)| w);
        let [top, right, bottom, left] = self.s.pad;
        [top + line, right + line, bottom + line, left + line.max(strip)]
    }

    /// Where what is in it goes.
    pub fn inner(&self) -> Rect {
        self.rect.within(self.edges())
    }

    /// Without what surrounds it.
    fn clear(&self) -> (f32, f32) {
        let [top, right, bottom, left] = self.s.margin;
        (left + right, top + bottom)
    }

    fn fills(&self, across: Place) -> bool {
        matches!(self.s.own.unwrap_or(across), Place::Fill | Place::Centre)
    }

    /// How large it is in this much room, or when it has to be that wide.
    pub fn measure(&mut self, letters: &mut Letters, room: f32, exact: bool) -> (f32, f32) {
        let room = room.max(0.0);
        if let Some((.., size)) = self.known.iter().flatten().find(|k| k.0 == room.to_bits() && k.1 == exact) {
            return *size;
        }
        let [top, right, bottom, left] = self.edges();
        let fixed = self.s.w.or(exact.then_some(room)).map(|w| w.clamp(self.s.least.0, self.s.most.0.max(self.s.least.0)));
        let most = fixed.unwrap_or(room.min(self.s.most.0));
        let (w, h) = self.content(letters, (most - left - right).max(0.0), fixed.is_some());
        let w = fixed.unwrap_or((w + left + right).clamp(self.s.least.0, self.s.most.0.max(self.s.least.0)));
        let h = self.s.h.unwrap_or(h + top + bottom).clamp(self.s.least.1, self.s.most.1.max(self.s.least.1));
        self.known = [Some((room.to_bits(), exact, (w, h))), self.known[0]];
        (w, h)
    }

    fn content(&mut self, letters: &mut Letters, room: f32, exact: bool) -> (f32, f32) {
        match &self.what {
            What::Text(words) => {
                let whole = letters.shape(&words.text, words.font, None, words.wrap, words.side, &words.marks);
                let w = if exact { room } else { whole.w.min(room) };
                if words.wrap == Wrap::Cut || whole.w <= room + 0.01 {
                    return (w, whole.h);
                }
                (w, letters.shape(&words.text, words.font, Some(room), words.wrap, words.side, &words.marks).h)
            }
            What::Field(field) => (room, field.font.line),
            What::Box if !self.s.grid.is_empty() => {
                let columns = self.columns(letters, room);
                let rows = self.rows(letters, &columns);
                let gaps = self.s.gap.0 * rows.len().saturating_sub(1) as f32;
                (room, rows.iter().sum::<f32>() + gaps)
            }
            What::Box => match self.s.flow {
                Flow::Down => {
                    let (mut w, mut h, mut n) = (0.0f32, 0.0, 0);
                    let across = self.s.across;
                    for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
                        let (mx, my) = kid.clear();
                        let size = kid.measure(letters, room - mx, exact && kid.fills(across));
                        w = w.max(size.0 + mx);
                        h += size.1 + my;
                        n += 1;
                    }
                    (w, h + self.s.gap.0 * (n as f32 - 1.0).max(0.0))
                }
                Flow::Across if self.s.wraps => {
                    let lines = self.lines(letters, room);
                    let h: f32 = lines.iter().map(|l| l.2).sum();
                    let w = lines.iter().map(|l| l.1).fold(0.0, f32::max);
                    (w, h + self.s.gap.0 * lines.len().saturating_sub(1) as f32)
                }
                Flow::Across => {
                    let widths = self.widths(letters, room, exact);
                    let mut h = 0.0f32;
                    for (kid, w) in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()).zip(&widths) {
                        let (mx, my) = kid.clear();
                        h = h.max(kid.measure(letters, w - mx, true).1 + my);
                    }
                    (widths.iter().sum::<f32>() + self.s.gap.1 * widths.len().saturating_sub(1) as f32, h)
                }
                Flow::Layers => {
                    let (mut w, mut h) = (0.0f32, 0.0f32);
                    let across = self.s.across;
                    for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
                        let (mx, my) = kid.clear();
                        let size = kid.measure(letters, room - mx, exact && kid.fills(across));
                        (w, h) = (w.max(size.0 + mx), h.max(size.1 + my));
                    }
                    (w, h)
                }
            },
            _ => (0.0, 0.0),
        }
    }

    /// How wide everything in a line is, with what surrounds it.
    fn widths(&mut self, letters: &mut Letters, room: f32, exact: bool) -> Vec<f32> {
        let mut parts = vec![];
        for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
            let mx = kid.clear().0;
            let [_, right, _, left] = kid.edges();
            parts.push(if exact && kid.s.grows > 0.0 && kid.s.w.is_none() {
                Part { base: mx + left + right, least: mx + kid.s.least.0, grows: kid.s.grows, shrinks: true }
            } else {
                Part { base: kid.measure(letters, room - mx, false).0 + mx, least: 0.0, grows: 0.0, shrinks: kid.s.shrinks }
            });
        }
        share(room - self.s.gap.1 * parts.len().saturating_sub(1) as f32, &parts)
    }

    /// What goes in each line: how many, how wide and how high that is.
    fn lines(&mut self, letters: &mut Letters, room: f32) -> Vec<(usize, f32, f32)> {
        let gap = self.s.gap.1;
        let mut lines: Vec<(usize, f32, f32)> = vec![];
        for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
            let (mx, my) = kid.clear();
            let (w, h) = kid.measure(letters, room - mx, false);
            let (w, h) = (w + mx, h + my);
            match lines.last_mut() {
                Some(line) if line.1 + gap + w <= room + 0.01 => *line = (line.0 + 1, line.1 + gap + w, line.2.max(h)),
                _ => lines.push((1, w, h)),
            }
        }
        lines
    }

    fn columns(&mut self, letters: &mut Letters, room: f32) -> Vec<f32> {
        let gap = self.s.gap.1;
        if let [Track::Many(least)] = self.s.grid[..] {
            let n = ((room + gap) / (least + gap)).floor().max(1.0);
            return vec![(room - gap * (n - 1.0)) / n; n as usize];
        }
        let tracks = self.s.grid.clone();
        let mut fits = vec![0.0f32; tracks.len()];
        let mut at = 0;
        for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
            let spans = if kid.s.spans == 0 { tracks.len() } else { kid.s.spans };
            if at % tracks.len() + spans > tracks.len() {
                at = at.next_multiple_of(tracks.len());
            }
            let column = at % tracks.len();
            if spans == 1 && tracks[column] == Track::Fit {
                fits[column] = fits[column].max(kid.measure(letters, room, false).0 + kid.clear().0);
            }
            at += spans;
        }
        let parts: Vec<_> = tracks
            .iter()
            .zip(fits)
            .map(|(track, fit)| match track {
                Track::Px(w) => Part { base: *w, least: 0.0, grows: 0.0, shrinks: false },
                Track::Share(part) => Part { base: 0.0, least: 0.0, grows: *part, shrinks: true },
                _ => Part { base: fit, least: 0.0, grows: 0.0, shrinks: false },
            })
            .collect();
        share(room - gap * (tracks.len() - 1) as f32, &parts)
    }

    /// Goes through the cells of a grid: which row and column each is in, and
    /// how wide it is.
    fn cells(&self, columns: &[f32]) -> Vec<(usize, usize, f32)> {
        let mut at = 0;
        let mut cells = vec![];
        for kid in self.kids.iter().filter(|k| k.s.pinned.is_none()) {
            let spans = if kid.s.spans == 0 { columns.len() } else { kid.s.spans.min(columns.len()) };
            if at % columns.len() + spans > columns.len() {
                at = at.next_multiple_of(columns.len());
            }
            let column = at % columns.len();
            let w = columns[column..column + spans].iter().sum::<f32>() + self.s.gap.1 * (spans - 1) as f32;
            cells.push((at / columns.len(), column, w));
            at += spans;
        }
        cells
    }

    /// How high each row of a grid is.
    fn rows(&mut self, letters: &mut Letters, columns: &[f32]) -> Vec<f32> {
        let cells = self.cells(columns);
        let mut rows = vec![0.0f32; cells.last().map_or(0, |c| c.0 + 1)];
        for (kid, (row, _, w)) in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()).zip(cells) {
            let (mx, my) = kid.clear();
            rows[row] = rows[row].max(kid.measure(letters, w - mx, true).1 + my);
        }
        rows
    }

    /// Puts it here, and everything in it in its place.
    pub fn arrange(&mut self, letters: &mut Letters, rect: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        self.rect = rect;
        if self.kids.is_empty() && !self.s.scrolls {
            return;
        }
        let mut inner = rect.within(self.edges());
        if self.s.scrolls {
            let line = if self.s.border.is_some() { self.s.border_width * 2.0 } else { 0.0 };
            let view = rect.h - line;
            let keep = self.s.pad[0] + self.s.pad[2];
            let mut all = self.content(letters, inner.w, true).1 + keep;
            if all > view + 0.5 {
                inner.w = (inner.w - BAR).max(0.0);
                all = self.content(letters, inner.w, true).1 + keep;
            }
            let scroll = scrolls.entry(self.id).or_default();
            scroll.measured(view, all);
            inner.y -= scroll.at();
            inner.h = inner.h.max(all - keep);
        }
        if !self.s.grid.is_empty() {
            self.arrange_grid(letters, inner, scrolls);
        } else {
            match self.s.flow {
                Flow::Down => self.arrange_down(letters, inner, scrolls),
                Flow::Across if self.s.wraps => self.arrange_lines(letters, inner, scrolls),
                Flow::Across => self.arrange_across(letters, inner, scrolls),
                Flow::Layers => self.arrange_layers(letters, inner, scrolls),
            }
        }
        self.arrange_pinned(letters, scrolls);
    }

    fn arrange_down(&mut self, letters: &mut Letters, inner: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        let across = self.s.across;
        let (mut wide, mut parts) = (vec![], vec![]);
        for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
            let (mx, my) = kid.clear();
            let fills = kid.fills(across);
            let (w, h) = kid.measure(letters, inner.w - mx, fills);
            let grows = if kid.s.h.is_none() && !self.s.scrolls { kid.s.grows } else { 0.0 };
            let [top, _, bottom, _] = kid.edges();
            let (base, least) = if grows > 0.0 { (my + top + bottom, my + kid.s.least.1) } else { (h + my, 0.0) };
            wide.push(w);
            parts.push(Part { base, least, grows, shrinks: kid.s.shrinks });
        }
        let gap = self.s.gap.0;
        let gaps = gap * parts.len().saturating_sub(1) as f32;
        let heights = share(inner.h - gaps, &parts);
        let left = inner.h - gaps - heights.iter().sum::<f32>();
        let (first, more) = spread(left, self.s.along, heights.len());
        let mut y = inner.y + first;
        for ((kid, h), w) in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()).zip(heights).zip(wide) {
            let [top, right, bottom, before] = kid.s.margin;
            let free = inner.w - before - right - w;
            let x = match kid.s.own.unwrap_or(across) {
                Place::Middle | Place::Centre => free / 2.0,
                Place::End => free,
                _ => 0.0,
            };
            kid.arrange(letters, Rect::new(inner.x + before + x, y + top, w, (h - top - bottom).max(0.0)), scrolls);
            y += h + gap + more;
        }
    }

    /// Puts one thing of a line in its place.
    fn lay(kid: &mut El, letters: &mut Letters, (x, y): (f32, f32), (w, line): (f32, f32), across: Place, scrolls: &mut HashMap<Id, Scroll>) {
        let [top, right, bottom, left] = kid.s.margin;
        let w = (w - left - right).max(0.0);
        let own = kid.s.own.unwrap_or(across);
        let (_, natural) = kid.measure(letters, w, true);
        let h = if own == Place::Fill && kid.s.h.is_none() { (line - top - bottom).min(kid.s.most.1).max(kid.s.least.1) } else { natural };
        let free = line - top - bottom - h;
        let down = match own {
            Place::Middle => free / 2.0,
            Place::End => free,
            _ => 0.0,
        };
        kid.arrange(letters, Rect::new(x + left, y + top + down, w, h), scrolls);
    }

    fn arrange_across(&mut self, letters: &mut Letters, inner: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        let widths = if self.s.tail {
            // Everything keeps its size, and the end is what can be seen.
            self.kids.iter_mut().map(|k| k.measure(letters, f32::MAX / 4.0, false).0 + k.clear().0).collect()
        } else {
            self.widths(letters, inner.w, true)
        };
        let gap = self.s.gap.1;
        let used = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
        let (first, more) = if self.s.tail { ((inner.w - used).min(0.0), 0.0) } else { spread(inner.w - used, self.s.along, widths.len()) };
        let mut x = inner.x + first;
        let across = self.s.across;
        for (kid, w) in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()).zip(widths) {
            El::lay(kid, letters, (x, inner.y), (w, inner.h), across, scrolls);
            x += w + gap + more;
        }
    }

    fn arrange_lines(&mut self, letters: &mut Letters, inner: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        let lines = self.lines(letters, inner.w);
        let (across, along) = (self.s.across, self.s.along);
        let (rows, columns) = self.s.gap;
        let mut kids = self.kids.iter_mut().filter(|k| k.s.pinned.is_none());
        let mut y = inner.y;
        for (n, w, h) in lines {
            let mut x = inner.x + spread(inner.w - w, along, n).0;
            for kid in kids.by_ref().take(n) {
                let mx = kid.clear().0;
                let w = kid.measure(letters, inner.w - mx, false).0 + mx;
                El::lay(kid, letters, (x, y), (w, h), across, scrolls);
                x += w + columns;
            }
            y += h + rows;
        }
    }

    fn arrange_layers(&mut self, letters: &mut Letters, inner: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        let across = self.s.across;
        for kid in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()) {
            let (mx, my) = kid.clear();
            let own = kid.s.own.unwrap_or(across);
            let (w, h) = kid.measure(letters, inner.w - mx, own == Place::Fill);
            let h = if own == Place::Fill && kid.s.h.is_none() { (inner.h - my).min(kid.s.most.1) } else { h.min(inner.h - my) };
            let [top, _, _, left] = kid.s.margin;
            let (dx, dy) = match own {
                Place::Middle => ((inner.w - mx - w) / 2.0, (inner.h - my - h) / 2.0),
                Place::End => (inner.w - mx - w, inner.h - my - h),
                _ => (0.0, 0.0),
            };
            kid.arrange(letters, Rect::new(inner.x + left + dx, inner.y + top + dy, w, h), scrolls);
        }
    }

    fn arrange_grid(&mut self, letters: &mut Letters, inner: Rect, scrolls: &mut HashMap<Id, Scroll>) {
        let columns = self.columns(letters, inner.w);
        let mut rows = self.rows(letters, &columns);
        let (down, beside) = self.s.gap;
        // Rows share the room that is left. They can't do with less, except
        // when there is only one, which then scrolls inside.
        let left = inner.h - rows.iter().sum::<f32>() - down * rows.len().saturating_sub(1) as f32;
        let n = rows.len().max(1) as f32;
        if left > 0.0 || rows.len() == 1 {
            rows.iter_mut().for_each(|h| *h += left / n);
        }
        let across = self.s.across;
        let cells = self.cells(&columns);
        for (kid, (row, column, w)) in self.kids.iter_mut().filter(|k| k.s.pinned.is_none()).zip(cells) {
            let x = inner.x + columns[..column].iter().sum::<f32>() + beside * column as f32;
            let y = inner.y + rows[..row].iter().sum::<f32>() + down * row as f32;
            El::lay(kid, letters, (x, y), (w, rows[row]), across, scrolls);
        }
    }

    fn arrange_pinned(&mut self, letters: &mut Letters, scrolls: &mut HashMap<Id, Scroll>) {
        let line = if self.s.border.is_some() { self.s.border_width } else { 0.0 };
        let around = self.rect.inset(line);
        for kid in &mut self.kids {
            let Some([top, right, bottom, left]) = kid.s.pinned else { continue };
            let both = left.is_some() && right.is_some();
            let room = around.w - left.unwrap_or(0.0) - right.unwrap_or(0.0);
            let (w, h) = kid.measure(letters, room, both);
            let h = match (top, bottom) {
                (Some(top), Some(bottom)) if kid.s.h.is_none() => (around.h - top - bottom).max(0.0),
                _ => h,
            };
            let x = left.unwrap_or_else(|| around.w - right.unwrap_or(0.0) - w);
            let y = top.unwrap_or_else(|| around.h - bottom.unwrap_or(0.0) - h);
            kid.arrange(letters, Rect::new(around.x + x, around.y + y, w, h), scrolls);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::colour::Colour;
    use super::super::el::{blank, col, id, row, space, text};
    use super::super::text::Font;
    use super::*;

    fn place(mut el: El, w: f32, h: f32) -> El {
        let mut letters = Letters::new(1.0).unwrap();
        el.arrange(&mut letters, Rect::new(0.0, 0.0, w, h), &mut HashMap::new());
        el
    }

    #[test]
    fn a_line_shares_its_room() {
        let el = place(row((blank(50.0, 10.0), blank(0.0, 20.0).grow(), space(), blank(30.0, 10.0))).gap(10.0).across(Place::Middle), 310.0, 40.0);
        // The second has a width of its own, so only the space grows.
        assert_eq!(el.kids[0].rect, Rect::new(0.0, 15.0, 50.0, 10.0));
        assert_eq!(el.kids[3].rect, Rect::new(280.0, 15.0, 30.0, 10.0));
    }

    #[test]
    fn small_parts_keep_what_they_need() {
        let el = place(row([1.0, 98.0, 1.0].map(|part| col(()).grows(part).least(10.0, 0.0)).into_iter().collect::<Vec<_>>()), 100.0, 5.0);
        assert_eq!([0, 1, 2].map(|i| el.kids[i].rect.w), [10.0, 80.0, 10.0]);
    }

    #[test]
    fn a_column_gives_the_rest_to_what_grows() {
        let el = place(col((blank(50.0, 10.0), col(()).grow(), blank(20.0, 30.0).own(Place::End))).pad(5.0).gap(5.0), 110.0, 210.0);
        assert_eq!(el.kids[1].rect, Rect::new(5.0, 20.0, 100.0, 150.0));
        assert_eq!(el.kids[2].rect, Rect::new(85.0, 175.0, 20.0, 30.0));
    }

    #[test]
    fn grids_wrap_and_fill() {
        let cells = |n: usize| (0..n).map(|_| blank(0.0, 20.0).when(true, |mut e| { e.s.w = None; e })).collect::<Vec<_>>();
        let el = place(col(cells(5)).grid([Track::Many(100.0)]).gap(10.0), 350.0, 50.0);
        assert_eq!(el.kids[2].rect, Rect::new(240.0, 0.0, 110.0, 20.0));
        assert_eq!(el.kids[3].rect, Rect::new(0.0, 30.0, 110.0, 20.0));
        let el = place(col(cells(3)).grid([Track::Share(1.0), Track::Px(50.0)]), 200.0, 40.0);
        assert_eq!((el.kids[1].rect.x, el.kids[1].rect.w), (150.0, 50.0));
    }

    #[test]
    fn long_text_wraps_and_pushes_down_what_follows() {
        let font = Font::new(14.0, 21.0);
        let long = "A folder that holds a great many things nobody has looked at for years";
        let el = place(col((text(long, font, Colour::NONE), blank(10.0, 10.0))), 150.0, 500.0);
        assert!(el.kids[0].rect.h >= 63.0);
        assert_eq!(el.kids[1].rect.y, el.kids[0].rect.h);
        // Beside something of a fixed size it gets what is left.
        let el = place(row((text(long, font, Colour::NONE).cut().grow(), blank(40.0, 10.0))), 150.0, 21.0);
        assert_eq!((el.kids[0].rect.w, el.kids[0].rect.h), (110.0, 21.0));
    }

    #[test]
    fn a_long_list_scrolls_and_makes_room_for_its_bar() {
        let name = id("list");
        let mut scrolls = HashMap::new();
        let make = || col((0..10).map(|_| blank(0.0, 30.0).when(true, |mut e| { e.s.w = None; e })).collect::<Vec<_>>()).scrolls().id(name);
        let mut letters = Letters::new(1.0).unwrap();
        let mut el = make();
        el.arrange(&mut letters, Rect::new(0.0, 0.0, 100.0, 120.0), &mut scrolls);
        assert_eq!(el.kids[0].rect.w, 100.0 - BAR);
        scrolls.get_mut(&name).unwrap().jump(1e6);
        let mut el = make();
        el.arrange(&mut letters, Rect::new(0.0, 0.0, 100.0, 120.0), &mut scrolls);
        assert_eq!(el.kids[9].rect.bottom(), 120.0);
    }
}
