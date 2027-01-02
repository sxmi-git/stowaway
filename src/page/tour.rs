//! Goes through every page with the made-up PC, the way somebody would.

use super::demo::Stage;
use super::demo::made_up::*;
use super::*;
use super::bits::figure;
use super::slate::Cut;
use super::storage::ALL;
use crate::scan::SEP;
use crate::settings::{Colour, Finish, Inside};
use crate::ui::colour::{Colour as Paint, DARK, LIGHT, Slate};
use crate::ui::gfx::Gfx;
use crate::ui::shape::{Point, Rect};
use crate::ui::text::{Font, Letters, Side, Wrap};
use std::path::{Path, PathBuf};

/// Tests don't depend on the day.
const TODAY: u64 = 1_790_000_000;
const BIN: &str = here!("Move to Recycle Bin", "Move to Trash");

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
    stage.press(DRIVE);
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
    assert!(s.says(DRIVE) && s.says(OTHER_DRIVE));
    s.press(DRIVE);
    s.run(500.0);
    assert!(s.page.scan.is_some());
    s.run(2000.0);
    for name in ["Baldur's Gate 3", GAMES, FILMS] {
        assert!(s.says(name), "{name}");
    }
}

#[test]
fn something_is_deleted() {
    let mut s = scanned();
    s.press(SAFE);
    s.run(900.0);
    s.press("Delete");
    s.run(900.0);
    assert!(s.says(BIN) && s.says("Delete for good"));
    // Escape closes one thing at a time.
    s.key(Key::Escape);
    s.run(500.0);
    assert!(!s.says(BIN) && s.says("Safe to delete") && s.page.pop.is_some());
    s.press("Delete");
    s.run(900.0);
    s.press(BIN);
    s.run(4000.0);
    // It stays where it was, and nothing can be done with it any more.
    assert!(s.says(SAFE) && s.says("Deleted") && s.page.pop.is_none());
    s.press(SAFE);
    s.run(900.0);
    assert!(s.page.pop.is_none(), "it can still be opened");
    let asked = &s.pc.borrow().asked;
    assert!(asked.iter().any(|ask| ask.starts_with("Delete {") && ask.contains("bin: true")), "{asked:?}");
    assert!(!asked.iter().any(|ask| ask.contains("bin: false")));
}

#[test]
fn a_tag_is_given_and_searched_for() {
    let mut s = scanned();
    s.menu(SYSTEM);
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
    assert!(s.says("Not explained yet") && kind(&s, "Old laptop") != kind(&s, GAMES));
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
    assert_eq!(kind(&s, "Old laptop"), kind(&s, GAMES));
    assert!(!s.says("Not explained yet") && s.says(GAMES), "the list is about nothing");
    const TOLD: &str = "You tagged it Games. Nobody has written an explanation for it yet, so look at what's in it before you delete it.";
    // It is further down the list than can be seen.
    let i = s.page.found.as_ref().unwrap().items.iter().position(|i| i.name == "Old laptop").unwrap();
    s.page.open_item(i);
    s.run(1200.0);
    assert!(s.page.pop.is_some() && s.says(TOLD));
    // Taken off again while it is open.
    give(&mut s, "Old laptop", "Games");
    assert!(s.page.pop.is_some() && !s.says(TOLD) && kind(&s, "Old laptop") != kind(&s, GAMES));
}

#[cfg(windows)]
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

