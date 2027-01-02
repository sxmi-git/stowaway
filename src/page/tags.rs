//! What a right-click on anything with a path brings: showing where it is,
//! copying its path, deleting it, and tags. One of those is ready to be picked, or made up.
//! The program keeps them on this PC; nothing is written to the files.

use super::bits::{BODY, BOLD, Look, copied, copy_paths};
use super::{Page, icons, told};
use crate::app::{Ask, Thing};
use crate::explain::{Item, Verdict};
use crate::ui::Key;
use crate::ui::colour::{Colour, Slate};
use crate::ui::edit::Edit;
use crate::ui::el::{El, Field, Id, Place, Track, What, blank, col, drawn, icon, id, row, text};
use crate::ui::gfx::Gfx;
use crate::ui::motion::{Play, Pose, QUICK};
use crate::ui::shape::{Point, Rect};
use crate::ui::text::Font;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

/// What to do with something, and then what it is: the picture and the colour.
const READY: [(&str, &str, usize); 12] = [
    ("Check later", "clock", 2),
    ("Keep", "pin", 0),
    ("Can go", "bin", 1),
    ("Games", "game", 3),
    ("Apps", "app", 0),
    ("Photos", "photo", 5),
    ("Videos", "film", 4),
    ("Music", "music", 3),
    ("Documents", "doc", 2),
    ("School", "school", 1),
    ("Work", "case", 5),
    ("Backups", "copies", 4),
];

/// From here on they say what something is.
const WHAT: usize = 3;

fn ready(tag: &str) -> Option<usize> {
    READY.iter().position(|r| r.0.to_lowercase() == tag.to_lowercase())
}

/// The picture of a tag, unless somebody made it up.
fn picture(tag: &str) -> Option<&'static str> {
    ready(tag).map(|r| icons::named(READY[r].1))
}

/// The same word always has the same colour.
pub fn hue(tag: &str, c: &Slate) -> Colour {
    c.hues[ready(tag).map_or_else(|| tag.to_lowercase().chars().fold(7u32, |sum, c| sum.wrapping_mul(31).wrapping_add(c as u32)) as usize % 6, |r| READY[r].2)]
}

/// What was right-clicked.
#[derive(Clone)]
pub struct Tagged {
    pub name: String,
    pub paths: Vec<String>,
    pub what: Thing,
}

impl Tagged {
    /// Shows where it is. Several things are in several places.
    fn show(&self) -> Option<Ask> {
        Some(match &self.what {
            Thing::Item(item, path) => Ask::OpenItem { item: *item, path: path.unwrap_or(0) },
            Thing::Node(node) => Ask::OpenNode { node: node.clone() },
            Thing::Hits(at) => match at[..] {
                [at] => Ask::OpenHit { at, show: true },
                _ => return None,
            },
            Thing::Same(group, path) => Ask::OpenSame { group: *group, path: *path },
        })
    }

    /// Asks before it does anything, or says why this has to stay.
    fn delete(&self) -> Ask {
        match &self.what {
            Thing::Item(item, path) => Ask::DeleteItem { item: *item, path: *path },
            Thing::Node(node) => Ask::DeleteNode { node: node.clone() },
            Thing::Hits(at) => Ask::DeleteHits { at: at.clone() },
            Thing::Same(group, path) => Ask::DeleteSame { group: *group, path: *path },
        }
    }
}

/// The tags of each path, which is in lower case.
#[derive(Default)]
pub struct Tags {
    all: told::Tags,
}

impl Tags {
    pub fn of(&self, path: &str) -> &[String] {
        if self.all.is_empty() {
            return &[];
        }
        self.all.get(&path.to_lowercase()).map_or(&[], |words| words)
    }

    /// Those that all of these have.
    fn shared(&self, paths: &[String]) -> Vec<&String> {
        let [first, others @ ..] = paths else { return vec![] };
        self.of(first).iter().filter(|tag| others.iter().all(|path| self.of(path).contains(tag))).collect()
    }

