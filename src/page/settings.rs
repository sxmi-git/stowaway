//! Everything somebody can choose.

use super::Page;
use super::bits::*;
use super::map::{colour_of_type, squarify, tile};
use crate::app::Ask;
use crate::settings::{Colour as Wish, Finish, Inside, Look as Shows, Motion};
use crate::scan::sign_of;
use crate::startup::Start;
use crate::ui::colour::{Colour, DARK, GLASS_DARK, GLASS_LIGHT, LIGHT, Slate};
use crate::ui::el::{El, Parts, Place, Track, col, drawn, id, row, text};
use crate::ui::gfx::Gfx;
use crate::ui::shape::Rect;

/// What the small pictures of the map and of a list measure.
const SMALL_PICTURE: (f32, f32) = (250.0, 130.0);

impl Page {
    pub(super) fn settings_page(&mut self) -> El {
        let c = self.ui.c;
        let mut all = vec![text("Settings", H1, c.ink)];

        let stack = self.pile("explained", (190.0, 160.0), 78.0, vec![(c.keep, 17.0, None), (c.yours, 34.0, None), (c.yours, 14.0, None), (c.unknown, 7.0, None), (c.safe, 11.0, None)]);
        let now = matches!(self.settings.look, Shows::Tree) as usize;
        let looks = [
            self.look("look", (0, 2), now, "Explained", "What each thing is and whether it can go, beside the drive as a stack.", stack, |page| page.settings.look = Shows::Explained),
            self.look("look", (1, 2), now, "Folder tree and map", "Every folder with its size, and a block map underneath. Good if you know your way around.", small_map(), |page| {
                page.settings.look = Shows::Tree;
            }),
        ];
        all.push(part("How to show a scan", two(looks), c));

        let stack = self.pile("inside", (190.0, 160.0), 78.0, vec![(c.yours, 38.0, None), (c.yours, 21.0, None), (c.yours, 13.0, None), (c.yours, 7.0, None), (c.unknown, 6.0, None)]);
        let now = matches!(self.settings.inside, Inside::List) as usize;
        let looks = [
            self.look("inside", (0, 2), now, "Another stack", "It opens into a stack of its own, with a slab for each thing in it.", stack, |page| page.settings.inside = Inside::Stack),
            self.look("inside", (1, 2), now, "A list", "Everything in it from large to small, with a bar for how much of it each takes up.", small_list(c.ink, c.yours), |page| {
                page.settings.inside = Inside::List;
            }),
        ];
        all.push(part("When you press something in the list", two(looks), c));

        let now = match self.settings.colour {
            Wish::Windows => 0,
            Wish::Light => 1,
            Wish::Dark => 2,
        };
        let colours = [(here!("Same as Windows", "Same as macOS"), LIGHT.panel, DARK.panel, Wish::Windows), ("Light", LIGHT.panel, LIGHT.panel, Wish::Light), ("Dark", DARK.panel, DARK.panel, Wish::Dark)];
        let colours: Vec<El> = colours
            .into_iter()
            .enumerate()
            .map(|(n, (name, left, right, wish))| self.option("colour", (n, 3), Some(now), Some(swatch(left, right, c.soft)), name, move |page| page.keep(|s| s.colour = wish)))
            .collect();
        all.push(part("Colours", three(colours), c));

        let paints = self.paints_part();
        all.push(part("Colours of the stack", paints, c));

        let frosted = matches!(self.settings.finish, Finish::Frosted);
        let [slate, glass] = if c.dark { [DARK, GLASS_DARK] } else { [LIGHT, GLASS_LIGHT] }.map(|c| self.painted(c));
        let plain = frosted && !self.ui.is_see_through();
        let note = if plain {
            here!("See-through panels. What is behind the window only shows on Windows 11.", "See-through panels.")
        } else {
            "See-through, with what is behind the window blurred."
        };
        let looks = [
            self.look("finish", (0, 2), frosted as usize, "Slate", "Solid and plain.", small_window(slate), |page| page.dress_in(Finish::Slate)),
            self.look("finish", (1, 2), frosted as usize, "Frosted glass", note, small_window(glass), |page| page.dress_in(Finish::Frosted)),
        ];
        all.push(part("What it's made of", two(looks), c));

        let now = match self.settings.motion {
            Motion::Windows => 0,
            Motion::On => 1,
            Motion::Off => 2,
        };
        let motions = [(here!("Same as Windows", "Same as macOS"), Motion::Windows), ("On", Motion::On), ("Off", Motion::Off)];
        let motions = motions.into_iter().enumerate().map(|(n, (name, wish))| self.option("motion", (n, 3), Some(now), None, name, move |page| page.keep(|s| s.motion = wish))).collect();
        all.push(part("Animations", three(motions), c));

        // Windows keeps these, and they can be changed there as well.
        let started = self.startup;
        #[cfg(windows)]
        let starts = [("Don't open", Start::Nothing), ("Wait beside the clock", Start::Clock), ("Open the window", Start::Window)];
        #[cfg(target_os = "macos")]
        let starts = [("Don't open", Start::Nothing), ("Open the window", Start::Window)];
        let now = started.and_then(|(start, _)| starts.iter().position(|s| s.1 == start));
        let many = starts.len();
        let starts = starts
            .into_iter()
            .enumerate()
            .map(|(n, (name, start))| self.option("start", (n, many), now, None, name, move |page| page.ask(Ask::Startup { start: Some(start), menu: None })))
            .collect();
        #[cfg(windows)]
        let beside = started.is_some_and(|(start, _)| start == Start::Clock).then(|| {
            let full = self.settings.full;
            let tick = self.tick("full", full, "Tell me when a drive is almost full", |page, on| page.keep(|s| s.full = on));
            let note = p("Only an icon, which opens Stowaway when you press it. It never scans by itself.", c.ink);
            wide(col((note, tick)), None, &c).above(16.0)
        });
        #[cfg(target_os = "macos")]
        let beside = p("Drop a folder on Stowaway in the Dock to look through only that.", c.soft).above(16.0);
        all.push(part(here!("When Windows starts", "When you log in"), (three(starts), beside), c));

        let first = self.settings.first;
        let mut opens = vec![(None, "Let me choose".to_string())];
        for d in self.drives.iter().flatten() {
            let sign = sign_of(d);
            if sign.is_some() && (d.fixed || sign == first) {
                let name = if d.label.is_empty() { d.letter.clone() } else { d.name() };
                opens.push((sign, format!("Scan {name}")));
            }
        }
        let many = opens.len();
        let now = opens.iter().position(|o| o.0 == first);
        let opens = opens.into_iter().enumerate().map(|(n, (letter, name))| self.option("first", (n, many), now, None, &name, move |page| page.keep(|s| s.first = letter))).collect();
        all.push(part("When Stowaway opens", three(opens), c));

        if cfg!(windows) {
            all.extend(self.windows_settings(started.is_some_and(|s| s.1)));
        }

        let news = self.news_panel(true);
        all.push(part("Updates", news, c).id(id("updates")));

        let always = self.settings.admin;
        let tick = cfg!(windows).then(|| {
            self.tick("admin", always, "Always scan as administrator (Windows asks once each time you open Stowaway)", |page, on| page.keep(|s| s.admin = on))
        });
        let note = here!(
            "Counts the folders Windows keeps private too, and makes a first scan quicker. Only the part of Stowaway that reads drives gets these rights.",
            "Counts the folders macOS keeps private too, such as Mail and Messages. You switch Stowaway on in System Settings, and after that it has to be opened again."
        );
        let button = self.admin_button();
        all.push(part(here!("Administrator", "Full Disk Access"), wide(col((p(note, c.ink), tick)), Some(button), &c), c));
        all.push(text("No ads and no tracking. Looking for updates is the only thing Stowaway uses the internet for.", LINE, c.soft).pad(14.0));
        self.sheet(all)
    }

