//! The colours of the stack: a few sets to choose from, and a wheel to make one
//! of your own.

use super::bits::*;
use super::stack::colour_of;
use super::storage::verdict;
use super::Page;
use crate::explain::Verdict;
use crate::settings::Paint;
use crate::ui::colour::{Colour, Slate};
use crate::ui::el::{Canvas, El, Now, Place, Track, blank, canvas, col, drawn, id, row, text};
use crate::ui::gfx::{Gfx, Picture};
use crate::ui::shape::{Point, Rect};
use crate::ui::text::Letters;
use crate::ui::{Key, Pointer};
use std::cell::RefCell;
use std::f32::consts::TAU;
use std::rc::Rc;

/// What the colours are for, in the order in which they are kept.
const KINDS: [Verdict; 4] = [Verdict::Safe, Verdict::Yours, Verdict::Keep, Verdict::Unknown];

/// On light and on dark pages. Those of slate are where the other colours are.
fn set(of: Paint) -> Option<[[u32; 4]; 2]> {
    Some(match of {
        Paint::Slate | Paint::Own => return None,
        Paint::Vivid => [[0x2f9e63, 0xe0a526, 0xcf4b41, 0x4c7fc9], [0x45bf7f, 0xeeb83d, 0xe4645b, 0x6b9ae4]],
        Paint::Pastel => [[0x9fceb0, 0xeed59a, 0xe6a6a0, 0xaebfe0], [0xa9d6b9, 0xf0daa4, 0xeab0aa, 0xb7c6e6]],
        // Malachite, amber, garnet and lapis.
        Paint::Minerals => [[0x23785c, 0xc08429, 0x8c3348, 0x3c5796], [0x2f9473, 0xcf9237, 0xb0475e, 0x5272ba]],
        // For eyes that see red and green alike.
        Paint::Apart => [[0x2b6cb0, 0xf0cf4a, 0xb5401c, 0x9aa3ab], [0x4a90d9, 0xf3d659, 0xcf5a2c, 0xa9b2ba]],
    })
}

/// A colour as the wheel has it: which one from 0 to 1, going around, how strong
/// and how bright.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Mix {
    hue: f32,
    strong: f32,
    bright: f32,
}

impl Mix {
    fn of(n: u32) -> Mix {
        let Colour { r, g, b, .. } = Colour::hex(n);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let wide = most - least;
        let sixth = match most {
            _ if wide == 0.0 => 0.0,
            _ if most == r => (g - b) / wide,
            _ if most == g => (b - r) / wide + 2.0,
            _ => (r - g) / wide + 4.0,
        };
        Mix { hue: (sixth / 6.0).rem_euclid(1.0), strong: if most > 0.0 { wide / most } else { 0.0 }, bright: most }
    }

    fn colour(self) -> Colour {
        let part = |n: f32| {
            let k = (n + self.hue * 6.0).rem_euclid(6.0);
            self.bright * (1.0 - self.strong * k.min(4.0 - k).clamp(0.0, 1.0))
        };
        Colour { r: part(5.0), g: part(3.0), b: part(1.0), a: 1.0 }
    }

    fn hex(self) -> u32 {
        let Colour { r, g, b, .. } = self.colour();
        [r, g, b].into_iter().fold(0, |all, part| all << 8 | (part * 255.0).round() as u32)
    }

    /// Where it is on a wheel this large, from the middle.
    fn place(self, radius: f32) -> Point {
        let (y, x) = (self.hue * TAU).sin_cos();
        (x * self.strong * radius, -y * self.strong * radius)
    }

    /// The same brightness, at a place on the wheel. What is outside counts as
    /// being on the rim.
    fn at(self, (x, y): Point, radius: f32) -> Mix {
        let far = x.hypot(y) / radius;
        // In the very middle there is no way to go.
        let hue = if far > 0.0 { ((-y).atan2(x) / TAU).rem_euclid(1.0) } else { self.hue };
        Mix { hue, strong: far.min(1.0), ..self }
    }
}

/// What is being mixed.
#[derive(Default)]
pub struct Mixing {
    /// Which of the kinds.
    kind: usize,
    /// The colour it is for, and where that is on the wheel. Black and grey
    /// don't say which colour they were made from.
    last: Option<(u32, Mix)>,
    wheel: Rc<RefCell<Wheel>>,
    strip: Rc<RefCell<Strip>>,
}

const WHEEL: f32 = 184.0;
const STRIP: (f32, f32) = (184.0, 20.0);
/// How far the middle of the handle stays from the ends of the strip.
const ENDS: f32 = 10.0;

#[derive(Default)]
struct Wheel {
    mix: Mix,
    drawn: Option<Picture>,
}