    /// What somebody says these are: the tag for that, the last one if there are
    /// several, and its picture.
    pub fn says(&self, paths: &[String]) -> Option<(&'static str, &'static str)> {
        let last = self.shared(paths).into_iter().filter_map(|tag| ready(tag)).rfind(|r| *r >= WHAT)?;
        Some((READY[last].0, icons::named(READY[last].1)))
    }

    /// The kind and the picture that an item is shown with. One that nothing
    /// explains is as good as explained once somebody has said what it is, so a
    /// tagged game looks like every other game. It stays with them to decide:
    /// no tag makes anything safe to delete.
    pub fn look(&self, item: &Item) -> (Verdict, &'static str) {
        let plain = matches!(item.icon.as_str(), "folder" | "app");
        match (item.verdict, self.says(&item.paths)) {
            (Verdict::Unknown, Some((_, picture))) => (Verdict::Yours, picture),
            (Verdict::Yours, Some((_, picture))) if plain => (Verdict::Yours, picture),
            _ => (item.verdict, icons::named(&item.icon)),
        }
    }

    /// Every tag that something has, with how many things that is.
    fn uses(&self) -> Vec<(&String, usize)> {
        let mut uses: HashMap<&String, usize> = HashMap::new();
        self.all.values().flatten().for_each(|tag| *uses.entry(tag).or_default() += 1);
        let mut all: Vec<_> = uses.into_iter().collect();
        all.sort_by_key(|(tag, n)| (Reverse(*n), tag.to_lowercase()));
        all
    }

    /// The first tag of each path as a colour, for the map.
    pub fn colours(&self, c: &Slate) -> HashMap<String, Colour> {
        self.all.iter().filter_map(|(path, tags)| Some((path.clone(), hue(tags.first()?, c)))).collect()
    }
}

/// The box that a right-click opens.
pub struct Tagger {
    about: Tagged,
    /// Where the pointer was, and where that puts the box.
    at: Point,
    place: Option<Point>,
    typed: Rc<RefCell<Edit>>,
    /// The path was copied, or couldn't be.
    copied: Option<bool>,
    /// What had the keyboard before.
    back: Option<Id>,
}

const WIDE: f32 = 480.0;

impl Page {
    pub(super) fn got_tags(&mut self, all: told::Tags) {
        let looks = |page: &Page| page.found.iter().flat_map(|f| &f.items).map(|item| page.tags.look(item)).collect::<Vec<_>>();
        let before = looks(self);
        // A new one comes in beside the name.
        let was = std::mem::replace(&mut self.tags.all, all);
        let fresh = |path: &str, tag: &String| was.get(path).is_none_or(|had| !had.contains(tag));
        let new: Vec<Id> = self.tags.all.iter().flat_map(|(path, tags)| tags.iter().filter(|tag| fresh(path, tag)).map(move |tag| tag_id(path, tag))).take(200).collect();
        if self.tagger.is_some() {
            for of in new {
                self.ui.play(of, Play::new(Pose::moved(-5.0, 0.0).a(0.0), Pose::STILL));
            }
        }
        self.mark_map();
        if looks(self) != before {
            self.show_kinds();
        }
    }

    /// The tags beside a name.
    pub(super) fn tags_for(&self, paths: &[String]) -> Option<El> {
        let c = self.ui.c;
        let first = paths.first()?.to_lowercase();
        let all: Vec<El> = self.tags.shared(paths).into_iter().map(|tag| label(tag, &c).id(tag_id(&first, tag))).collect();
        (!all.is_empty()).then(|| row(all).gap(5.0))
    }