    /// What there is only on Windows: the menu of File Explorer, and drives that
    /// are remembered.
    fn windows_settings(&mut self, menu: bool) -> [El; 2] {
        let c = self.ui.c;
        let tick = self.tick("menu", menu, "Add Stowaway to the right-click menu", |page, on| page.ask(Ask::Startup { start: None, menu: Some(on) }));
        let note = p("Right-click a folder or drive to see what is in it. Windows 11 has this under Show more options.", c.ink);
        let explorer = part("File Explorer", wide(col((note, tick)), None, &c), c);

        let room = match self.room {
            None => String::new(),
            Some(0) => "Nothing is remembered yet.".into(),
            Some(bytes) => format!("Takes up {}, on this PC only.", size(bytes)),
        };
        let keep = self.settings.remember;
        let tick = self.tick("remember", keep, "Remember my drives", |page, on| page.keep(|s| s.remember = on));
        let note = p("Stowaway can remember the names and sizes on each drive. The next scan then only looks at what changed.", c.ink);
        [explorer, part("Scanning again", wide(col((note, tick, p(room, c.soft))), None, &c), c)]
    }

    /// Changes something and keeps it.
    pub(super) fn keep(&mut self, change: impl FnOnce(&mut crate::settings::Settings)) {
        change(&mut self.settings);
        self.save();
    }

    fn dress_in(&mut self, finish: Finish) {
        self.settings.finish = finish;
        self.dress();
    }

    fn look(&mut self, group: &'static str, (n, all): (usize, usize), now: usize, name: &str, note: &str, picture: El, act: impl Fn(&mut Page) + 'static) -> El {
        let c = self.ui.c;
        let picture = col(picture.own(Place::Middle)).h(170.0).along(Place::Middle).radius(7.0).back(c.ground).below(12.0);
        let kids = col((picture, text(name, BOLD, c.ink), p(note, c.soft))).pads(16.0, 18.0, 16.0, 18.0);
        self.choice(group, (n, all), Some(now), kids, move |page| {
            act(page);
            page.save();
        })
    }

