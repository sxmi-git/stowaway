//! What every page is put together from: figures in words, buttons, panels and
//! choices.

use super::Page;
use super::icons::TICK;
use crate::scan::SEP;
use crate::ui::colour::{Colour, Slate};
use crate::ui::el::{El, Id, Parts, Place, col, drawn, icon, id, layers, row, text};
use crate::ui::gfx::Gfx;
use crate::ui::motion::{Curve, Play, QUICK, SOON};
use crate::ui::shape::Rect;
use crate::ui::text::{Font, Wrap};
use crate::ui::{Fresh, Key, clipboard};
use std::hash::Hash;

pub const BODY: Font = Font::new(14.0, 21.0);
pub const BOLD: Font = Font { weight: 600, ..BODY };
/// For what explains something else.
pub const SMALL: Font = Font::new(12.5, 18.75);
/// In lists with many lines.
pub const LINE: Font = Font::new(13.0, 19.5);
pub const H1: Font = Font { tight: 0.27, ..figure(27.0, 33.75) };
pub const H2: Font = figure(17.0, 23.0);

/// For headings and for sizes that stand by themselves.
pub const fn figure(size: f32, line: f32) -> Font {
    Font { size, weight: 600, display: true, line, tight: 0.0 }
}

/// What stands beside something that is gone and still shown.
pub const DELETED: &str = "Deleted";

/// The same sums as Windows: 1 GB is 1024 MB.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut n, mut unit) = (bytes as f64, 0);
    while n >= 1024.0 && unit < 4 {
        (n, unit) = (n / 1024.0, unit + 1);
    }
    let digits = if unit > 1 && n < 100.0 { 1 } else { 0 };
    // Rounded up it can be a whole one of the next.
    let up = if digits == 1 { (n * 10.0).round() / 10.0 } else { n.round() };
    if unit > 0 && up >= 1024.0 && unit < 4 {
        return format!("{:.1} {}", n / 1024.0, UNITS[unit + 1]);
    }
    format!("{n:.digits$} {}", UNITS[unit])
}

