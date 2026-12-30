//! Goes through every page with the made-up PC, the way somebody would.

use super::demo::Stage;
use super::*;
use super::bits::figure;
use super::slate::Cut;
use crate::settings::{Colour, Inside};
use crate::ui::colour::{Colour as Paint, DARK, LIGHT, Slate};
use crate::ui::gfx::Gfx;
use crate::ui::shape::{Point, Rect};
use crate::ui::text::{Font, Letters, Side, Wrap};
use std::path::{Path, PathBuf};

/// Tests don't depend on the day.
const TODAY: u64 = 1_790_000_000;

fn folder() -> PathBuf {
    PathBuf::from(std::env::var("STOWAWAY_PICTURES").expect("where to?"))
}

fn word(colour: Colour) -> &'static str {
    if matches!(colour, Colour::Dark) { "dark" } else { "light" }
}

fn stage() -> Stage {
    let mut stage = Stage::new(Settings::default(), (1200.0, 790.0), None, TODAY);
    stage.run(100.0);
    stage
}

fn scanned() -> Stage {
    let mut stage = stage();
    stage.press("Windows (C:)");
    stage.run(2500.0);
    stage
}

fn go(stage: &mut Stage, name: &str) {
    stage.press(name);
    stage.run(600.0);
}

#[test]
fn a_drive_is_scanned_and_explained() {
    let mut s = stage();
    assert!(s.says("Windows (C:)") && s.says("Archive (D:)"));
    s.press("Windows (C:)");
    s.run(500.0);
    assert!(s.page.scan.is_some());
    s.run(2000.0);
    for name in ["Baldur's Gate 3", "Xbox games", "Videos"] {
        assert!(s.says(name), "{name}");
    }
}

#[test]
fn something_is_deleted() {
    let mut s = scanned();
    s.press("NVIDIA shader cache");
    s.run(900.0);
    s.press("Delete");
    s.run(900.0);
    assert!(s.says("Move to Recycle Bin") && s.says("Delete for good"));
    // Escape closes one thing at a time.
    s.key(Key::Escape);
    s.run(500.0);
    assert!(!s.says("Move to Recycle Bin") && s.says("Safe to delete") && s.page.pop.is_some());
    s.press("Delete");
    s.run(900.0);
    s.press("Move to Recycle Bin");
    s.run(4000.0);
    assert!(!s.says("NVIDIA shader cache"), "it is still there");
    let asked = &s.pc.borrow().asked;
    assert!(asked.iter().any(|ask| ask.starts_with("Delete {") && ask.contains("bin: true")), "{asked:?}");
    assert!(!asked.iter().any(|ask| ask.contains("bin: false")));
}

#[test]
fn a_tag_is_given_and_searched_for() {
    let mut s = scanned();
    s.menu("Windows");
    s.run(400.0);
    s.page.typed("Not mine");
    s.key(Key::Enter);
    s.run(400.0);
    assert!(s.says("Not mine"));
    s.key(Key::Escape);
    s.run(400.0);
    go(&mut s, "Search");
    s.press("Not mine");
    s.run(600.0);
    assert!(s.pc.borrow().asked.iter().any(|ask| ask.contains("Search") && ask.contains("not mine")));
}

/// A game that nothing explains looks like the others once it is tagged.
#[test]
fn a_tag_says_what_something_is() {
    let mut s = scanned();
    let kind = |s: &Stage, name: &str| {
        let f = s.page.found.clone().unwrap();
        s.page.tags.look(f.items.iter().find(|i| i.name == name).unwrap())
    };
    assert!(s.says("Not explained yet") && kind(&s, "Old laptop") != kind(&s, "Xbox games"));
    let give = |s: &mut Stage, on: &str, tag: &str| {
        s.menu(on);
        s.run(400.0);
        s.press(tag);
        s.run(400.0);
        s.key(Key::Escape);
        s.run(700.0);
    };
    // With only those in the list, and the last of them on its way out.
    s.press("Not explained yet");
    s.run(500.0);
    give(&mut s, "Old laptop", "Games");
    assert_eq!(kind(&s, "Old laptop"), kind(&s, "Xbox games"));
    assert!(!s.says("Not explained yet") && s.says("Xbox games"), "the list is about nothing");
    const TOLD: &str = "You tagged it Games. Nobody has written an explanation for it yet, so look at what's in it before you delete it.";
    // It is further down the list than can be seen.
    let i = s.page.found.as_ref().unwrap().items.iter().position(|i| i.name == "Old laptop").unwrap();
    s.page.open_item(i);
    s.run(1200.0);
    assert!(s.page.pop.is_some() && s.says(TOLD));
    // Taken off again while it is open.
    give(&mut s, "Old laptop", "Games");
    assert!(s.page.pop.is_some() && !s.says(TOLD) && kind(&s, "Old laptop") != kind(&s, "Xbox games"));
}