/// The ring around a colour that was chosen.
fn handle(g: &mut Gfx, at: Point, c: Colour) {
    g.oval(at, (9.5, 9.5), 0.0, Colour::hex(0x0c1218).a(0.45));
    g.oval(at, (8.5, 8.5), 0.0, Colour::WHITE);
    g.oval(at, (6.0, 6.0), 0.0, c);
}

impl Canvas for Wheel {
    fn draw(&mut self, g: &mut Gfx, _: &mut Letters, r: Rect, _: Now, _: &Slate) -> bool {
        let (middle, radius) = (r.middle(), WHEEL / 2.0);
        if self.drawn.as_ref().is_none_or(|drawn| !drawn.lives(g)) {
            let thin = g.thin();
            self.drawn = g.dots(WHEEL, WHEEL, |x, y| {
                let at = (x - radius, y - radius);
                let all = ((radius - at.0.hypot(at.1)) / thin + 0.5).clamp(0.0, 1.0);
                Mix { bright: 1.0, ..Mix::default() }.at(at, radius).colour().a(all)
            });
        }
        if let Some(drawn) = &self.drawn {
            g.show(drawn, &r, 1.0);
        }
        // Less bright is the same as having black over it.
        g.oval(middle, (radius, radius), 0.0, Colour::hex(0).a(1.0 - self.mix.bright));
        let (x, y) = self.mix.place(radius);
        handle(g, (middle.0 + x, middle.1 + y), self.mix.colour());
        false
    }
}

/// From dark to bright.
#[derive(Default)]
struct Strip {
    mix: Mix,
    dark: Option<Picture>,
}

impl Canvas for Strip {
    fn draw(&mut self, g: &mut Gfx, _: &mut Letters, r: Rect, _: Now, c: &Slate) -> bool {
        let bar = r.inset(3.0);
        if self.dark.as_ref().is_none_or(|dark| !dark.lives(g)) {
            self.dark = g.dots(bar.w, bar.h, |x, _| Colour::hex(0).a(1.0 - ((x + 3.0 - ENDS) / (STRIP.0 - ENDS * 2.0)).clamp(0.0, 1.0)));
        }
        g.layer(1.0, Some((&bar, bar.h / 2.0)));
        g.fill(&bar, 0.0, Mix { bright: 1.0, ..self.mix }.colour());
        if let Some(dark) = &self.dark {
            g.show(dark, &bar, 1.0);
        }
        g.unlayer();
        g.outline(&bar, bar.h / 2.0, 1.0, c.edge);
        handle(g, (r.x + ENDS + self.mix.bright * (r.w - ENDS * 2.0), r.y + r.h / 2.0), self.mix.colour());
        false
    }
}

impl Page {
    /// The same page with the colours that somebody chose for the stack.
    pub(super) fn painted(&self, c: Slate) -> Slate {
        let own = || self.settings.own.map(|own| [own; 2]);
        let Some(sets) = set(self.settings.paint).or_else(|| own().filter(|_| self.settings.paint == Paint::Own)) else { return c };
        let [safe, yours, keep, unknown] = sets[c.dark as usize].map(|n| Colour::hex(n & 0xff_ffff));
        Slate { safe, yours, keep, unknown, ..c }
    }

    /// The four as they are now.
    fn paints(&self) -> [u32; 4] {
        KINDS.map(|kind| hex(colour_of(Some(kind), &self.ui.c)))
    }

    fn mix(&self) -> Mix {
        let now = self.paints()[self.mixing.kind];
        self.mixing.last.filter(|(of, _)| *of == now).map_or_else(|| Mix::of(now), |(_, mix)| mix)
    }

    /// Takes a new colour for the kind that is being mixed. While the pointer
    /// moves nothing is kept, and nothing fades.
    fn take(&mut self, mix: Mix, done: bool) {
        let mut own = self.paints();
        own[self.mixing.kind] = mix.hex();
        self.mixing.last = Some((mix.hex(), mix));
        (self.settings.paint, self.settings.own) = (Paint::Own, Some(own));
        self.ui.repaint(self.painted(self.ui.c));
        if done {
            self.save();
        }
    }

    /// The pointer is on the wheel, or on the strip below it.
    fn mix_here(&mut self, strip: bool, done: bool) {
        let (Some(at), Some(r)) = (self.ui.mouse(), self.ui.rect(id(if strip { "strip of light" } else { "wheel" }))) else { return };
        let mix = self.mix();
        let mix = if strip {
            Mix { bright: ((at.0 - r.x - ENDS) / (r.w - ENDS * 2.0)).clamp(0.0, 1.0), ..mix }
        } else {
            let middle = r.middle();
            mix.at((at.0 - middle.0, at.1 - middle.1), WHEEL / 2.0)
        };
        self.take(mix, done);
    }