    pub(super) fn open_tagger(&mut self, about: Tagged, at: Point) {
        let back = self.tagger.take().map_or(self.ui.focused(), |old| old.back);
        self.tagger = Some(Tagger { about, at, place: None, typed: Rc::new(RefCell::new(Edit::new(32))), copied: None, back });
        self.ui.settle(id("tagger"));
        self.ui.play(id("tagger"), Play::new(Pose::moved(0.0, -6.0).a(0.0), Pose::STILL));
        self.ui.focus(id("own tag"));
    }

    pub(super) fn close_tagger(&mut self) {
        let Some(old) = self.tagger.take() else { return };
        self.ui.settle(id("tagger"));
        self.ui.leave(id("tagger"), id("window"), Play::new(Pose::STILL, Pose::moved(0.0, 6.0).a(0.0)).time(QUICK));
        if let Some(back) = old.back {
            self.ui.focus(back);
        }
        self.ui.stale();
    }

    /// Opens the folder it is in, and that is all somebody wanted here.
    fn show_tagged(&mut self) {
        if let Some(ask) = self.tagger.as_ref().and_then(|tagger| tagger.about.show()) {
            self.ask(ask);
            self.close_tagger();
        }
    }

    fn delete_tagged(&mut self) {
        if let Some(ask) = self.tagger.as_ref().map(|tagger| tagger.about.delete()) {
            self.ask(ask);
            self.close_tagger();
        }
    }

    /// Says for a moment that it worked, and goes.
    fn copy_tagged(&mut self) {
        let Some(tagger) = &mut self.tagger else { return };
        let done = copy_paths(&tagger.about.paths);
        tagger.copied = Some(done);
        self.ui.stale();
        if done {
            let typed = Rc::downgrade(&tagger.typed);
            let gone = move |page: &mut Page| {
                // Unless it is about something else by now, or somebody went on.
                if page.tagger.as_ref().is_some_and(|now| now.copied.is_some() && Rc::downgrade(&now.typed).ptr_eq(&typed)) {
                    page.close_tagger();
                }
            };
            self.ui.later(700.0, Rc::new(gone));
        }
    }

    /// Those that are ready are always in the same place. Made-up ones come
    /// after them, the ones used most first.
    fn tag_choices(&self, tagger: &Tagger) -> Vec<(String, bool)> {
        let held: Vec<&[String]> = tagger.about.paths.iter().map(|path| self.tags.of(path)).collect();
        let mut all: Vec<&str> = READY.iter().map(|r| r.0).collect();
        for tag in held.iter().copied().flatten().chain(self.tags.uses().into_iter().map(|u| u.0)) {
            if !all.iter().any(|a| a.to_lowercase() == tag.to_lowercase()) {
                all.push(tag);
            }
        }
        let typed = tagger.typed.borrow().text().trim().to_lowercase();
        let on = |tag: &str| !held.is_empty() && held.iter().all(|words| words.iter().any(|w| w.to_lowercase() == tag.to_lowercase()));
        all.into_iter().filter(|tag| tag.to_lowercase().contains(&typed)).take(20).map(|tag| (tag.to_string(), on(tag))).collect()
    }

    fn give_tag(&mut self, tag: &str, on: bool) {
        if let Some(tagger) = &mut self.tagger {
            tagger.copied = None;
            let what = tagger.about.what.clone();
            self.ask(Ask::Tag { what, tag: tag.to_string(), on });
        }
    }

    /// Gives the tag that was typed.
    fn give_own_tag(&mut self) {
        let Some(typed) = self.tagger.as_ref().map(|t| t.typed.clone()) else { return };
        let word = typed.borrow().text().trim().to_string();
        if !word.is_empty() {
            self.give_tag(&word, true);
            typed.borrow_mut().set("");
        }
        self.ui.focus(id("own tag"));
    }