#[test]
fn a_notification_installs_the_newer_version() {
    let mut s = stage();
    s.pc.borrow_mut().newer = Some("9.9.9");
    s.page.ask_for_news();
    s.run(200.0);
    assert!(s.says("Stowaway 9.9.9 is out"));
    assert_eq!(s.page.far(), Far::Nothing);
    // Pressed twice, it is still only one download.
    s.page.update_now();
    s.page.update_now();
    s.run(900.0);
    assert!(s.page.at == At::Settings && matches!(s.page.far(), Far::Part(part) if part > 0.0 && part < 1.0), "{:?}", s.page.far());
    // Asking again in the meantime changes nothing.
    s.page.ask_for_news();
    s.run(100.0);
    assert!(matches!(s.page.far(), Far::Part(_)));
    let asked = s.pc.borrow().asked.iter().filter(|ask| *ask == "Update").count();
    assert_eq!(asked, 1);
}

#[test]
fn going_back_leads_to_the_drives() {
    const DRIVES: &str = "What do you want to look through?";
    let mut s = scanned();
    let back = |s: &mut Stage| {
        s.page.back();
        s.run(700.0);
    };
    // From another page, and with something open on top of each other.
    go(&mut s, "Settings");
    back(&mut s);
    assert!(s.page.at == At::Storage && s.says("Xbox games"));
    s.press("NVIDIA shader cache");
    s.run(900.0);
    s.press("Delete");
    s.run(900.0);
    back(&mut s);
    assert!(s.page.asking.is_none() && s.page.pop.is_some());
    back(&mut s);
    assert!(s.page.pop.is_none() && s.says("Xbox games"));
    back(&mut s);
    assert!(s.says(DRIVES) && !s.says("Xbox games"));
    // There is nothing before that.
    back(&mut s);
    assert!(s.says(DRIVES));
    // Twice without waiting for what closes. Then a stack opens as always.
    s.press("Windows (C:)");
    s.run(2500.0);
    s.press("Xbox games");
    s.run(900.0);
    s.page.back();
    s.run(30.0);
    back(&mut s);
    assert!(s.says(DRIVES) && s.page.pop.is_none());
    s.press("Windows (C:)");
    s.run(2500.0);
    s.press("Xbox games");
    s.run(900.0);
    assert!(s.page.pop.is_some() && s.says("Forza Horizon 5"));
    s.key(Key::Escape);
    s.run(700.0);

    // Storage shows what was found, and pressed once more the drives.
    go(&mut s, "Search");
    go(&mut s, "Storage");
    assert!(s.says("Xbox games"));
    go(&mut s, "Storage");
    assert!(s.says(DRIVES));
    // It stops a scan.
    s.press("Windows (C:)");
    s.run(600.0);
    assert!(s.page.scan.is_some());
    back(&mut s);
    assert!(s.page.scan.is_none() && s.says(DRIVES), "{:?}", s.pc.borrow().asked);

    // The keyboard does the same, and a map zooms out first.
    s.page.settings.look = Look::Tree;
    s.press("Windows (C:)");
    s.run(2500.0);
    s.page.zoom_in(vec![0]);
    s.run(700.0);
    assert!(s.says("Press Esc to zoom out"));
    let alt = Mods { alt: true, ..Mods::default() };
    assert!(s.page.key(Key::Left, alt));
    s.run(700.0);
    assert!(s.says("Scan again") && !s.page.zoom_out());
    assert!(s.page.key(Key::Left, alt));
    s.run(700.0);
    assert!(s.says(DRIVES));
}

/// Everything that has a name in the menu opens, in both colours and at the
/// smallest size, and settles down.
#[test]
fn every_page_opens_and_comes_to_rest() {
    let mut s = scanned();
    for colour in [Colour::Dark, Colour::Light] {
        s.page.settings.colour = colour;
        s.page.dress();
        for (_, _, name) in MENU {
            go(&mut s, name);
            s.run(1500.0);
            let next = s.page.ui.next();
            assert!(next.is_none_or(|ms| ms > 1.0), "{name} never stands still");
        }
    }
}