    /// The part of the settings with all of that.
    pub(super) fn paints_part(&mut self) -> El {
        let c = self.ui.c;
        let sets = [
            ("Slate", Paint::Slate),
            ("Vivid", Paint::Vivid),
            ("Pastel", Paint::Pastel),
            ("Minerals", Paint::Minerals),
            ("Easy to tell apart", Paint::Apart),
            ("Your own", Paint::Own),
        ];
        let now = sets.iter().position(|(_, paint)| *paint == self.settings.paint);
        let slate = self.slate();
        let options = sets.into_iter().enumerate().map(|(n, (name, paint))| {
            let four = match set(paint) {
                Some(sets) => sets[c.dark as usize].map(Colour::hex),
                None if paint == Paint::Own => self.settings.own.unwrap_or_else(|| self.paints()).map(Colour::hex),
                None => KINDS.map(|kind| colour_of(Some(kind), &slate)),
            };
            self.option("paint", (n, 6), now, Some(four_of(four, c.soft)), name, move |page| {
                // It starts with the colours that were there before.
                if paint == Paint::Own && page.settings.own.is_none() {
                    page.settings.own = Some(page.paints());
                }
                page.keep(|s| s.paint = paint);
            })
        });
        let options = col(options.collect::<Vec<El>>()).grid(vec![Track::Share(1.0); 3]).gap(16.0);
        let own = (self.settings.paint == Paint::Own).then(|| self.mixer().above(16.0));
        col((options, own))
    }

    fn mixer(&mut self) -> El {
        let c = self.ui.c;
        let kind = self.mixing.kind;
        let kinds = KINDS.into_iter().enumerate().map(|(n, of)| {
            let spot = blank(22.0, 22.0).radius(6.0).back(colour_of(Some(of), &c)).border(c.soft.a(0.5));
            let kids = row((spot, p(verdict(of), c.ink).shrink())).gap(12.0).across(Place::Middle).pads(9.0, 14.0, 9.0, 12.0);
            self.choice("kind", (n, 4), Some(kind), kids, move |page| {
                page.mixing.kind = n;
                page.ui.stale();
            })
        });
        let kinds = col(kinds.collect::<Vec<El>>()).gap(10.0).w(200.0);

        let mix = self.mix();
        self.mixing.wheel.borrow_mut().mix = mix;
        self.mixing.strip.borrow_mut().mix = mix;
        let wheel = canvas(self.mixing.wheel.clone())
            .size(WHEEL, WHEEL)
            .id(id("wheel"))
            .radius(WHEEL / 2.0)
            .ring(3.0)
            .stops(true)
            .down(|page| page.mix_here(false, false))
            .pull(Pointer::Arrow, |page, _, done| page.mix_here(false, done))
            .keys(|page, key, mods| {
                let by = match key {
                    Key::Left => (-3.0, 0.0),
                    Key::Right => (3.0, 0.0),
                    Key::Up => (0.0, -3.0),
                    Key::Down => (0.0, 3.0),
                    _ => return false,
                };
                if !mods.ctrl && !mods.alt {
                    let mix = page.mix();
                    let at = mix.place(WHEEL / 2.0);
                    page.take(mix.at((at.0 + by.0, at.1 + by.1), WHEEL / 2.0), true);
                }
                true
            });
        let strip = canvas(self.mixing.strip.clone())
            .size(STRIP.0, STRIP.1)
            .id(id("strip of light"))
            .radius(STRIP.1 / 2.0)
            .ring(2.0)
            .stops(true)
            .tip("Darker or brighter")
            .down(|page| page.mix_here(true, false))
            .pull(Pointer::Arrow, |page, _, done| page.mix_here(true, done))
            .keys(|page, key, mods| {
                let by = match key {
                    Key::Left | Key::Down => -0.03,
                    Key::Right | Key::Up => 0.03,
                    _ => return false,
                };
                if !mods.ctrl && !mods.alt {
                    let mix = page.mix();
                    page.take(Mix { bright: (mix.bright + by).clamp(0.0, 1.0), ..mix }, true);
                }
                true
            });

        let slabs = vec![(c.yours, 46.0, Some(3)), (c.unknown, 28.0, Some(8)), (c.keep, 22.0, Some(5)), (c.safe, 15.0, Some(11))];
        let stack = self.pile("painted", (190.0, 206.0), 78.0, slabs);
        let over = self.button("as slate", Look::Plain, None, "Start over").press(|page| {
            page.settings.own = Some(KINDS.map(|kind| hex(colour_of(Some(kind), &page.slate()))));
            page.save();
        });
        let note = "Choose what a colour is for, then pick it on the wheel. The strip below makes it darker or brighter.";
        let left = col((kinds, over.own(Place::Start).above(16.0)));
        let middle = col((wheel, strip)).gap(14.0);
        let stack = col(stack.own(Place::Middle)).along(Place::Middle).grow();
        let all = row((left, middle, stack)).gap(24.0).above(16.0);
        let mut el = col((text(note, LINE, c.soft), all)).back(c.panel);
        el.s.pad = [16.0, 20.0, 20.0, 20.0];
        raise(el, &c)
    }
}