    fn tagger_keys(&mut self, key: Key) -> bool {
        let Some(tagger) = &self.tagger else { return false };
        let own = id("own tag");
        let typing = self.ui.focused() == Some(own);
        let empty = tagger.typed.borrow().text().trim().is_empty();
        let choices: Vec<Id> = self.tag_choices(tagger).iter().map(|(tag, _)| choice_id(tag)).collect();
        // The rows, as they can be seen.
        let first: Vec<Id> = tagger.about.show().map(|_| show_id()).into_iter().chain([copy_id(), delete_id()]).collect();
        let rows: Vec<Vec<Id>> = [first].into_iter().chain(choices.chunks(3).map(<[Id]>::to_vec)).chain([vec![own]]).collect();
        let last = rows.len() - 1;
        let place = |of: Id| rows.iter().enumerate().find_map(|(y, row)| Some((y, row.iter().position(|id| *id == of)?)));
        let (y, x) = self.ui.focused().and_then(place).unwrap_or((last, 0));
        let (y, x) = match key {
            Key::Escape => {
                self.close_tagger();
                return true;
            }
            // With nothing typed it does what comes first in the box.
            Key::Enter if typing && empty => {
                self.show_tagged();
                return true;
            }
            Key::Enter if typing => {
                self.give_own_tag();
                return true;
            }
            Key::Delete if !typing || empty => {
                self.delete_tagged();
                return true;
            }
            Key::Down if typing => (0, 0),
            Key::Down => (y + 1, x),
            Key::Up => (y.saturating_sub(1), x),
            Key::Right if !typing && x + 1 < rows[y].len() => (y, x + 1),
            Key::Right if !typing => ((y + 1).min(last), 0),
            Key::Left if !typing && x == 0 && y > 0 => (y - 1, rows[y - 1].len() - 1),
            Key::Left if !typing => (y, x.saturating_sub(1)),
            _ => return false,
        };
        let to = rows[y][x.min(rows[y].len() - 1)];
        self.ui.focus_seen(to);
        self.ui.reveal(to);
        true
    }

    pub(super) fn tag_box(&mut self) -> Option<El> {
        let tagger = self.tagger.as_ref()?;
        let c = self.ui.c;
        let (name, at, place, typed) = (tagger.about.name.clone(), tagger.at, tagger.place, tagger.typed.clone());
        let (several, copied_it) = (tagger.about.paths.len() > 1, tagger.copied);
        let about = tagger.about.paths.first().filter(|_| !several).cloned();
        let shows = tagger.about.show().is_some();
        let choices: Vec<El> = self.tag_choices(tagger).into_iter().map(|(tag, on)| self.tag_choice(tag, on)).collect();
        let show = shows.then(|| {
            let el = self.button(SHOW, Look::Main, Some(icons::FOLDER), here!("Show in File Explorer", "Show in Finder"));
            el.along(Place::Middle).grow().press(Page::show_tagged)
        });
        let mut copy = self.button(COPY, Look::Plain, Some(icons::COPIES), copied(copied_it, several)).along(Place::Middle).press(Page::copy_tagged);
        // So that nothing moves when it says that it did.
        copy = copy.least(if several { 124.0 } else { 116.0 }, 0.0);
        copy.tip = about;
        let toss = self.button(DELETE, Look::Risk, Some(icons::BIN), if several { "Delete all" } else { "Delete" });
        let toss = toss.along(Place::Middle).tip("Or press Delete").press(Page::delete_tagged);
        let add = self.button("add tag", Look::Plain, None, "Add").pads(5.0, 12.0, 5.0, 12.0).press(Page::give_own_tag);
        let focused = self.ui.focused() == Some(id("own tag"));
        let field = El::new(What::Field(Field { edit: typed, font: BODY, hint: "Or type your own", colours: (c.ink, c.soft, c.press) }))
            .id(id("own tag"))
            .h(33.0)
            .pads(6.0, 10.0, 6.0, 9.0)
            .back(if c.glass { c.panel } else { c.ground })
            .border(if focused { c.press } else { c.edge })
            .radius(7.0)
            .stops(true)
            .ring(-2.0)
            .grow();
        let mut el = col((
            text(name, BOLD, c.ink).cut().margins(0.0, 6.0, 8.0, 6.0),
            row((show, copy, toss)).gap(8.0),
            col(()).h(1.0).back(c.edge).margins(12.0, 0.0, 9.0, 0.0),
            col(choices).grid(vec![Track::Share(1.0); 3]).gaps(3.0, 5.0),
            row((field, add)).gap(8.0).above(10.0).across(Place::Middle),
        ))
        .w(WIDE)
        .pad(12.0)
        .back(c.sheet)
        .border(c.edge)
        .lip(c.lip)
        .radius(10.0)
        .frosts()
        .when(!c.glass, |el| el.shadow(2.0, 6.0, Colour::hex(0).a(0.18)).shadow(14.0, 38.0, Colour::hex(0).a(0.26)))
        .most(WIDE, self.ui.size.1 - 16.0)
        .scrolls()
        .whole()
        .id(id("tagger"))
        .modal()
        .keys(|page, key, _| page.tagger_keys(key));
        // Beside the pointer, and never past the edge of the window.
        let (x, y) = place.unwrap_or_else(|| {
            let (_, h) = el.measure(&mut self.ui.letters, WIDE, true);
            let (width, height) = self.ui.size;
            let y = if at.1 + h + 10.0 > height { (at.1 - h).min(height - h - 8.0) } else { at.1 + 2.0 };
            ((at.0 + 2.0).min(width - WIDE - 8.0).max(8.0), y.max(8.0))
        });
        if let Some(tagger) = &mut self.tagger {
            tagger.place = Some((x, y));
        }
        Some(el.pin(Some(y), None, None, Some(x)))
    }