/// Pictures of every page, to look at and for the README:
/// STOWAWAY_PICTURES=folder cargo test pictures_of -- --ignored
#[test]
#[ignore]
fn pictures_of_every_page() {
    let folder = folder();
    let shot = |colour: Colour, tree: bool, name: &str| {
        let settings = Settings { colour, look: if tree { Look::Tree } else { Look::Explained }, inside: Inside::Stack, ..Settings::default() };
        let mut s = Stage::new(settings, (1200.0, 790.0), Some(1.0), TODAY);
        s.run(400.0);
        let kind = word(colour);
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("{name}-{part}-{kind}.png")));
        keep(&mut s, "start");
        s.press("Windows (C:)");
        s.run(420.0);
        keep(&mut s, "scanning");
        s.run(2600.0);
        keep(&mut s, "storage");
        if tree {
            return;
        }
        s.press("Xbox games");
        s.run(1200.0);
        keep(&mut s, "inside");
        s.key(Key::Escape);
        s.run(600.0);
        for (_, _, page) in &MENU[1..] {
            go(&mut s, page);
            s.run(900.0);
            keep(&mut s, &page.to_lowercase().replace(' ', "-"));
        }
    };
    std::thread::scope(|all| {
        let shot = &shot;
        for colour in [Colour::Dark, Colour::Light] {
            all.spawn(move || shot(colour, false, "stack"));
            all.spawn(move || shot(colour, true, "tree"));
        }
    });
}

/// The boxes and what else is only there for a moment.
#[test]
#[ignore]
fn pictures_of_the_rest() {
    let folder = folder();
    let scanned = |settings: Settings, size: (f32, f32)| {
        let mut s = Stage::new(settings, size, Some(1.0), TODAY);
        s.run(300.0);
        s.press("Windows (C:)");
        s.run(2800.0);
        s
    };
    let whole = (1200.0, 790.0);
    let boxes = |colour: Colour| {
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("box-{part}-{}.png", word(colour))));
        let mut s = scanned(Settings { colour, ..Settings::default() }, whole);
        s.menu("Videos");
        s.run(500.0);
        keep(&mut s, "tags");
        s.key(Key::Escape);
        s.run(500.0);
        s.press("NVIDIA shader cache");
        s.run(1600.0);
        keep(&mut s, "about");
        s.press("Delete");
        s.run(900.0);
        keep(&mut s, "delete");
        s.key(Key::Escape);
        s.run(500.0);
        s.key(Key::Escape);
        s.run(700.0);
        go(&mut s, "Duplicates");
        s.press("Look for duplicates");
        s.run(2500.0);
        keep(&mut s, "duplicates");
        s.page.back();
        s.run(700.0);
        let other = s.page.ui.find_text("Scan something else").unwrap().middle();
        s.page.pointer_moves(Some(other));
        s.run(1200.0);
        keep(&mut s, "hint");
        s.page.back();
        s.run(900.0);
        keep(&mut s, "drives");
    };
    let lists = |colour: Colour| {
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("box-{part}-{}.png", word(colour))));
        let mut s = scanned(Settings { colour, inside: Inside::List, ..Settings::default() }, whole);
        s.press("Xbox games");
        s.run(1200.0);
        keep(&mut s, "list");
        s.key(Key::Escape);
        s.run(700.0);
        s.pc.borrow_mut().newer = Some("9.9.9");
        go(&mut s, "Settings");
        s.press("Check now");
        s.run(1500.0);
        keep(&mut s, "update");
        go(&mut s, "Search");
        s.page.typed("steam");
        s.run(900.0);
        keep(&mut s, "found");
        go(&mut s, "Storage");
    };
    let small = |look: Look| {
        let name = if matches!(look, Look::Tree) { "tree" } else { "stack" };
        let mut s = scanned(Settings { look, colour: Colour::Dark, ..Settings::default() }, (820.0, 560.0));
        s.keep(&folder.join(format!("small-{name}.png")));
        if matches!(look, Look::Explained) {
            s.press("Xbox games");
            s.run(1200.0);
            s.keep(&folder.join("small-inside.png"));
            s.key(Key::Escape);
            s.run(700.0);
            for (_, _, page) in &MENU[1..] {
                go(&mut s, page);
                s.run(700.0);
                s.keep(&folder.join(format!("small-{}.png", page.to_lowercase().replace(' ', "-"))));
            }
        }
    };
    std::thread::scope(|all| {
        let (boxes, lists, small) = (&boxes, &lists, &small);
        for colour in [Colour::Dark, Colour::Light] {
            all.spawn(move || boxes(colour));
            all.spawn(move || lists(colour));
        }
        all.spawn(move || small(Look::Explained));
        all.spawn(move || small(Look::Tree));
    });
}