    pub(super) fn option(&mut self, group: &'static str, place: (usize, usize), now: Option<usize>, picture: Option<El>, name: &str, act: impl Fn(&mut Page) + 'static) -> El {
        let c = self.ui.c;
        let kids = row((picture, p(name, c.ink).shrink())).gap(12.0).across(Place::Middle).pads(12.0, 16.0, 12.0, 16.0);
        self.choice(group, place, now, kids, act)
    }
}

fn part(name: &str, kids: impl Parts, c: crate::ui::colour::Slate) -> El {
    col((text(name, H2, c.ink).below(10.0), kids)).above(24.0)
}

fn two(looks: [El; 2]) -> El {
    col(Vec::from(looks)).grid([Track::Share(1.0), Track::Share(1.0)]).gap(16.0)
}

fn three(options: Vec<El>) -> El {
    col(options).grid(vec![Track::Share(1.0); 3]).gap(16.0)
}

/// Two colours beside each other, divided by a slanting line.
fn swatch(left: Colour, right: Colour, edge: Colour) -> El {
    drawn(38.0, 26.0, move |g: &mut Gfx, r: Rect| {
        g.fill(&r, 6.0, left);
        if left != right {
            g.layer(1.0, Some((&r, 6.0)));
            g.shape(&[(r.x + 22.5, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x + 15.5, r.bottom())], right);
            g.unlayer();
        }
        g.outline(&r, 6.0, 1.0, edge);
    })
}

/// A window made of this, with something behind it.
fn small_window(c: Slate) -> El {
    drawn(SMALL_PICTURE.0, SMALL_PICTURE.1, move |g: &mut Gfx, r: Rect| {
        g.layer(1.0, Some((&r, 7.0)));
        g.fill(&r, 0.0, c.hues[0].mix(c.ground, 0.45));
        g.oval((r.x + 196.0, r.y + 34.0), (84.0, 58.0), 0.4, c.hues[3].mix(c.ground, 0.3));
        g.oval((r.x + 62.0, r.y + 118.0), (92.0, 48.0), 0.2, c.hues[5].mix(c.ground, 0.3));
        let window = Rect::new(r.x + 24.0, r.y + 14.0, 202.0, 116.0);
        g.fill(&window, 7.0, if c.glass { c.ground.a(0.45) } else { c.ground });
        g.outline(&window, 7.0, 1.0, c.edge);
        let pane = |g: &mut Gfx, x: f32, y: f32, w: f32, h: f32| {
            let pane = Rect::new(window.x + x, window.y + y, w, h);
            g.fill(&pane, 5.0, c.panel);
            g.outline(&pane, 5.0, 1.0, c.edge);
        };
        pane(g, 8.0, 8.0, 26.0, 116.0);
        pane(g, 42.0, 30.0, 152.0, 94.0);
        let mut line = |x: f32, y: f32, w: f32, c: Colour| g.fill(&Rect::new(window.x + x, window.y + y, w, 5.0), 2.5, c);
        line(42.0, 14.0, 76.0, c.ink.a(0.8));
        for (i, (wide, kind)) in [(74.0, c.yours), (56.0, c.safe), (88.0, c.keep)].into_iter().enumerate() {
            let y = 42.0 + i as f32 * 24.0;
            line(52.0, y, 9.0, kind);
            line(68.0, y, wide, c.ink.a(0.55));
            line(16.0, 20.0 + i as f32 * 20.0, 10.0, c.ink.a(0.4));
        }
        g.unlayer();
    })
}

fn small_map() -> El {
    const TYPES: [&str; 12] = ["pak", "mp4", "dll", "zip", "jpg", "wav", "exe", "bin", "pak", "mp4", "cab", "dll"];
    const SIZES: [f64; 12] = [34.0, 22.0, 17.0, 13.0, 11.0, 9.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0];
    drawn(SMALL_PICTURE.0, SMALL_PICTURE.1, |g: &mut Gfx, r: Rect| {
        for (r, kind) in squarify(&SIZES, r).into_iter().zip(TYPES) {
            tile(g, None, ("", 0), r, colour_of_type(kind), 0.0);
        }
    })
}

fn small_list(ink: Colour, kind: Colour) -> El {
    drawn(SMALL_PICTURE.0, SMALL_PICTURE.1, move |g: &mut Gfx, r: Rect| {
        let mut line = |x: f32, y: f32, w: f32, h: f32, c: Colour| g.fill(&Rect::new(r.x + x, r.y + y, w, h), h / 2.0, c);
        for (i, (name, share)) in [(92.0, 1.0), (70.0, 0.55), (104.0, 0.34), (58.0, 0.2)].into_iter().enumerate() {
            let y = 10.0 + i as f32 * 31.0;
            line(0.0, y, name, 6.0, ink.a(0.55));
            line(218.0, y, 32.0, 6.0, ink.a(0.4));
            line(0.0, y + 13.0, 250.0, 5.0, ink.a(0.1));
            line(0.0, y + 13.0, 250.0 * share, 5.0, kind);
        }
    })
}