    fn tag_choice(&mut self, tag: String, on: bool) -> El {
        let c = self.ui.c;
        let of = choice_id(&tag);
        let kind = hue(&tag, &c);
        let over = self.ui.over(of).max(self.ui.lit(of) as u8 as f32);
        let back = if on { kind.a(0.24 + 0.10 * over) } else { c.ink.a(0.08 * over) };
        let sign = match picture(&tag) {
            Some(path) => icon(path, 17.0, c.ink.mix(kind, 0.78)).margins(0.0, 9.0, 0.0, 0.0),
            None => blank(10.0, 10.0).radius(3.0).back(kind).margins(0.0, 12.0, 0.0, 4.0),
        };
        let tick = on.then(|| {
            drawn(11.0, 10.0, move |g: &mut Gfx, r: Rect| {
                let (x, y) = r.middle();
                g.lines(&[(x - 5.7, y - 0.8), (x - 1.4, y + 3.5), (x + 5.7, y - 3.6)], 2.0, c.ink);
            })
            .margins(0.0, 2.0, 0.0, 6.0)
        });
        let name = text(tag.as_str(), BODY, c.ink).cut().grow();
        row((sign, name, tick))
            .id(of)
            .across(Place::Middle)
            .pads(6.0, 8.0, 6.0, 7.0)
            .radius(7.0)
            .back(back)
            .ring(-2.0)
            .press(move |page| page.give_tag(&tag, !on))
    }

    /// One for each tag that something has, with how many things that is, to
    /// search for.
    pub(super) fn tag_chips(&mut self) -> Vec<El> {
        let mut all: Vec<(String, usize)> = self.tags.uses().into_iter().map(|(tag, n)| (tag.clone(), n)).collect();
        all.sort_by_key(|(tag, _)| ready(tag).unwrap_or(READY.len()));
        all.truncate(14);
        all.into_iter()
            .map(|(tag, n)| {
                let lower = tag.to_lowercase();
                let words = if tag.contains(char::is_whitespace) { format!("tag:\"{lower}\"") } else { format!("tag:{lower}") };
                let sign = picture(&tag);
                self.chip(tag, words, Some((sign, n)))
            })
            .collect()
    }
}