/// Those in the README, sharper than the others and in both colours, for
/// whichever GitHub is shown in.
#[test]
#[ignore]
fn pictures_of_the_readme() {
    let folder = folder();
    // Today, as the page says how many days ago something was.
    let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let scanned = |settings: Settings, tall: f32, scale: f32| {
        let mut s = Stage::new(settings, (1200.0, tall), Some(scale), today);
        s.run(300.0);
        s.press("Windows (C:)");
        s.run(2800.0);
        s
    };
    let keep = |s: &mut Stage, name: &str, colour: Colour| s.keep(&folder.join(format!("readme-{name}-{}.png", word(colour))));
    let storage = |colour: Colour| {
        let mut s = scanned(Settings { colour, ..Settings::default() }, 790.0, 1.5);
        keep(&mut s, "storage", colour);
        // To the right of its name, so that the tags it has can be seen.
        let row = s.page.ui.find_text("Capture").unwrap().middle();
        s.page.pointer_menu((row.0 + 280.0, row.1));
        s.run(500.0);
        keep(&mut s, "tags", colour);
        s.key(Key::Escape);
        s.run(500.0);
        s.press("NVIDIA shader cache");
        s.run(1200.0);
        s.press("Delete");
        s.run(900.0);
        keep(&mut s, "delete", colour);
    };
    let pages = |colour: Colour| {
        let mut s = scanned(Settings { colour, ..Settings::default() }, 790.0, 1.5);
        go(&mut s, "Search");
        s.page.typed("size:>1gb");
        s.run(900.0);
        keep(&mut s, "search", colour);
        go(&mut s, "Changes");
        s.run(900.0);
        keep(&mut s, "changes", colour);
        let mut s = scanned(Settings { colour, ..Settings::default() }, 880.0, 1.5);
        go(&mut s, "Free up space");
        s.run(900.0);
        keep(&mut s, "space", colour);
    };
    let map = |colour: Colour| {
        let mut s = scanned(Settings { look: Look::Tree, colour, ..Settings::default() }, 790.0, 1.5);
        for name in ["Users", "sam"] {
            s.press(name);
            s.key(Key::Right);
            s.run(300.0);
        }
        s.press("Videos");
        s.run(700.0);
        keep(&mut s, "map", colour);
    };
    std::thread::scope(|all| {
        let (storage, pages, map, folder) = (&storage, &pages, &map, &folder);
        for colour in [Colour::Dark, Colour::Light] {
            all.spawn(move || storage(colour));
            all.spawn(move || pages(colour));
            all.spawn(move || map(colour));
            all.spawn(move || film(scanned(Settings { colour, ..Settings::default() }, 790.0, 1.0), &folder.join(format!("film-{}", word(colour)))));
        }
        all.spawn(|| cover(folder));
    });
}

/// Xbox games is opened, looked at and closed again, thirty pictures a second.
/// A list beside them says where the pointer was in each.
fn film(mut s: Stage, folder: &Path) {
    const EACH: f64 = 1000.0 / 30.0;
    std::fs::create_dir_all(folder).unwrap();
    let mut list = String::new();
    let mut n = 0;
    let mut shoot = |s: &mut Stage, (x, y): Point, down: bool, for_ms: f64| {
        s.keep(&folder.join(format!("{n:03}.png")));
        list += &format!("{x:.1} {y:.1} {} {for_ms:.0}\n", down as u8);
        n += 1;
    };
    let glide = |s: &mut Stage, shoot: &mut dyn FnMut(&mut Stage, Point, bool, f64), from: Point, to: Point, pictures: u32| {
        for i in 1..=pictures {
            let part = crate::ui::motion::eased(i as f32 / pictures as f32);
            let at = (from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part);
            s.page.pointer_moves(Some(at));
            s.step(EACH);
            shoot(s, at, false, EACH);
        }
    };
    let rest = (760.0, 640.0);
    s.page.pointer_moves(Some(rest));
    s.run(700.0);
    shoot(&mut s, rest, false, 1100.0);
    let name = s.page.ui.find_text("Xbox games").unwrap().middle();
    let game = (name.0 + 60.0, name.1 + 8.0);
    glide(&mut s, &mut shoot, rest, game, 16);
    s.page.pointer_down(game, Mods::default(), 1);
    s.step(EACH);
    shoot(&mut s, game, true, EACH);
    s.page.pointer_up(game);
    for i in 1..=26 {
        s.step(EACH);
        shoot(&mut s, game, false, if i == 26 { 600.0 } else { EACH });
    }
    let halo = s.page.ui.find_text("Halo Infinite").unwrap().middle();
    let forza = s.page.ui.find_text("Forza Horizon 5").unwrap().middle();
    glide(&mut s, &mut shoot, game, forza, 14);
    for _ in 0..8 {
        s.step(EACH);
        shoot(&mut s, forza, false, EACH);
    }
    glide(&mut s, &mut shoot, forza, halo, 10);
    for _ in 0..10 {
        s.step(EACH);
        shoot(&mut s, halo, false, EACH);
    }
    shoot(&mut s, halo, false, 1300.0);
    s.key(Key::Escape);
    for _ in 0..20 {
        s.step(EACH);
        shoot(&mut s, halo, false, EACH);
    }
    glide(&mut s, &mut shoot, halo, rest, 14);
    std::fs::write(folder.join("list.txt"), list).unwrap();
}