/// `402,118`
pub fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 file` or `12 files`.
pub fn count(n: u64, one: &str) -> String {
    format!("{} {one}{}", number(n), if n == 1 { "" } else { "s" })
}

/// How much of something this is, for people.
pub fn percent(part: u64, all: u64) -> String {
    let share = if all > 0 { part as f64 / all as f64 * 100.0 } else { 0.0 };
    if share < 10.0 { format!("{share:.1}%") } else { format!("{share:.0}%") }
}

/// `12 Mar 2025`, in the time of this computer.
pub fn day(time: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let known = Some(time).filter(|time| *time > 0).and_then(crate::system::day_of);
    known.map_or_else(String::new, |(day, month, year)| format!("{day} {} {year}", MONTHS[(month as usize).clamp(1, 12) - 1]))
}

/// The last part of a path.
pub fn name_of(path: &str) -> &str {
    path.rsplit(SEP).next().unwrap_or(path)
}

/// The folder that something is in.
pub fn around(path: &str) -> &str {
    path.rfind(SEP).map_or("", |at| &path[..at])
}

// ---- Text -------------------------------------------------------------------

pub fn p(words: impl Into<String>, c: Colour) -> El {
    text(words, BODY, c)
}

/// One line, which is cut off if there is no room for it.
pub fn one(words: impl Into<String>, font: Font, c: Colour) -> El {
    text(words, font, c).cut()
}

pub fn path(words: impl Into<String>, font: Font, c: Colour) -> El {
    text(words, font, c).wrap(Wrap::Anywhere)
}

// ---- Boxes ------------------------------------------------------------------

pub fn panel(kids: impl Parts, c: &Slate) -> El {
    raise(col(kids).back(c.panel), c)
}

/// Gives something the edge and the shadow of a panel.
pub fn raise(el: El, c: &Slate) -> El {
    let (down, blur) = if c.dark { (8.0, 22.0) } else { (6.0, 18.0) };
    el.border(c.edge).lip(c.lip).radius(10.0).shadow(1.0, 2.0, c.shade[0]).shadow(down, blur, c.shade[1])
}

/// A panel with something on the left and something to press on the right.
pub fn wide(left: El, right: Option<El>, c: &Slate) -> El {
    let mut all = row((left.shrink(), right)).gap(20.0).across(Place::Middle).along(Place::Apart);
    all.s.pad = [16.0, 20.0, 16.0, 20.0];
    raise(all.back(c.panel), c)
}

/// Buttons beside each other, as many as fit.
pub fn buttons(all: Vec<El>) -> El {
    row(all).wraps().gaps(8.0, 10.0).above(16.0).across(Place::Middle)
}

/// A strip that shows how much of something there is, from 0 to 1.
pub fn bar(high: f32, part: f32, back: Colour, c: Colour) -> El {
    let mut el = drawn(0.0, high, move |g: &mut Gfx, r: Rect| {
        g.fill(&r, high / 2.0, back);
        let long = (r.w * part.clamp(0.0, 1.0)).max(if part > 0.0 { 2.0 } else { 0.0 });
        g.fill(&Rect::new(r.x, r.y, long, r.h), (high / 2.0).min(long / 2.0), c);
    });
    el.s.w = None;
    el
}

/// Puts paths on the clipboard, each on a line of its own. Says whether that
/// worked.
pub fn copy_paths(paths: &[String]) -> bool {
    clipboard::copy(&paths.join(here!("\r\n", "\n")))
}

/// What the button for that says.
pub fn copied(done: Option<bool>, several: bool) -> &'static str {
    match done {
        Some(true) => "Copied",
        Some(false) => "Couldn't copy",
        None if several => "Copy paths",
        None => "Copy path",
    }
}

/// A line that shows where the keyboard is, inside something.
pub fn ring(c: &Slate, radius: f32) -> El {
    col(()).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).border(c.press).border_width(2.0).radius(radius)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Plain,
    /// The one that is meant to be pressed.
    Main,
    /// Something that can't be undone.
    Risk,
}

impl Page {
    pub fn button(&mut self, of: impl Hash, look: Look, picture: Option<&'static str>, words: impl Into<String>) -> El {
        let of = id(("button", of));
        let c = self.ui.c;
        let over = self.ui.over(of);
        let (back, edge, ink, font) = match look {
            Look::Plain => (c.raised, c.edge.mix(c.soft, over), c.ink, BODY),
            Look::Risk => (c.raised.mix(c.keep, 0.26 * over), c.edge.mix(c.keep, 0.7).mix(c.soft, over), c.ink, BODY),
            Look::Main => (c.press.shade(1.0 + 0.1 * over), c.press.shade(1.0 + 0.1 * over), c.press_ink, BOLD),
        };
        // Buttons stand out on light glass only if they are lighter than it.
        let back = match look {
            Look::Plain if c.glass && !c.dark => Colour::WHITE.a(0.72 + 0.2 * over),
            Look::Risk if c.glass && !c.dark => Colour::WHITE.a(0.72).mix(c.keep, 0.26 * over),
            _ => back,
        };
        let down = if self.ui.held(of) { 1.0 } else { 0.0 };
        row((picture.map(|path| icon(path, 17.0, ink)), text(words, font, ink).wrap(Wrap::Cut)))
            .id(of)
            .gap(8.0)
            .pads(7.0, 14.0, 7.0, 14.0)
            .margins(down, 0.0, -down, 0.0)
            .across(Place::Middle)
            .back(back)
            .border(edge)
            .when(look != Look::Main && over < 1.0, |el| el.lip(c.lip.mix(c.soft, over)))
            .radius(7.0)
            .when(!c.glass, |el| el.shadow(1.0, 2.0, Colour::hex(0).a(0.1)))
    }

    /// Only words, underlined while the pointer is on them.
    pub fn quiet(&mut self, of: impl Hash, words: impl Into<String>) -> El {
        let of = id(("quiet", of));
        let c = self.ui.c;
        let on = self.ui.on(of);
        text(words, BODY, if on { c.ink } else { c.soft }).wrap(Wrap::Cut).underlined(on).id(of)
    }

    /// The small round-cornered button with only a picture.
    pub fn small(&mut self, of: impl Hash, path: &'static str, (w, h, size): (f32, f32, f32), c: Colour, over: Colour) -> El {
        let of = id(("small", of));
        let on = self.ui.over(of);
        layers(icon(path, size, c).own(Place::Middle)).size(w, h).radius(5.0).back(over.a(on)).id(of)
    }

    /// Something that is on or off.
    pub fn tick(&mut self, of: impl Hash, on: bool, words: &str, act: impl Fn(&mut Page, bool) + 'static) -> El {
        let of = id(("tick", of));
        let c = self.ui.c;
        let over = self.ui.over(of);
        let full = self.ui.ease(id((of, "full")), on as u8 as f32, QUICK, Curve::Ease);
        let line = c.soft.mix(c.ink, 0.5 * over).mix(c.press, full);
        let square = layers(icon(TICK, 14.0, c.press_ink.a(full)).own(Place::Middle))
            .size(16.0, 16.0)
            .radius(3.5)
            .border(line)
            .back(c.raised.mix(c.press, full));
        row((square, p(words, c.ink).shrink())).id(of).gap(9.0).above(12.0).across(Place::Middle).own(Place::Start).radius(3.0).press(move |page| act(page, !on))
    }

    /// One of several things to choose between. The arrow keys go from one to
    /// the next.
    pub fn choice(&mut self, group: &'static str, (n, all): (usize, usize), chosen: Option<usize>, kids: El, act: impl Fn(&mut Page) + 'static) -> El {
        let of = id(("choice", group, n));
        let c = self.ui.c;
        let over = self.ui.over(of);
        let on = self.ui.ease(id((of, "on")), (chosen == Some(n)) as u8 as f32, QUICK, Curve::Ease);
        let around = col(()).pin(Some(-2.0), Some(-2.0), Some(-2.0), Some(-2.0)).border(c.press.a(on)).radius(11.0);
        let mut el = raise(kids.back(c.panel.mix(c.raised, over)), &c).border(c.edge.mix(c.press, on)).id(of).ring(3.0);
        if on > 0.0 {
            el.s.lip = None;
            el.kids.push(around);
        }
        el.press(act)
            .stops(chosen.unwrap_or(0) == n)
            .keys(move |page, key, _| {
                let next = match key {
                    Key::Right | Key::Down => (n + 1) % all,
                    Key::Left | Key::Up => (n + all - 1) % all,
                    _ => return false,
                };
                page.ui.focus_seen(id(("choice", group, next)));
                page.press(id(("choice", group, next)));
                true
            })
    }

    /// A figure that goes to a new one instead of jumping there.
    pub fn rolling(&mut self, of: impl Hash, goal: u64, time: f32) -> u64 {
        let now = self.ui.ease(id(("rolling", of)), goal as f32, time, Curve::Rest);
        if now == goal as f32 { goal } else { now as u64 }
    }

    /// Lets something grow to its new height, once it is known what is in it.
    pub fn grown(&mut self, of: Id, mut el: El, w: f32, most: f32) -> El {
        el = el.w(w).most(w, most);
        let (_, natural) = el.measure(&mut self.ui.letters, w, true);
        let high = self.ui.ease(of, natural, SOON, Curve::Rest);
        el.known = [None; 2];
        if high == natural { el } else { el.h(high) }
    }

    /// Says something above the page, or takes back what was said.
    pub fn say(&mut self, words: impl Into<String>) {
        let words = words.into();
        if self.message == words {
            return;
        }
        self.message = words;
        // The page makes room for it, or moves back up.
        self.ui.glide(id("right"), Fresh::Leave);
        if !self.message.is_empty() {
            self.ui.play(id("message"), Play::appear().wait(QUICK));
        }
        self.ui.stale();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_in_windows() {
        for (bytes, words) in [
            (0, "0 bytes"),
            (1023, "1023 bytes"),
            (1024, "1 KB"),
            (1_500_000, "1.4 MB"),
            (100 << 20, "100 MB"),
            ((1 << 30) - 1, "1.0 GB"),
            (331 << 30, "331 GB"),
            (1863 << 30, "1.8 TB"),
        ] {
            assert_eq!(size(bytes), words);
        }
        assert_eq!((number(7), number(1234), number(1234567)), ("7".into(), "1,234".into(), "1,234,567".into()));
        assert_eq!((count(1, "file"), count(2000, "file")), ("1 file".into(), "2,000 files".into()));
        // The middle of a day is the same one almost everywhere.
        assert_eq!((day(1_741_780_800), day(0)), ("12 Mar 2025".into(), String::new()));
        assert_eq!((percent(1, 30), percent(1, 2), percent(1, 0)), ("3.3%".into(), "50%".into(), "0.0%".into()));
    }
}