const SHOW: &str = "show tagged";
const COPY: &str = "copy tagged";
const DELETE: &str = "delete tagged";

fn show_id() -> Id {
    id(("button", SHOW))
}

fn copy_id() -> Id {
    id(("button", COPY))
}

fn delete_id() -> Id {
    id(("button", DELETE))
}

fn tag_id(path: &str, tag: &str) -> Id {
    id(("tag", path, tag))
}

fn choice_id(tag: &str) -> Id {
    id(("ready", tag.to_lowercase()))
}

fn label(tag: &str, c: &Slate) -> El {
    let kind = hue(tag, c);
    row((
        picture(tag).map(|path| icon(path, 12.0, c.ink).margins(0.0, 5.0, 0.0, -1.0)),
        text(tag, Font::new(11.5, 18.0), c.ink).cut(),
    ))
    .across(Place::Middle)
    .pads(0.0, 5.5, 0.0, 6.0)
    .most(150.0, 18.0)
    .radius(5.0)
    .back(c.panel.mix(kind, 0.24))
    .border(kind.a(0.5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::colour::LIGHT;

    #[test]
    fn several_things_share_only_what_all_have() {
        let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let tags = Tags { all: HashMap::from([(r"c:\a".into(), words(&["Games", "mine"])), (r"c:\b".into(), words(&["mine"]))]) };
        assert_eq!(tags.shared(&words(&[r"C:\A"])), ["Games", "mine"]);
        assert_eq!(tags.shared(&words(&[r"C:\A", r"C:\B"])), ["mine"]);
        assert!(tags.shared(&words(&[r"C:\A", r"C:\none"])).is_empty() && tags.shared(&[]).is_empty());
        assert_eq!(tags.uses()[0], (&"mine".to_string(), 2));
        assert_eq!(tags.colours(&LIGHT)[r"c:\a"], LIGHT.hues[3]);
    }

    #[test]
    fn a_tag_says_what_something_is() {
        let item = |verdict: &str, icon: &str| -> Item {
            let of = serde_json::json!({ "name": "a", "verdict": verdict, "size": 1, "files": 1, "paths": [r"C:\A"], "what": "", "if_deleted": "",
                "how": "", "icon": icon, "tool": null, "pattern": "", "compress": false, "delete": false });
            serde_json::from_value(of).unwrap()
        };
        let look = |words: &[&str], verdict: &str, icon: &str| {
            let tags = Tags { all: HashMap::from([(r"c:\a".into(), words.iter().map(|w| w.to_string()).collect())]) };
            tags.look(&item(verdict, icon))
        };
        let game = icons::named("game");
        assert_eq!(look(&["games"], "unknown", "folder"), (Verdict::Yours, game));
        assert_eq!(look(&["Music", "Check later", "Games"], "unknown", "web"), (Verdict::Yours, game), "the last one that says what it is");
        assert_eq!(look(&["Games"], "yours", "app"), (Verdict::Yours, game));
        // What to do with it and made-up words don't say what it is.
        assert_eq!(look(&["Can go", "Keep", "mine"], "unknown", "folder"), (Verdict::Unknown, icons::FOLDER));
        // An explanation knows better, and nothing becomes safe or stops being so.
        assert_eq!(look(&["Games"], "yours", "film"), (Verdict::Yours, icons::named("film")));
        assert_eq!(look(&["Games"], "keep", "system"), (Verdict::Keep, icons::named("system")));
        assert_eq!(look(&["Games"], "safe", "app"), (Verdict::Safe, icons::named("app")));
    }

    #[test]
    fn a_word_keeps_its_colour() {
        assert_eq!(hue("games", &LIGHT), hue("Games", &LIGHT));
        assert_eq!(hue("My own", &LIGHT), hue("my own", &LIGHT));
        for (_, picture, colour) in READY {
            assert!(colour < 6 && (picture == "folder" || icons::named(picture) != icons::FOLDER));
        }
    }
}