fn hex(c: Colour) -> u32 {
    [c.r, c.g, c.b].into_iter().fold(0, |all, part| all << 8 | (part * 255.0).round() as u32)
}

/// Four colours lying on each other.
fn four_of(four: [Colour; 4], edge: Colour) -> El {
    drawn(38.0, 28.0, move |g: &mut Gfx, r: Rect| {
        g.layer(1.0, Some((&r, 6.0)));
        for (i, c) in [four[1], four[3], four[2], four[0]].into_iter().enumerate() {
            g.fill(&Rect::new(r.x, r.y + i as f32 * 7.0, r.w, 7.0), 0.0, c);
        }
        g.unlayer();
        g.outline(&r, 6.0, 1.0, edge);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::demo::Stage;
    use crate::settings::{Colour as Wish, Finish, Look as Shows, Settings};
    use crate::ui::Mods;
    use crate::ui::colour::{DARK, GLASS_DARK, LIGHT};

    fn stage(settings: Settings, size: (f32, f32)) -> Stage {
        let mut s = Stage::new(settings, size, Some(1.0), 1_790_000_000);
        s.run(300.0);
        s.press("Settings");
        s.run(900.0);
        s
    }

    fn seek(s: &mut Stage, of: &str) {
        let (main, there) = (s.page.ui.rect(id("main")).unwrap(), s.page.ui.find_text(of).unwrap());
        let now = s.page.ui.scroll(id("main")).at();
        s.page.ui.scroll_to(id("main"), now + there.y - main.y - 90.0);
        s.run(900.0);
    }

    #[test]
    fn the_wheel_has_every_colour() {
        for n in [0x000000, 0xffffff, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0x74a388, 0xbba57a, 0xb27a6f, 0x8597a6, 0x010203, 0xfefdfc] {
            assert_eq!(Mix::of(n).hex(), n, "{n:06x}");
            let mix = Mix::of(n);
            let again = mix.at(mix.place(92.0), 92.0);
            assert_eq!(again.hex(), n, "{n:06x} from where it is on the wheel");
        }
        let red = Mix { hue: 0.0, strong: 1.0, bright: 1.0 };
        assert_eq!((red.at((0.0, -500.0), 92.0).strong, red.at((0.0, 0.0), 92.0).strong), (1.0, 0.0));
        let far = red.at((-46.0, 0.0), 92.0);
        assert!((far.hue - 0.5).abs() < 1e-4 && (far.strong - 0.5).abs() < 1e-4, "{far:?}");
    }

    #[test]
    fn a_set_colours_everything_about_the_stack() {
        let mut s = stage(Settings { colour: Wish::Light, ..Settings::default() }, (1200.0, 790.0));
        assert!(s.page.ui.c == LIGHT && !s.says("Start over"));
        seek(&mut s, "Vivid");
        for (name, paint) in [("Vivid", Paint::Vivid), ("Pastel", Paint::Pastel), ("Minerals", Paint::Minerals), ("Easy to tell apart", Paint::Apart)] {
            s.press(name);
            s.run(500.0);
            let c = s.page.ui.c;
            assert_eq!((s.page.settings.paint, s.page.paints()), (paint, set(paint).unwrap()[0]), "{name}");
            assert!(c.risk == LIGHT.risk && c.folder == LIGHT.folder && c.ink == LIGHT.ink && c.gone == LIGHT.gone, "{name} only changes the four");
        }
        s.page.keep(|s| (s.colour, s.finish) = (Wish::Dark, Finish::Frosted));
        assert_eq!(s.page.paints(), set(Paint::Apart).unwrap()[1]);
        assert!(s.page.ui.c.glass && s.page.ui.c.panel == GLASS_DARK.panel);
        s.press("Slate");
        s.page.keep(|s| (s.finish, s.paint) = (Finish::Slate, Paint::Slate));
        assert!(s.page.ui.c == DARK);
    }

    #[test]
    fn a_colour_can_be_picked_on_the_wheel() {
        let mut s = stage(Settings { colour: Wish::Light, paint: Paint::Vivid, ..Settings::default() }, (1200.0, 790.0));
        seek(&mut s, "Vivid");
        let vivid = set(Paint::Vivid).unwrap()[0];
        s.press("Your own");
        s.run(600.0);
        seek(&mut s, "Vivid");
        assert!(s.says("Start over") && s.page.settings.own == Some(vivid), "it starts with the colours that were there");

        // Full blue for what is to be left alone: a third of the way back.
        let words = |s: &Stage, of: &str| s.page.ui.find_text(of).unwrap().middle();
        s.press("Leave alone");
        let r = s.page.ui.rect(id("wheel")).unwrap();
        let strip = s.page.ui.rect(id("strip of light")).unwrap();
        s.press_at((strip.right() - 1.0, strip.y + 9.0), 1);
        let (x, y) = Mix { hue: 2.0 / 3.0, strong: 1.0, bright: 1.0 }.place(WHEEL / 2.0 + 2.0);
        let (from, to) = (r.middle(), (r.middle().0 + x, r.middle().1 + y));
        s.page.pointer_down(from, Mods::default(), 1);
        s.step(16.0);
        assert_eq!(s.page.paints()[2], 0xffffff, "at once, before it is let go");
        s.page.pointer_moves(Some(to));
        s.step(16.0);
        s.page.pointer_up(to);
        s.step(16.0);
        assert_eq!(s.page.settings.own, Some([vivid[0], vivid[1], 0x0000ff, vivid[3]]));
        assert_eq!(s.page.ui.c.keep, Colour::hex(0x0000ff));

        // Black, and back to the same blue.
        s.press_at((strip.x + 1.0, strip.y + 9.0), 1);
        assert_eq!(s.page.paints()[2], 0);
        s.press_at((strip.right() - 1.0, strip.y + 9.0), 1);
        assert_eq!(s.page.paints()[2], 0x0000ff, "black forgets nothing");

        // With the keyboard.
        assert!(s.key(Key::Left) && s.page.paints()[2] != 0x0000ff);
        assert!(s.key(Key::Right) && s.key(Key::Right) && s.page.paints()[2] == 0x0000ff);

        // Another kind, without touching that one.
        s.press_at(words(&s, "Your call"), 1);
        s.press_at(r.middle(), 1);
        let now = s.page.paints();
        assert!(now[2] == 0x0000ff && now[1] == 0xe0e0e0 && now[0] == vivid[0], "{now:06x?}");

        // Looking at a set keeps what was made.
        seek(&mut s, "Vivid");
        s.press("Pastel");
        s.run(500.0);
        assert!(!s.says("Start over") && s.page.settings.own == Some(now));
        s.press("Your own");
        s.run(500.0);
        assert_eq!(s.page.paints(), now);
        s.press("Start over");
        s.run(500.0);
        assert!(s.page.ui.c == LIGHT && s.page.settings.paint == Paint::Own);
    }

    /// STOWAWAY_PICTURES=folder cargo test pictures_of_the_paints -- --ignored
    #[test]
    #[ignore = "draws pictures"]
    fn pictures_of_the_paints() {
        let folder = std::path::PathBuf::from(std::env::var("STOWAWAY_PICTURES").expect("where to?"));
        let own = Some([0x3fb8a8, 0xf09a4a, 0xa64fb0, 0x5a78d6]);
        for (colour, name) in [(Wish::Light, "light"), (Wish::Dark, "dark")] {
            for finish in [Finish::Slate, Finish::Frosted] {
                let look = if matches!(finish, Finish::Slate) { "slate" } else { "glass" };
                for (size, wide) in [((1200.0, 790.0), "wide"), ((820.0, 700.0), "small")] {
                    let mut s = stage(Settings { colour, finish, own, paint: Paint::Own, ..Settings::default() }, size);
                    seek(&mut s, "Colours of the stack");
                    s.keep(&folder.join(format!("wheel-{look}-{name}-{wide}.png")));
                }
            }
            for paint in [Paint::Slate, Paint::Vivid, Paint::Pastel, Paint::Minerals, Paint::Apart, Paint::Own] {
                let mut s = Stage::new(Settings { colour, paint, own, look: Shows::Explained, ..Settings::default() }, (1200.0, 790.0), Some(1.0), 1_790_000_000);
                s.run(300.0);
                s.press(crate::page::demo::made_up::DRIVE);
                s.run(2800.0);
                s.keep(&folder.join(format!("paint-{name}-{paint:?}.png")));
            }
        }
    }
}