/// A Mac doesn't let an app replace itself, so the page is only opened.
#[cfg(target_os = "macos")]
#[test]
fn a_newer_version_can_be_downloaded() {
    let mut s = stage();
    s.pc.borrow_mut().newer = Some("9.9.9");
    s.page.ask_for_news();
    s.run(200.0);
    assert!(s.says("Stowaway 9.9.9 is out"));
    s.press("Download");
    s.run(200.0);
    assert_eq!(s.pc.borrow().asked.last().unwrap(), "Update");
    assert_eq!(s.page.far(), Far::Nothing);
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
    assert!(s.page.at == At::Storage && s.says(GAMES));
    s.press(SAFE);
    s.run(900.0);
    s.press("Delete");
    s.run(900.0);
    back(&mut s);
    assert!(s.page.asking.is_none() && s.page.pop.is_some());
    back(&mut s);
    assert!(s.page.pop.is_none() && s.says(GAMES));
    back(&mut s);
    assert!(s.says(DRIVES) && !s.says(GAMES));
    // There is nothing before that.
    back(&mut s);
    assert!(s.says(DRIVES));
    // Twice without waiting for what closes. Then a stack opens as always.
    s.press(DRIVE);
    s.run(2500.0);
    s.press(GAMES);
    s.run(900.0);
    s.page.back();
    s.run(30.0);
    back(&mut s);
    assert!(s.says(DRIVES) && s.page.pop.is_none());
    s.press(DRIVE);
    s.run(2500.0);
    s.press(GAMES);
    s.run(900.0);
    assert!(s.page.pop.is_some() && s.says(GAME[0]));
    s.key(Key::Escape);
    s.run(700.0);

    // Storage shows what was found, and pressed once more the drives.
    go(&mut s, "Search");
    go(&mut s, "Storage");
    assert!(s.says(GAMES));
    go(&mut s, "Storage");
    assert!(s.says(DRIVES));
    // It stops a scan.
    s.press(DRIVE);
    s.run(600.0);
    assert!(s.page.scan.is_some());
    back(&mut s);
    assert!(s.page.scan.is_none() && s.says(DRIVES), "{:?}", s.pc.borrow().asked);

    // The keyboard does the same, and a map zooms out first.
    s.page.settings.look = Look::Tree;
    s.press(DRIVE);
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

const SHOW: &str = here!("Show in File Explorer", "Show in Finder");

/// Whether something with these words is where it can be seen in an open stack.
fn in_view(s: &Stage, words: &str) -> bool {
    let (Some(r), Some(view)) = (s.page.ui.find_text(words), s.page.ui.rect(id("parts"))) else { return false };
    r.y >= view.y - 0.5 && r.bottom() <= view.bottom() + 0.5
}

/// A stack is pressed like the list beside it, and gone through with the wheel
/// and the keys when there is more in it than there is room for.
#[test]
fn a_stack_is_opened_and_gone_through() {
    for inside in [Inside::Stack, Inside::List] {
        let stacked = matches!(inside, Inside::Stack);
        let mut s = Stage::new(Settings { inside, ..Settings::default() }, (1200.0, 790.0), stacked.then_some(1.0), TODAY);
        s.run(100.0);
        s.press(DRIVE);
        s.run(2500.0);
        s.press(GAMES);
        s.run(1500.0);
        if stacked {
            let at = s.page.slab(GAME[0]).unwrap();
            s.page.pointer_moves(Some(at));
            s.step(16.0);
            assert!(s.page.ui.pointer == crate::ui::Pointer::Hand);
            s.press_at(at, 1);
        } else {
            s.press(GAME[0]);
        }
        s.run(1200.0);
        assert_eq!(s.page.opened().0, [GAME[0]]);
        s.key(Key::Escape);
        s.run(1200.0);
        assert!(s.page.opened().0.is_empty() && s.says(GAME[1]));
        s.key(Key::Escape);
        s.run(900.0);

        s.press(FILMS);
        s.run(1500.0);
        let name = |n: usize| format!("Recording {n}.mp4");
        assert!(in_view(&s, &name(1)) && !in_view(&s, &name(14)));
        for n in 1..=14 {
            s.key(Key::Down);
            s.run(400.0);
            assert_eq!(s.page.opened().1, Some(name(n).as_str()));
            assert!(in_view(&s, &name(n)), "{n} can't be seen");
        }
        s.key(Key::Home);
        s.run(600.0);
        assert!(in_view(&s, &name(1)) && !in_view(&s, &name(14)));
        for key in [Key::PageDown, Key::PageDown, Key::PageDown] {
            s.key(key);
            s.run(600.0);
        }
        assert!(in_view(&s, &name(14)) && !in_view(&s, &name(1)));
        let middle = s.page.ui.rect(id("parts")).unwrap().middle();
        s.page.wheel(middle, -5000.0);
        s.run(600.0);
        assert!(in_view(&s, &name(1)));
        s.page.wheel(middle, 5000.0);
        s.run(600.0);
        assert!(in_view(&s, &name(14)));
        if stacked {
            // The pointer stood still, and is on another slab now.
            let at = s.page.slab(&name(12)).unwrap();
            s.page.pointer_moves(Some(at));
            s.run(300.0);
            s.page.wheel(at, -90.0);
            s.run(600.0);
            s.press_at(s.page.slab(&name(13)).unwrap(), 1);
            s.run(300.0);
            assert_eq!(s.page.opened(), (vec![], Some(name(13).as_str())));
        }
        s.run(600.0);
        assert!(s.page.ui.next().is_none_or(|ms| ms > 1.0), "it never stands still");
        // The next one begins at its top.
        s.key(Key::Escape);
        s.run(900.0);
        s.press(FILMS);
        s.run(1500.0);
        assert!(in_view(&s, &name(1)));
    }
}

/// The wheel does the same over the stack on the left as over the list.
#[test]
fn the_wheel_over_the_stack_moves_the_list() {
    let mut s = Stage::new(Settings::default(), (900.0, 600.0), None, TODAY);
    s.run(100.0);
    s.press(DRIVE);
    s.run(2500.0);
    let at = s.page.ui.rect(id("stack")).unwrap().middle();
    assert_eq!(s.page.ui.scroll(id("list")).at(), 0.0);
    s.page.wheel(at, 120.0);
    s.run(600.0);
    assert_eq!(s.page.ui.scroll(id("list")).at(), 120.0);
}

/// What a right-click brings, wherever something has a path.
#[test]
fn a_right_click_shows_and_copies() {
    let last = |s: &Stage| s.pc.borrow().asked.last().unwrap().clone();
    let shut = |s: &Stage| s.page.ui.rect(id("tagger")).is_none();
    let tries = |s: &mut Stage, at: Point, wanted: &str| {
        s.page.pointer_menu(at);
        s.run(300.0);
        assert!(s.says(SHOW) && s.says("Copy path"), "{wanted}");
        s.press(SHOW);
        s.run(400.0);
        assert!(last(s).starts_with(wanted) && shut(s), "{wanted}: {}", last(s));
        // With the keyboard it comes first too.
        s.page.pointer_menu(at);
        s.run(300.0);
        s.key(Key::Enter);
        s.run(400.0);
        assert!(last(s).starts_with(wanted) && shut(s), "{wanted}: {}", last(s));
        s.page.pointer_menu(at);
        s.run(300.0);
        s.press("Copy path");
        s.run(100.0);
        assert!(s.says("Copied"));
        s.run(1200.0);
        assert!(shut(s) && last(s).starts_with(wanted));
    };
    let on = |s: &Stage, words: &str| s.page.ui.find_text(words).unwrap().middle();

    let mut s = Stage::new(Settings::default(), (1200.0, 790.0), Some(1.0), TODAY);
    s.run(100.0);
    s.press(DRIVE);
    s.run(2500.0);
    let at = on(&s, FILMS);
    tries(&mut s, at, "OpenItem");
    // Several at once are in several places.
    s.menu(GAMES);
    s.run(300.0);
    assert!(s.says("Copy paths"));
    s.key(Key::Escape);
    s.run(500.0);
    s.press(GAMES);
    s.run(1500.0);
    let (slab, line) = (s.page.slab(GAME[1]).unwrap(), on(&s, GAME[1]));
    tries(&mut s, slab, "OpenNode");
    tries(&mut s, line, "OpenNode");

    let mut s = with_tree(Some(1.0), Colour::Dark);
    let (line, piece) = (on(&s, TOP), block(&s, "Recording 1.mp4"));
    tries(&mut s, line, "OpenNode");
    tries(&mut s, piece, "OpenNode");
    // From the field the arrows go round: first what it does, then the tags.
    s.page.pointer_menu(line);
    s.run(300.0);
    let at = |s: &Stage| s.page.ui.focused();
    let field = at(&s);
    for (key, wanted) in [(Key::Down, id(("button", "show tagged"))), (Key::Right, id(("button", "copy tagged"))), (Key::Right, id(("button", "delete tagged"))), (Key::Left, id(("button", "copy tagged"))), (Key::Down, id(("ready", "keep"))), (Key::Up, id(("button", "copy tagged"))), (Key::Left, id(("button", "show tagged")))] {
        s.key(key);
        assert_eq!(at(&s), Some(wanted), "{key:?}");
    }
    assert!((0..9).any(|_| s.key(Key::Down) && at(&s) == field));
}

/// A right-click deletes too, once the question is answered.
#[test]
fn a_right_click_deletes() {
    const SURE: &str = "Delete for good";
    let last = |s: &Stage| s.pc.borrow().asked.last().unwrap().clone();
    let asks = |s: &mut Stage, at: Point, wanted: &str| {
        for key in [false, true] {
            s.page.pointer_menu(at);
            s.run(300.0);
            if key { assert!(s.key(Key::Delete)) } else { s.press("Delete") };
            assert!(last(s).starts_with(wanted), "{wanted}: {}", last(s));
            s.run(700.0);
            assert!(s.page.ui.rect(id("tagger")).is_none() && s.says(SURE), "{wanted}");
            s.key(Key::Escape);
            s.run(500.0);
            assert!(!s.says(SURE) && last(s) == "Forget", "{wanted}: {}", last(s));
        }
    };
    let on = |s: &Stage, words: &str| s.page.ui.find_text(words).unwrap().middle();

    let mut s = Stage::new(Settings::default(), (1200.0, 790.0), Some(1.0), TODAY);
    s.run(100.0);
    s.press(DRIVE);
    s.run(2500.0);
    let (slab, line) = (s.page.layer(FILMS).unwrap(), on(&s, FILMS));
    asks(&mut s, line, "DeleteItem");
    asks(&mut s, slab, "DeleteItem");
    s.page.pointer_menu(slab);
    s.run(300.0);
    s.press("Delete");
    s.run(700.0);
    assert!(s.says(&format!("Delete “{FILMS}”?")));
    s.key(Key::Escape);
    s.run(500.0);
    // Several at once say so.
    s.menu(GAMES);
    s.run(300.0);
    // With the longest words there are, all of them can be read.
    for (words, font) in [(SHOW, bits::BOLD), ("Copy paths", bits::BODY), ("Delete all", bits::BODY)] {
        let room = s.page.ui.find_text(words).unwrap().w;
        let wide = s.page.ui.letters.shape(words, font, None, Wrap::Cut, Side::Left, &vec![]).w;
        assert!(room + 0.5 >= wide, "{words} has {room} and needs {wide}");
    }
    s.key(Key::Escape);
    s.run(500.0);
    s.press(GAMES);
    s.run(1500.0);
    let (slab, line) = (s.page.slab(GAME[1]).unwrap(), on(&s, GAME[1]));
    asks(&mut s, line, "DeleteNode");
    s.page.pointer_menu(slab);
    s.run(300.0);
    s.press("Delete");
    s.run(700.0);
    s.press(SURE);
    s.run(2500.0);
    assert!(s.says(GAME[0]) && s.says(GAME[1]) && s.says("Deleted"));
    stays(&mut s, GAME[1]);

    let mut s = with_tree(Some(1.0), Colour::Dark);
    let piece = block(&s, "Recording 1.mp4");
    asks(&mut s, piece, "DeleteNode");
    // What belongs to Windows stays, and the question says why.
    let off = on(&s, here!("Windows", "System"));
    s.page.pointer_menu(off);
    s.run(300.0);
    s.press("Delete");
    s.run(700.0);
    assert!(s.says("OK") && !s.says(SURE));
    s.key(Key::Escape);
    s.run(500.0);
    for name in ["Users", "sam"] {
        s.press(name);
        s.key(Key::Right);
        s.run(400.0);
    }
    let line = on(&s, FILMS);
    asks(&mut s, line, "DeleteNode");
    s.page.pointer_menu(line);
    s.run(300.0);
    s.press("Delete");
    s.run(700.0);
    s.press(SURE);
    s.run(2500.0);
    assert!(s.says("sam") && s.says(FILMS) && s.says("Deleted"));
    stays(&mut s, FILMS);
}

/// There is no menu for what was deleted.
fn stays(s: &mut Stage, name: &str) {
    s.menu(name);
    s.run(300.0);
    assert!(s.page.ui.rect(id("tagger")).is_none());
}

/// What was deleted stays among the results until something else is looked for.
#[test]
fn a_deleted_result_stays_in_its_place() {
    let mut s = scanned();
    go(&mut s, "Search");
    s.page.typed("recording");
    s.run(900.0);
    let names = |s: &Stage| s.page.hits().iter().map(|hit| (hit.name.clone(), hit.gone)).collect::<Vec<_>>();
    let before = names(&s);
    assert!(before.len() > 2 && before.iter().all(|(_, gone)| !gone));
    let second = s.page.ui.find_text(&before[1].0).unwrap().middle();
    s.page.pointer_menu(second);
    s.run(300.0);
    s.press("Delete");
    s.run(700.0);
    s.press("Delete for good");
    s.run(2500.0);
    let after = names(&s);
    assert_eq!((after.len(), after[1].clone()), (before.len(), (before[1].0.clone(), true)));
    assert_eq!(after.iter().filter(|(_, gone)| *gone).count(), 1);
    stays(&mut s, &before[1].0);
    // The arrow keys pass over it.
    s.press(&before[0].0);
    s.run(200.0);
    s.key(Key::Down);
    s.run(200.0);
    assert_eq!(s.page.chosen_hits().iter().map(|hit| hit.name.as_str()).collect::<Vec<_>>(), [before[2].0.as_str()]);
}

/// The duplicates on some of the drives, or on all of them.
#[test]
fn duplicates_are_looked_for_where_it_says() {
    let mut s = scanned();
    go(&mut s, "Duplicates");
    s.run(600.0);
    let drives: Vec<String> = s.page.drives.clone().unwrap().iter().map(|drive| drive.name()).collect();
    assert!(drives.len() > 1 && s.says("All drives") && s.says("Every drive is searched"));
    let asked = |s: &Stage| s.pc.borrow().asked.iter().rev().find(|ask| ask.starts_with("Dupes")).cloned().unwrap_or_default();
    s.press(&drives[1]);
    s.run(400.0);
    assert!(s.says(&format!("Only {} is searched", drives[1])));
    s.press("Look for duplicates");
    s.run(2500.0);
    assert!(s.says("No duplicates were found") && asked(&s).matches('"').count() == 2, "{}", asked(&s));
    // Something else is chosen, so what was found there no longer fits.
    s.press("All drives");
    s.run(400.0);
    assert!(s.says("Every drive is searched") && !s.says("No duplicates were found"));
    s.press("Look for duplicates");
    s.run(2500.0);
    assert!(asked(&s).contains("[]") && s.says("Look again"), "{}", asked(&s));
    // What it has found so far is there already, but nothing can be done with it.
    s.press("Look again");
    s.run(600.0);
    assert!(s.says("Stop") && s.says("2 copies of 3.5 GB"));
    s.press("2 copies of 3.5 GB");
    s.run(200.0);
    assert!(s.page.ui.rect(id(("copy", here!("C:\\Users\\sam\\Videos\\Recording 6.mp4", "/Users/sam/Movies/Recording 6.mp4")))).is_none());
    s.run(2000.0);
    assert!(s.says("Look again") && !s.says("Stop"));
}

fn with_tree(drawn: Option<f32>, colour: Colour) -> Stage {
    let mut s = Stage::new(Settings { look: Look::Tree, colour, ..Settings::default() }, (1200.0, 790.0), drawn, TODAY);
    s.run(300.0);
    s.press(DRIVE);
    s.run(2800.0);
    s
}

/// The middle of the first block of the map with this name.
fn block(s: &Stage, name: &str) -> Point {
    let map = s.page.tree.as_ref().unwrap().map.clone();
    let r = s.page.ui.rect(id("map")).unwrap();
    let steps = |long: f32| (0..(long / 4.0) as usize).map(|n| n as f32 * 4.0 + 1.0);
    let named = |p: &Point| map.borrow().at(*p).and_then(|spot| map.borrow().about(spot)).is_some_and(|about| about.name == name);
    let all: Vec<Point> = steps(r.h).flat_map(|y| steps(r.w).map(move |x| (x, y))).filter(named).collect();
    let p = all[all.len() / 2];
    (r.x + p.0, r.y + p.1)
}

/// The pointer rests on something, and a card beside it says what that is.
#[test]
fn a_card_says_what_is_under_the_pointer() {
    let mut s = with_tree(Some(1.0), Colour::Dark);
    let at = block(&s, "Recording 1.mp4");
    s.page.pointer_moves(Some(at));
    s.run(40.0);
    assert!(s.page.ui.card().is_none(), "it is there too soon");
    s.run(300.0);
    let card = s.page.ui.card().cloned().unwrap();
    assert_eq!((card.title.as_str(), card.path.as_str()), ("Recording 1.mp4", format!("{HOME}{SEP}{FILMS}{SEP}Recording 1.mp4").as_str()));
    let fact = |name: &str| card.facts.iter().find(|fact| fact.0 == name).map_or("", |fact| fact.1.as_str());
    assert!(fact("Size").starts_with("15.3 GB (16,") && fact("Share").contains(here!("of Videos, 2.6% of C:", "of Movies, 2.6% of Macintosh HD")), "{:?}", card.facts);
    assert_eq!((fact("Type"), fact("Changed").len() > 8, fact("In full")), (".mp4", true, ""));
    assert_eq!(card.note.unwrap().1, "Your call");
    // From one to the next there is no wait.
    s.page.pointer_moves(Some(block(&s, "Recording 2.mp4")));
    s.step(16.0);
    assert_eq!(s.page.ui.card().unwrap().title, "Recording 2.mp4");
    // It goes when something is pressed, and when the pointer is elsewhere.
    s.press_at(at, 1);
    s.run(300.0);
    assert!(s.page.ui.card().is_none());
    s.page.pointer_moves(Some((at.0 + 1.0, at.1)));
    s.run(300.0);
    assert!(s.page.ui.card().is_some());
    s.page.pointer_moves(None);
    s.run(300.0);
    assert!(s.page.ui.card().is_none());

    // The list does the same, a little later.
    let line = s.page.ui.find_text(TOP).unwrap().middle();
    s.page.pointer_moves(Some(line));
    s.run(300.0);
    assert!(s.page.ui.card().is_none());
    s.run(300.0);
    let card = s.page.ui.card().unwrap();
    assert_eq!((card.path.as_str(), card.facts.len()), (format!("{BASE}{SEP}{TOP}").as_str(), 3));
    assert!(card.facts[1].1.ends_with(here!(" of C:", " of Macintosh HD")), "{:?}", card.facts);
    assert!(s.page.ui.next().is_none_or(|ms| ms > 1.0), "it never stands still");
}

#[test]
fn the_map_can_be_made_larger() {
    let mut s = with_tree(None, Colour::Dark);
    let high = |s: &Stage| s.page.ui.rect(id("map")).unwrap().h;
    let was = high(&s);
    let at = s.page.ui.rect(id("divide")).unwrap().middle();
    let drag = |s: &mut Stage, from: Point, to: Point| {
        s.page.pointer_down(from, Mods::default(), 1);
        s.step(16.0);
        s.page.pointer_moves(Some(to));
        s.step(16.0);
        s.page.pointer_up(to);
        s.run(600.0);
    };
    drag(&mut s, at, (at.0, at.1 - 100.0));
    assert!((high(&s) - was - 100.0).abs() < 1.0, "{was} to {}", high(&s));
    assert!((s.page.ui.rect(id("divide")).unwrap().middle().1 - at.1 + 100.0).abs() < 1.0);
    // All the way up the list goes away, and back it comes.
    drag(&mut s, (at.0, at.1 - 100.0), (at.0, 40.0));
    assert!(s.page.ui.rect(id("lines")).is_none() && s.page.settings.split == 0.0);
    s.page.press(id(("small", "map only")));
    s.run(600.0);
    assert!(s.page.ui.rect(id("lines")).is_some() && (high(&s) - was).abs() < 1.0);
    s.page.press(id(("small", "map only")));
    s.run(600.0);
    assert!(s.page.ui.rect(id("lines")).is_none() && high(&s) > was + 200.0);
    let top = s.page.ui.rect(id("divide")).unwrap().middle();
    s.press_at(top, 2);
    s.run(600.0);
    assert!((high(&s) - was).abs() < 1.0);
    // And down, until only the list is there.
    drag(&mut s, at, (at.0, 760.0));
    assert!(s.page.ui.rect(id("map")).is_none() && s.page.ui.rect(id("lines")).is_some());
    let saved = s.pc.borrow().asked.iter().filter(|ask| ask.starts_with("Save")).count();
    assert!(saved >= 4, "{saved}");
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

/// A scan that takes long, as the program tells of it.
fn slow(s: &mut Stage, quicker: bool) {
    let told = serde_json::json!({ "tell": "scanning", "base": BASE, "drive": s.pc.borrow().drives()[0], "whole": true, "quicker": quicker });
    s.page.hear(serde_json::from_value(told).unwrap());
    s.page.hear(Told::Progress { bytes: 180 << 30, files: 412_000 });
}

#[test]
fn a_slow_scan_offers_the_quicker_way() {
    const FASTER: &str = "This can go a lot faster";
    let looking = format!("Looking through {}", crate::scan::called(BASE));
    let mut s = scanned();
    slow(&mut s, true);
    s.run(3000.0);
    assert!(s.says(&looking) && !s.says(FASTER));
    s.run(3000.0);
    assert!(s.says(FASTER));
    s.press(ALL);
    assert!(s.pc.borrow().asked.contains(&format!("Quicker {{ drive: {BASE:?} }}")));
    s.run(200.0);
    // The same scan anew, which doesn't go back to the drives in between.
    assert!(s.says(&looking) && !s.says(FASTER) && !s.says("What do you want to look through?"));
    s.run(2500.0);
    assert!(s.page.scan.is_none() && s.says(GAMES));

    // Not if it makes no difference, and only once if Windows was told no.
    slow(&mut s, false);
    s.run(7000.0);
    assert!(s.says(&looking) && !s.says(FASTER));
    slow(&mut s, true);
    s.run(6000.0);
    assert!(s.says(FASTER));
    s.page.hear(Told::Admin { on: false, text: Some("Stowaway scans without administrator rights.".into()) });
    s.run(500.0);
    assert!(s.says(&looking) && !s.says(FASTER));
}

#[test]
#[ignore]
fn pictures_of_a_slow_scan() {
    let folder = folder();
    for colour in [Colour::Dark, Colour::Light] {
        let mut s = Stage::new(Settings { colour, ..Settings::default() }, (1200.0, 790.0), Some(1.0), TODAY);
        s.run(400.0);
        slow(&mut s, true);
        s.run(7000.0);
        s.keep(&folder.join(format!("slow-{}.png", word(colour))));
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
        s.press(DRIVE);
        s.run(420.0);
        keep(&mut s, "scanning");
        s.run(2600.0);
        keep(&mut s, "storage");
        if tree {
            return;
        }
        s.press(GAMES);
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

/// The map in every size, and the card.
#[test]
#[ignore]
fn pictures_of_the_map() {
    let folder = folder();
    let shot = |colour: Colour| {
        let mut s = with_tree(Some(1.5), colour);
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("map-{part}-{}.png", word(colour))));
        keep(&mut s, "whole");
        for name in ["Recording 3.mp4", here!("System32", "Frameworks"), here!("Baldurs Gate 3", "Steam")] {
            let at = block(&s, name);
            s.page.pointer_moves(Some(at));
            s.run(400.0);
            keep(&mut s, &format!("card-{name}"));
        }
        let line = s.page.ui.find_text("Users").unwrap().middle();
        s.page.pointer_moves(Some(line));
        s.run(700.0);
        keep(&mut s, "card-line");
        s.page.press(id(("small", "map only")));
        for n in 0..4 {
            s.run(85.0);
            keep(&mut s, &format!("grows-{n}"));
        }
        s.run(600.0);
        s.page.pointer_moves(None);
        s.run(300.0);
        keep(&mut s, "large");
    };
    std::thread::scope(|all| {
        for colour in [Colour::Dark, Colour::Light] {
            let shot = &shot;
            all.spawn(move || shot(colour));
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
        s.press(DRIVE);
        s.run(2800.0);
        s
    };
    let whole = (1200.0, 790.0);
    let boxes = |colour: Colour| {
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("box-{part}-{}.png", word(colour))));
        let mut s = scanned(Settings { colour, ..Settings::default() }, whole);
        s.menu(FILMS);
        s.run(500.0);
        keep(&mut s, "tags");
        s.key(Key::Escape);
        s.run(500.0);
        // More slabs than there is room for.
        s.press(FILMS);
        s.run(1600.0);
        keep(&mut s, "long");
        for _ in 0..6 {
            s.key(Key::Down);
        }
        s.run(600.0);
        keep(&mut s, "long-down");
        s.key(Key::End);
        s.run(600.0);
        keep(&mut s, "long-end");
        s.key(Key::Escape);
        s.run(900.0);
        s.press(GAMES);
        s.run(1600.0);
        s.page.pointer_menu(s.page.slab(GAME[1]).unwrap());
        s.run(500.0);
        keep(&mut s, "slab-menu");
        s.key(Key::Escape);
        s.run(300.0);
        for name in [GAME[0], "Content"] {
            s.press(name);
            s.run(1500.0);
        }
        s.press(here!("media", "Paks"));
        for n in 0..4 {
            s.run(90.0);
            keep(&mut s, &format!("opens-{n}"));
        }
        for _ in 0..4 {
            s.run(1200.0);
            s.key(Key::Escape);
        }
        s.run(900.0);
        s.press(SAFE);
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
        s.press(GAMES);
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
            s.press(GAMES);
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

/// What was deleted, on every page that shows it.
#[test]
#[ignore = "draws pictures"]
fn pictures_of_the_deleted() {
    let folder = folder();
    let delete = |s: &mut Stage, on: &str| {
        s.menu(on);
        s.run(400.0);
        s.press("Delete");
        s.run(900.0);
        s.press("Delete for good");
    };
    let scanned = |look: Look, colour: Colour| {
        let mut s = Stage::new(Settings { look, colour, ..Settings::default() }, (1200.0, 790.0), Some(1.0), TODAY);
        s.run(300.0);
        s.press(DRIVE);
        s.run(2800.0);
        s
    };
    let draw = |colour: Colour, look: Look| {
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("gone-{part}-{}.png", word(colour))));
        let mut s = scanned(look, colour);
        if matches!(look, Look::Tree) {
            for name in ["Users", "sam"] {
                s.press(name);
                s.key(Key::Right);
                s.run(400.0);
            }
            delete(&mut s, FILMS);
            s.run(2500.0);
            let at = s.page.ui.find_text(FILMS).unwrap().middle();
            s.page.pointer_moves(Some(at));
            s.run(600.0);
            return keep(&mut s, "tree");
        }
        s.press(GAMES);
        s.run(1500.0);
        delete(&mut s, GAME[1]);
        for n in 0..3 {
            s.run(300.0);
            keep(&mut s, &format!("inside-{n}"));
        }
        s.run(1500.0);
        keep(&mut s, "inside");
        s.key(Key::Escape);
        s.run(900.0);
        delete(&mut s, FILMS);
        s.run(2500.0);
        keep(&mut s, "stack");
        go(&mut s, "Search");
        s.page.typed("textures");
        s.run(900.0);
        let second = s.page.ui.find_text(&s.page.hits()[1].name).unwrap().middle();
        s.page.pointer_menu(second);
        s.run(400.0);
        s.press("Delete");
        s.run(900.0);
        s.press("Delete for good");
        s.run(2500.0);
        keep(&mut s, "search");
        go(&mut s, "Duplicates");
        keep(&mut s, "where");
        s.press("Look for duplicates");
        s.run(400.0);
        keep(&mut s, "comparing");
        s.run(2500.0);
        s.press("setup 3.exe");
        s.run(600.0);
        let bin = s.page.ui.rect(id(("small", ("toss copy", 1usize, 1usize)))).unwrap().middle();
        s.press_at(bin, 1);
        s.run(900.0);
        s.press("Delete for good");
        s.run(2500.0);
        keep(&mut s, "duplicates");
    };
    std::thread::scope(|all| {
        for colour in [Colour::Dark, Colour::Light] {
            for look in [Look::Explained, Look::Tree] {
                let draw = &draw;
                all.spawn(move || draw(colour, look));
            }
        }
    });
}

/// Whatever lies over a page of glass blurs what is under it. Drawing fails in
/// a test if it can't.
#[test]
fn what_lies_over_glass_blurs_the_page() {
    let scanned = |look: Look| {
        let mut s = Stage::new(Settings { look, colour: Colour::Dark, finish: Finish::Frosted, ..Settings::default() }, (1200.0, 790.0), Some(0.4), TODAY);
        s.run(300.0);
        s.press(DRIVE);
        s.run(2800.0);
        s
    };
    let explained = || {
        let mut s = scanned(Look::Explained);
        s.press(GAMES);
        s.run(600.0);
        s.menu(GAME[1]);
        s.run(300.0);
        s.press("Delete");
        s.run(400.0);
        s.press("Cancel");
        s.run(300.0);
        s.key(Key::Escape);
        s.run(400.0);
    };
    let tree = || {
        let mut s = scanned(Look::Tree);
        let at = block(&s, "Recording 1.mp4");
        s.page.pointer_moves(Some(at));
        s.run(600.0);
        s.page.pointer_menu(at);
        s.run(300.0);
        s.key(Key::Escape);
        s.run(300.0);
    };
    std::thread::scope(|all| [all.spawn(explained), all.spawn(tree)].map(|one| one.join().unwrap()));
}

#[test]
fn it_can_be_made_of_glass() {
    let mut s = stage();
    assert!(!s.page.ui.c.glass, "slate, unless somebody wants something else");
    go(&mut s, "Settings");
    s.page.ui.scroll_to(id("main"), 560.0);
    s.run(600.0);
    for (name, glass) in [("Frosted glass", true), ("Slate", false)] {
        s.press(name);
        s.run(500.0);
        assert_eq!(s.page.ui.c.glass, glass, "{name}");
        assert_eq!(matches!(s.page.settings.finish, Finish::Frosted), glass, "{name}");
    }
}

/// The pages made of frosted glass, with something behind the window.
#[test]
#[ignore = "draws pictures"]
fn pictures_of_the_frosted() {
    let folder = folder();
    let scanned = |look: Look, colour: Colour| {
        let mut s = Stage::new(Settings { look, colour, finish: Finish::Frosted, ..Settings::default() }, (1200.0, 790.0), Some(1.0), TODAY);
        s.page.ui.scene = true;
        s.run(300.0);
        s.press(DRIVE);
        s.run(2800.0);
        s
    };
    let draw = |colour: Colour, look: Look| {
        let keep = |s: &mut Stage, part: &str| s.keep(&folder.join(format!("glass-{part}-{}.png", word(colour))));
        let mut s = scanned(look, colour);
        if matches!(look, Look::Tree) {
            let at = block(&s, "Recording 1.mp4");
            s.page.pointer_moves(Some(at));
            s.run(600.0);
            keep(&mut s, "tree");
            s.page.pointer_menu(at);
            s.run(600.0);
            return keep(&mut s, "menu");
        }
        keep(&mut s, "storage");
        s.press(GAMES);
        for n in 0..3 {
            s.run(70.0);
            keep(&mut s, &format!("opens-{n}"));
        }
        s.run(1500.0);
        keep(&mut s, "inside");
        s.menu(GAME[1]);
        s.run(400.0);
        s.press("Delete");
        s.run(900.0);
        keep(&mut s, "asks");
        s.press("Delete for good");
        s.run(2500.0);
        s.key(Key::Escape);
        s.run(900.0);
        keep(&mut s, "gone");
        go(&mut s, "Search");
        s.page.typed("recording");
        s.run(900.0);
        keep(&mut s, "search");
        go(&mut s, "Duplicates");
        s.press("Look for duplicates");
        s.run(2500.0);
        keep(&mut s, "duplicates");
        go(&mut s, "Free up space");
        s.run(600.0);
        keep(&mut s, "space");
        go(&mut s, "Settings");
        s.run(600.0);
        keep(&mut s, "settings");
        s.page.ui.scroll_to(id("main"), 560.0);
        s.run(600.0);
        keep(&mut s, "settings-2");
    };
    std::thread::scope(|all| {
        for colour in [Colour::Dark, Colour::Light] {
            for look in [Look::Explained, Look::Tree] {
                let draw = &draw;
                all.spawn(move || draw(colour, look));
            }
        }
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
        s.press(DRIVE);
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
        s.press(SAFE);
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
        s.press(FILMS);
        s.run(700.0);
        let film = block(&s, "Recording 4.mp4");
        s.page.pointer_moves(Some(film));
        s.run(500.0);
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

/// The games are opened, looked at and closed again, thirty pictures a second.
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
    let name = s.page.ui.find_text(GAMES).unwrap().middle();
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
    let second = s.page.ui.find_text(GAME[1]).unwrap().middle();
    let first = s.page.ui.find_text(GAME[0]).unwrap().middle();
    glide(&mut s, &mut shoot, game, first, 14);
    for _ in 0..8 {
        s.step(EACH);
        shoot(&mut s, first, false, EACH);
    }
    glide(&mut s, &mut shoot, first, second, 10);
    for _ in 0..10 {
        s.step(EACH);
        shoot(&mut s, second, false, EACH);
    }
    shoot(&mut s, second, false, 1300.0);
    s.key(Key::Escape);
    for _ in 0..20 {
        s.step(EACH);
        shoot(&mut s, second, false, EACH);
    }
    glide(&mut s, &mut shoot, second, rest, 14);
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
        for (i, text) in ["See what is filling up your computer,", "and what you can delete."].iter().enumerate() {
            line(g, l, text, Font::new(21.0, 30.0), (3.0, 156.0 + i as f32 * 30.0), c.soft);
        }
        const X: f32 = 548.0;
        const A: f32 = 112.0;
        let parts = [
            (c.safe, 22.0, "Safe to delete", "Comes back when needed"),
            (c.yours, 74.0, "Your call", "Games, videos, downloads"),
            (c.keep, 34.0, "Leave alone", "What the system needs"),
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
    for (name, words) in [("download", "Download for Windows"), ("download-mac", "Download for Mac")] {
        draw(name, BUTTON, &|g, l, c| {
            let text = l.shape(words, Font { weight: 600, ..Font::new(16.0, 22.0) }, None, Wrap::Cut, Side::Left, &vec![]);
            let left = (BUTTON.0 - text.w - 30.0) / 2.0;
            g.fill(&Rect::new(0.0, 0.0, BUTTON.0, BUTTON.1), 8.0, c.press);
            g.icon(icons::DOWN, &Rect::new(left, 14.0, 20.0, 20.0), c.press_ink, None);
            g.letters(&text, (left + 30.0, 13.0), c.press_ink);
        });
    }
}

/// What stands for the app on a Mac, where icons are tiles. Drawn like `cover`.
#[test]
#[ignore]
fn pictures_of_the_icon() {
    const SHARP: f32 = 4.0;
    const TILE: (f32, f32) = (25.0, 206.0);
    let folder = folder();
    for (on, ground) in [("black", Paint::hex(0)), ("white", Paint::WHITE)] {
        let mut g = Gfx::for_picture((1024, 1024), SHARP).unwrap();
        g.begin(ground);
        let (at, a) = TILE;
        for i in 0..64 {
            // Lighter at the top, a line at a time inside the tile.
            let part = i as f32 / 63.0;
            g.layer(1.0, Some((&Rect::new(at, at, a, a), 46.0)));
            g.fill(&Rect::new(at, at + a * i as f32 / 64.0, a, a / 64.0 + 0.5), 0.0, Paint::hex(0x36414b).mix(Paint::hex(0x1a2026), part));
            g.unlayer();
        }
        const A: f32 = 70.0;
        let parts: [(u32, f32, f32); 4] = [(0x8dbba0, 25.0, 0.0), (0x74879a, 25.0, 3.0), (0xb09c6c, 27.0, -3.0), (0xa9685c, 28.0, 0.0)];
        let mut tops = vec![];
        let mut y = 79.0;
        for part in &parts {
            tops.push(y);
            y += part.1 + 2.0;
        }
        slate::shadow(&mut g, (128.0, y - 4.0), A * 0.9);
        for (i, (colour, thick, aside)) in parts.iter().enumerate().rev() {
            let cut = Cut { a: A - aside.abs() / 2.0, thick: *thick, colour: Paint::hex(*colour), seed: i as u32 + 5, glow: 0.02 };
            slate::slab(&mut g, (128.0 + aside, tops[i]), cut);
        }
        g.end().unwrap();
        super::demo::keep(&g, &folder.join(format!("icon-{on}.png")));
    }
}