/// What the README starts with: the stack, and what its colours mean. Drawn on
/// black and on white, which together tell how see-through each part is.
fn cover(folder: &Path) {
    const SIZE: (f32, f32) = (840.0, 330.0);
    const BUTTON: (f32, f32) = (236.0, 48.0);
    const SHARP: f32 = 2.0;
    let mut letters = Letters::new(SHARP).unwrap();
    let mut draw = |name: &str, (w, h): (f32, f32), what: &dyn Fn(&mut Gfx, &mut Letters, &Slate)| {
        for (colour, slate) in [(Colour::Dark, &DARK), (Colour::Light, &LIGHT)] {
            for (on, ground) in [("black", Paint::hex(0)), ("white", Paint::WHITE)] {
                let mut g = Gfx::for_picture(((w * SHARP) as u32, (h * SHARP) as u32), SHARP).unwrap();
                // Twice, since text is only got ready the first time.
                for _ in 0..2 {
                    g.begin(ground);
                    what(&mut g, &mut letters, slate);
                    g.end().unwrap();
                }
                super::demo::keep(&g, &folder.join(format!("{name}-{}-{on}.png", word(colour))));
            }
        }
    };
    let line = |g: &mut Gfx, l: &mut Letters, text: &str, font: Font, at: Point, colour: Paint| {
        let text = l.shape(text, font, None, Wrap::Cut, Side::Left, &vec![]);
        g.letters(&text, at, colour);
    };
    draw("cover", SIZE, &|g, l, c| {
        line(g, l, "Stowaway", Font { tight: 0.6, ..figure(62.0, 76.0) }, (0.0, 70.0), c.ink);
        for (i, text) in ["See what is filling up your PC,", "and what you can delete."].iter().enumerate() {
            line(g, l, text, Font::new(21.0, 30.0), (3.0, 156.0 + i as f32 * 30.0), c.soft);
        }
        const X: f32 = 548.0;
        const A: f32 = 112.0;
        let parts = [
            (c.safe, 22.0, "Safe to delete", "Comes back when needed"),
            (c.yours, 74.0, "Your call", "Games, videos, downloads"),
            (c.keep, 34.0, "Leave alone", "Windows and what it needs"),
            (c.unknown, 26.0, "Not explained yet", "Give it a tag of your own"),
        ];
        const GAP: f32 = 17.0;
        let mut y = 48.0;
        let tops: Vec<f32> = parts.iter().map(|p| { let top = y; y += p.1 + GAP; top }).collect();
        let was = g.put(if c.dark { 1.0 } else { 0.4 }, Default::default());
        slate::shadow(g, (X, y - GAP + 2.0), A);
        g.back(was);
        for (i, (colour, thick, name, about)) in parts.iter().enumerate().rev() {
            let aside = if i % 2 == 0 { -3.0 } else { 3.0 };
            slate::slab(g, (X + aside, tops[i]), Cut { a: A - (i % 3) as f32 * 3.0, thick: *thick, colour: *colour, seed: i as u32 + 11, glow: 0.0 });
            let middle = tops[i] + thick / 2.0 + 6.0;
            g.line((X + A - 4.0, middle), (X + A + 24.0, middle), 1.0, c.soft.a(0.55));
            line(g, l, name, Font { weight: 600, ..Font::new(14.0, 19.0) }, (X + A + 32.0, middle - 19.0), c.ink);
            line(g, l, about, Font::new(12.0, 17.0), (X + A + 32.0, middle), c.soft);
        }
    });
    draw("download", BUTTON, &|g, l, c| {
        g.fill(&Rect::new(0.0, 0.0, BUTTON.0, BUTTON.1), 8.0, c.press);
        g.icon(icons::DOWN, &Rect::new(20.0, 14.0, 20.0, 20.0), c.press_ink, None);
        line(g, l, "Download for Windows", Font { weight: 600, ..Font::new(16.0, 22.0) }, (50.0, 13.0), c.press_ink);
    });
}
