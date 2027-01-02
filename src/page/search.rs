//! Searching every name on the drives.

use super::bits::*;
use super::tags::Tagged;
use super::told::{Hit, Hits};
use super::{At, Page, icons};
use crate::scan::{SEP, called};
use crate::app::{Ask, Thing};
use crate::query::Order;
use crate::ui::edit::Edit;
use crate::ui::el::{El, Field, Place, Track, What, blank, col, drawn, icon, id, row, text};
use crate::ui::motion::{Curve, LONG, Play, Pose, QUICK};
use crate::ui::shape::Point;
use crate::ui::text::{Font, Marks, Wrap};
use crate::ui::{BAR, Fresh, Key, Mods};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

type Spot = (u32, u32);

pub struct Find {
    text: Rc<RefCell<Edit>>,
    order: Order,
    back: bool,
    /// Goes up with every search, so that a late answer isn't shown.
    id: u64,
    /// When a search was sent that has no answer yet.
    waiting: Option<f64>,
    result: Option<Hits>,
    /// What was deleted of what was found. It stays for as long as the words do.
    gone: Vec<Hit>,
    /// What the shown result is for.
    shown: Option<(String, Order, bool)>,
    hint: Option<String>,
    picked: usize,
    /// Which results are selected, and where a selection made with Shift starts.
    chosen: HashSet<Spot>,
    from: usize,
    /// The drive whose names are being read.
    pub reading: String,
    pub tried: bool,
    help: bool,
    copied: Option<bool>,
    /// Which visit to the page this is.
    visit: u32,
}

impl Default for Find {
    fn default() -> Find {
        Find {
            text: Rc::new(RefCell::new(Edit::new(300))),
            order: Order::Size,
            back: true,
            id: 0,
            waiting: None,
            result: None,
            gone: vec![],
            shown: None,
            hint: None,
            picked: 0,
            chosen: HashSet::new(),
            from: 0,
            reading: String::new(),
            tried: false,
            help: false,
            copied: None,
            visit: 0,
        }
    }
}

const CHIPS: [(&str, &str); 10] = [
    ("Largest", ""),
    ("Over 1 GB", "size:>1gb"),
    ("Not changed for a year", "old:1y size:>100mb"),
    ("Changed this week", "dm:week"),
    ("Videos", "video:"),
    ("Pictures", "pic:"),
    ("Music", "audio:"),
    ("Documents", "doc:"),
    ("ZIP and disc files", "zip:"),
    ("Programs", "exe:"),
];
const HELP: [(&str, &str); 12] = [
    ("beach 2024", "both words, in any order"),
    ("\"beach 2024\"", "exactly that"),
    ("cat|dog", "either one"),
    ("!draft", "without that word"),
    ("*.psd", "* is any letters, ? is one"),
    ("ext:mp4;mkv", "these file types"),
    ("size:>1gb", "or size:10mb..50mb"),
    ("dm:week", "or dm:2024, dm:<2023-06"),
    ("old:6m", "not changed for 6 months"),
    ("path:downloads", "anywhere in the full path"),
    ("folder:", "only folders, or file: for only files"),
    ("tag:games", "tagged by you, with a right-click"),
];

/// How high a result is.
const ROW: f32 = 29.0;

/// The words of a search that stand for part of a name.
fn plain(text: &str) -> Vec<String> {
    let mut words = vec![];
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() || c == '|' {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        // Up to the next gap, but what is in quotes belongs together.
        let mut quoted = false;
        let end = rest.find(|c: char| {
            quoted ^= c == '"';
            !quoted && (c.is_whitespace() || c == '|')
        });
        let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        let special = word.starts_with('!') || word.contains(['*', '?', SEP]);
        let clean = word.replace('"', "").to_lowercase();
        if !special && (word.starts_with('"') || !word.contains(':')) && !clean.is_empty() {
            words.push(clean);
        }
    }
    words
}

/// Where in a name those words are.
fn marks(name: &str, words: &[String]) -> Marks {
    let letters: Vec<u16> = name.encode_utf16().collect();
    let lower: Vec<u16> = name.to_lowercase().encode_utf16().collect();
    // Some letters change length in lower case, so places wouldn't line up.
    if lower.len() != letters.len() {
        return vec![];
    }
    let mut on = vec![false; letters.len()];
    for word in words {
        let word: Vec<u16> = word.encode_utf16().collect();
        for at in 0..(lower.len() + 1).saturating_sub(word.len()) {
            if lower[at..].starts_with(&word) {
                on[at..at + word.len()].fill(true);
            }
        }
    }
    let mut out = vec![];
    let mut from = None;
    for (at, on) in on.into_iter().chain([false]).enumerate() {
        match (on, from) {
            (true, None) => from = Some(at as u32),
            (false, Some(start)) => {
                out.push((start, at as u32));
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Puts those that were deleted back among what there is now, where they belong.
fn with_gone(hits: &mut Vec<Hit>, gone: &[Hit], order: Order, back: bool) {
    let way = |a: &Hit, b: &Hit| {
        let way = match order {
            Order::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Order::Size => a.size.cmp(&b.size),
            Order::Date => a.time.cmp(&b.time),
        };
        if back { way.reverse() } else { way }
    };
    for old in gone {
        // Its number may belong to something else by now.
        if hits.iter().all(|hit| hit.at != old.at) {
            let at = hits.iter().position(|hit| way(hit, old).is_gt()).unwrap_or(hits.len());
            hits.insert(at, old.clone());
        }
    }
}

impl Page {
    // ---- Asking ---------------------------------------------------------------

    pub(super) fn open_search(&mut self) {
        self.find.visit += 1;
        self.focus_search();
        if !self.find.tried && self.scan.is_none() && !self.is_working() {
            self.find.tried = true;
            self.ask(Ask::IndexAll);
        }
        self.seek(false);
        self.beat(self.find.visit);
    }

    pub(super) fn focus_search(&mut self) {
        self.find.text.borrow_mut().select_all();
        self.ui.focus(id("find"));
    }

    /// Files come and go, so the same search is repeated while it is on screen.
    /// Not while one is still running, or a slow one would never get to answer.
    fn beat(&mut self, visit: u32) {
        self.ui.later(
            2000.0,
            Rc::new(move |page| {
                if page.at != At::Search || page.find.visit != visit {
                    return;
                }
                if page.find.waiting.is_none_or(|since| page.ui.now - since > 60_000.0) {
                    page.seek(true);
                }
                page.beat(visit);
            }),
        );
    }

    /// `again` is the same search once more, in case something has changed.
    pub(super) fn seek(&mut self, again: bool) {
        if self.at != At::Search {
            return;
        }
        let find = &mut self.find;
        find.id += 1;
        find.waiting = Some(self.ui.now);
        let ask = Ask::Search { id: find.id, text: find.text.borrow().text(), order: find.order, back: find.back, again };
        self.ask(ask);
    }

    pub(super) fn search_for(&mut self, words: &str) {
        self.find.text.borrow_mut().set(words);
        (self.find.order, self.find.back) = (Order::Size, true);
        self.go(At::Search);
    }

    /// Searches for something that is ready.
    fn use_words(&mut self, words: &str) {
        self.find.help = false;
        self.find.text.borrow_mut().set(words);
        self.seek(false);
        self.ui.focus(id("find"));
        self.ui.stale();
    }

    // ---- Answers --------------------------------------------------------------

    /// Some of what was found may have been deleted, here or on another page.
    pub(super) fn hits_gone(&mut self, paths: &[String]) {
        let Some(result) = &mut self.find.result else { return };
        for hit in result.hits.iter_mut().filter(|hit| !hit.gone) {
            let path = hit.path().to_lowercase();
            if paths.iter().any(|gone| crate::scan::within(&path, gone)) {
                hit.gone = true;
                self.find.chosen.remove(&hit.at);
                self.find.gone.push(hit.clone());
            }
        }
        self.pick_near();
    }

    /// Selects whatever is next to what was deleted, if nothing else is.
    fn pick_near(&mut self) {
        let hits = self.hits();
        let at = self.find.picked.min(hits.len().saturating_sub(1));
        if !self.find.chosen.is_empty() || hits.is_empty() {
            return;
        }
        if let Some(i) = (at..hits.len()).chain((0..at).rev()).find(|i| !hits[*i].gone) {
            let spot = hits[i].at;
            (self.find.picked, self.find.from) = (i, i);
            self.find.chosen.insert(spot);
        }
    }

    pub(super) fn got_hits(&mut self, mut new: Hits) {
        let find = &mut self.find;
        if new.id != find.id {
            return;
        }
        find.waiting = None;
        if new.same {
            return;
        }
        find.hint = new.hint.clone();
        if find.hint.is_some() {
            return;
        }
        let asked = (find.text.borrow().text(), find.order, find.back);
        let same = find.shown.as_ref() == Some(&asked);
        if find.shown.as_ref().is_some_and(|shown| shown.0 != asked.0) {
            find.gone.clear();
        }
        with_gone(&mut new.hits, &find.gone, asked.1, asked.2);
        let was = find.result.replace(new);
        let hits = find.result.as_ref().map_or(&[][..], |r| &r.hits);
        find.shown = Some(asked);
        if !same {
            (find.picked, find.from, find.copied) = (0, 0, None);
            find.chosen.clear();
            self.pick_near();
            return self.ui.scroll_to(id("hits"), 0.0);
        }
        // Something on the drive changed just now, so show what.
        let old: HashSet<Spot> = was.iter().flat_map(|r| &r.hits).map(|hit| hit.at).collect();
        let fresh: Vec<Spot> = hits.iter().map(|hit| hit.at).filter(|at| !old.contains(at)).collect();
        // Of what was selected, whatever is still there stays selected.
        let there: HashSet<Spot> = hits.iter().filter(|hit| !hit.gone).map(|hit| hit.at).collect();
        find.chosen.retain(|at| there.contains(at));
        find.picked = find.picked.min(hits.len().saturating_sub(1));
        self.pick_near();
        self.ui.glide(id("hit rows"), Fresh::Leave);
        for at in fresh.into_iter().take(60) {
            self.ui.play(id(("hit", at)), Play::new(Pose { flash: 1.0, ..Pose::STILL }, Pose::STILL).time(1200.0).curve(Curve::Out));
        }
    }

    fn status(&self) -> String {
        let find = &self.find;
        if let Some(hint) = &find.hint {
            return hint.clone();
        }
        let Some(r) = find.result.as_ref().filter(|r| find.reading.is_empty() || !r.bases.is_empty()) else {
            return if find.reading.is_empty() { String::new() } else { format!("Reading the names on {}.", find.reading) };
        };
        if r.bases.is_empty() {
            return "No drive has been read yet.".into();
        }
        let bytes = if r.bytes > 0 { format!(", {},", size(r.bytes)) } else { String::new() };
        let mut line = format!("{}{bytes} on {}.", count(r.total as u64, "thing"), r.bases.iter().map(|base| called(base)).collect::<Vec<_>>().join(" and "));
        let shown = r.hits.iter().filter(|hit| !hit.gone).count();
        if r.total > shown {
            line += &format!(" Showing the first {shown}.");
        }
        if !find.reading.is_empty() {
            line += &format!(" Still reading {}.", find.reading);
        }
        if r.missed {
            line += " A lot has changed since, so scan again to be sure.";
        }
        line
    }

    // ---- Selecting ------------------------------------------------------------

    pub(super) fn hits(&self) -> &[Hit] {
        self.find.result.as_ref().map_or(&[], |r| &r.hits)
    }

    pub(super) fn chosen_hits(&self) -> Vec<Hit> {
        self.hits().iter().filter(|hit| self.find.chosen.contains(&hit.at)).cloned().collect()
    }

    /// Selects a result: only that one, that one as well, or everything from the
    /// last one to here.
    fn pick_hit(&mut self, i: usize, mods: Mods) {
        let Some(at) = self.hits().get(i).filter(|hit| !hit.gone).map(|hit| hit.at) else { return };
        let (a, b) = if mods.shift { (self.find.from.min(i), self.find.from.max(i)) } else { (i, i) };
        let some: Vec<Spot> = self.hits()[a.min(i)..=b.min(self.hits().len() - 1)].iter().filter(|hit| !hit.gone).map(|hit| hit.at).collect();
        let find = &mut self.find;
        if !mods.shift {
            find.from = i;
        }
        if mods.ctrl && !mods.shift {
            if !find.chosen.contains(&at) {
                find.chosen.insert(at);
            } else if find.chosen.len() > 1 {
                find.chosen.remove(&at);
            }
        } else {
            find.chosen = some.into_iter().collect();
        }
        (find.picked, find.copied) = (i, None);
        self.ui.reveal_part(id("hits"), (i as f32 * ROW, (i + 1) as f32 * ROW), 0.0);
    }

    fn open_hit(&mut self, i: usize, show: bool) {
        if let Some(at) = self.hits().get(i).filter(|hit| !hit.gone).map(|hit| hit.at) {
            self.ask(Ask::OpenHit { at, show });
        }
    }

    fn delete_hits(&mut self) {
        let at: Vec<Spot> = self.chosen_hits().iter().map(|hit| hit.at).collect();
        if !at.is_empty() {
            self.ask(Ask::DeleteHits { at });
        }
    }

    fn copy_hits(&mut self) {
        let paths: Vec<String> = self.chosen_hits().iter().map(Hit::path).collect();
        self.find.copied = Some(copy_paths(&paths));
        self.ui.stale();
    }

    fn hit_keys(&mut self, key: Key, mods: Mods) -> bool {
        let last = self.hits().len().saturating_sub(1);
        let at = self.find.picked;
        let only = Mods { ctrl: false, ..mods };
        // Those that were deleted are passed over.
        let up = |from: usize| (0..=from.min(last)).rev().find(|i| self.hits().get(*i).is_some_and(|hit| !hit.gone));
        let down = |from: usize| (from..=last).find(|i| self.hits().get(*i).is_some_and(|hit| !hit.gone));
        let (above, below) = (at.checked_sub(1).and_then(up), down(at + 1).unwrap_or(at));
        let (far_up, far_down) = (down(at.saturating_sub(12)).unwrap_or(at), up(at + 12).unwrap_or(at));
        let (first, end) = (down(0).unwrap_or(at), up(last).unwrap_or(at));
        match key {
            Key::Up if above.is_none() && !mods.shift => self.focus_search(),
            Key::Up => self.pick_hit(above.unwrap_or(at), only),
            Key::Down => self.pick_hit(below, only),
            Key::PageUp => self.pick_hit(far_up, only),
            Key::PageDown => self.pick_hit(far_down, only),
            Key::Home => self.pick_hit(first, only),
            Key::End => self.pick_hit(end, only),
            Key::Delete => self.delete_hits(),
            Key::Enter => self.open_hit(at, mods.ctrl),
            Key::Space if mods.ctrl => self.pick_hit(at, mods),
            Key::Letter('A') if mods.ctrl => {
                self.find.from = 0;
                self.pick_hit(end, Mods { shift: true, ..only });
            }
            Key::Letter('C') if mods.ctrl => self.copy_hits(),
            _ => return false,
        }
        true
    }

    fn find_keys(&mut self, key: Key, mods: Mods) -> bool {
        match key {
            Key::Down if !self.hits().is_empty() => {
                self.ui.focus_seen(id("hit rows"));
                self.pick_hit(self.find.picked, Mods::default());
            }
            Key::Enter => self.open_hit(self.hits().iter().position(|hit| !hit.gone).unwrap_or(0), mods.ctrl),
            Key::Escape if !self.find.text.borrow().is_empty() => {
                self.find.text.borrow_mut().set("");
                self.seek(false);
            }
            _ => return false,
        }
        true
    }

    // ---- What it looks like ---------------------------------------------------

    /// Something ready to search for. `tag` has a picture and how many there are.
    pub(super) fn chip(&mut self, name: String, words: String, tag: Option<(Option<&'static str>, usize)>) -> El {
        let of = id(("chip", &words));
        let c = self.ui.c;
        let over = self.ui.over(of);
        let on = self.find.text.borrow().text().trim() == words;
        let on = self.ui.ease(id((of, "on")), on as u8 as f32, QUICK, Curve::Ease);
        let ink = c.ink.mix(c.press_ink, on);
        let sign = tag.map(|(picture, _)| match picture {
            Some(path) => icon(path, 14.0, ink).margins(0.0, 6.0, 0.0, -2.0),
            None => blank(8.0, 8.0).radius(3.0).back(super::tags::hue(&name, &c)).margins(0.0, 7.0, 0.0, 0.0),
        });
        let many = tag.map(|(_, n)| text(number(n as u64), LINE, c.soft.mix(c.press_ink.a(0.75), on)).margins(0.0, 0.0, 0.0, 6.0));
        row((sign, text(name, LINE, ink).wrap(Wrap::Cut), many))
            .id(of)
            .across(Place::Middle)
            .pads(4.0, 11.0, 4.0, 11.0)
            .radius(6.0)
            .back(c.panel.mix(c.press, on))
            .border(c.edge.mix(c.soft, over).mix(c.press, on))
            .press(move |page| page.use_words(&words))
    }

    pub(super) fn search_page(&mut self) -> El {
        let c = self.ui.c;
        let typing = self.ui.focused() == Some(id("find"));
        let field = El::new(What::Field(Field {
            edit: self.find.text.clone(),
            font: Font::new(17.0, 48.0),
            hint: "Search every file by name",
            colours: (c.ink, c.soft, c.press),
        }))
        .id(id("find"))
        .h(48.0)
        .grow()
        .stops(true)
        .unringed()
        .keys(|page, key, mods| page.find_keys(key, mods))
        .change(|page| page.seek(false));
        let helper = self.quiet("help", "How to search").press(|page| {
            page.find.help = !page.find.help;
            page.ui.settle(id("help"));
            page.ui.play(id("help"), Play::appear());
            page.ui.stale();
        });
        let finder = raise(row((icon(icons::SEARCH, 20.0, c.soft), field, helper)).back(c.panel), &c)
            .gap(12.0)
            .pads(0.0, 16.0, 0.0, 16.0)
            .across(Place::Middle)
            .when(typing, |el| el.border(c.press).lip(c.press));
        let ready: Vec<El> = CHIPS.iter().map(|(name, words)| self.chip(name.to_string(), words.to_string(), None)).collect();
        let mine = self.tag_chips();
        let mine = (!mine.is_empty()).then(|| row(mine).wraps().gap(7.0));
        let chips = col((row(ready).wraps().gap(7.0), mine)).gap(7.0).margins(12.0, 0.0, 12.0, 0.0);
        let middle = if self.find.help { self.help_box() } else { self.hits_box() };
        let foot = self.search_foot();
        col((finder, chips, middle, foot)).grow()
    }

    fn help_box(&mut self) -> El {
        let c = self.ui.c;
        let mut all = vec![];
        for (code, means) in HELP {
            let of = id(("help", code));
            let over = self.ui.over(of);
            all.push(
                col((text(code, BOLD, c.ink), text(means, Font::new(12.5, 21.0), c.soft)))
                    .id(of)
                    .pads(5.0, 8.0, 5.0, 8.0)
                    .radius(6.0)
                    .back(c.raised.a(over))
                    .press(move |page| page.use_words(code)),
            );
        }
        let all = col(all).grid([Track::Many(250.0)]).gaps(2.0, 14.0).pad(8.0).scrolls();
        let all = raise(all.back(c.panel), &c).id(id("help"));
        // The line below stays at the bottom.
        col(all.shrink()).grow().below(12.0)
    }

    fn hits_box(&mut self) -> El {
        let c = self.ui.c;
        const COLUMNS: [Track; 4] = [Track::Share(1.1), Track::Share(1.0), Track::Px(82.0), Track::Px(104.0)];
        let bar = if self.ui.scroll(id("hits")).overflows() { BAR } else { 0.0 };
        let heads = (
            self.hit_head("Name", Some((Order::Name, false)), false),
            self.hit_head("Folder", None, false),
            self.hit_head("Size", Some((Order::Size, true)), true),
            self.hit_head("Changed", Some((Order::Date, true)), true),
        );
        let head = col(heads).grid(COLUMNS).gap(14.0).h(32.0).pads(0.0, 14.0 + bar, 0.0, 14.0).back(c.raised).across(Place::Middle);
        let words = plain(&self.find.text.borrow().text());
        let n = self.hits().len();
        let seen = self.ui.seen(id("hits"), 0.0, ROW, n);
        // A few more, for those that travel into view.
        let seen = seen.start.saturating_sub(6)..(seen.end + 6).min(n);
        let hits: Vec<(usize, Hit)> = seen.clone().zip(self.hits()[seen].iter().cloned()).collect();
        let lit = self.ui.lit(id("hit rows"));
        let mut rows = vec![];
        for (i, hit) in hits {
            let of = id(("hit", hit.at));
            let on = self.find.chosen.contains(&hit.at);
            let back = if on { c.panel.mix(c.press, 0.26) } else if self.ui.on(of) { c.raised } else { c.raised.a(0.0) };
            let red = self.ui.ease(id((of, "gone")), hit.gone as u8 as f32, LONG, Curve::Ease);
            let (ink, soft, back) = (c.ink.mix(c.gone, red), c.soft.mix(c.gone, red), back.mix(c.gone.a(0.1), red));
            let name = row((
                icon(if hit.folder { icons::FOLDER } else { icons::DOC }, 16.0, soft),
                one(hit.name.as_str(), LINE, ink).struck(red).marks(if hit.gone { vec![] } else { marks(&hit.name, &words) }, c.press),
                if hit.gone { None } else { self.tags_for(&[hit.path()]) },
            ))
            .gap(8.0)
            .across(Place::Middle);
            let when = if hit.gone { DELETED.into() } else { day(hit.time) };
            let cells = (name, one(hit.place.as_str(), LINE, soft), one(size(hit.size), LINE, ink).right(), one(when, LINE, soft).right());
            let el = col(cells)
                .id(of)
                .grid(COLUMNS)
                .gap(14.0)
                .pads(0.0, 14.0, 0.0, 14.0)
                .across(Place::Middle)
                .back(back)
                .pin(Some(i as f32 * ROW), Some(0.0), None, Some(0.0))
                .h(ROW);
            if hit.gone {
                rows.push(el);
                continue;
            }
            rows.push(
                el.press(move |page| page.pick_hit(i, page.mods))
                    .twice(move |page| page.open_hit(i, false))
                    .stops(false)
                    // One that isn't selected becomes the only one, as in File
                    // Explorer.
                    .menu(move |page, at| page.tag_hit(i, at))
                    .when(lit && i == self.find.picked, |el| el.put(ring(&c, 0.0))),
            );
        }
        let rows = col(rows).id(id("hit rows")).h(n as f32 * ROW).stops(n > 0).unringed().keys(|page, key, mods| page.hit_keys(key, mods));
        let edge = col(()).h(1.0).back(c.edge);
        raise(col((head, edge, col(rows).id(id("hits")).scrolls().grow())).back(c.panel), &c).clips().grow().below(12.0)
    }

    fn tag_hit(&mut self, i: usize, at: Point) {
        let Some(hit) = self.hits().get(i).cloned() else { return };
        if !self.find.chosen.contains(&hit.at) {
            self.pick_hit(i, Mods::default());
        }
        self.ui.focus(id("hit rows"));
        let hits = self.chosen_hits();
        let name = if hits.len() > 1 { format!("{} things", hits.len()) } else { hit.name };
        self.open_tagger(Tagged { name, paths: hits.iter().map(Hit::path).collect(), what: Thing::Hits(hits.iter().map(|h| h.at).collect()) }, at);
    }

    /// The name of a column. Pressing one puts the results in that order.
    fn hit_head(&mut self, name: &'static str, order: Option<(Order, bool)>, right: bool) -> El {
        let c = self.ui.c;
        let Some((order, first)) = order else { return text(name, LINE, c.soft) };
        let of = id(("head", name));
        let on = self.find.order == order;
        let ink = if on || self.ui.on(of) { c.ink } else { c.soft };
        let sign = on.then(|| {
            let falls = self.find.back;
            drawn(8.0, 4.0, move |g, r| {
                let (top, low) = if falls { (r.y, r.bottom()) } else { (r.bottom(), r.y) };
                g.shape(&[(r.x, top), (r.right(), top), (r.x + r.w / 2.0, low)], ink);
            })
        });
        let el = row((text(name, LINE, ink).wrap(Wrap::Cut), sign)).id(of).gap(6.0).across(Place::Middle).own(Place::Middle).along(if right { Place::End } else { Place::Start });
        el.ring(-2.0).press(move |page| {
            let find = &mut page.find;
            find.back = if find.order == order { !find.back } else { first };
            find.order = order;
            page.seek(false);
        })
    }

    fn search_foot(&mut self) -> El {
        let c = self.ui.c;
        let many = self.find.chosen.len();
        let mut some = vec![];
        if !self.hits().is_empty() && many > 0 {
            let i = self.find.picked;
            let several = many > 1;
            let words = if several { format!("Delete {many} things") } else { "Delete".into() };
            some.push(self.button("delete hits", Look::Plain, Some(icons::BIN), words).tip("Or press Delete").press(Page::delete_hits));
            if !several {
                some.push(self.button("open hit", Look::Plain, None, "Open").press(move |page| page.open_hit(i, false)));
                some.push(self.button("show hit", Look::Plain, None, here!("Show in File Explorer", "Show in Finder")).press(move |page| page.open_hit(i, true)));
            }
            some.push(self.button("copy hits", Look::Plain, None, copied(self.find.copied, several)).press(Page::copy_hits));
            let save = self.button("save hits", Look::Plain, None, "Save this list").tip("Everything found, as a table for Excel");
            some.push(save.press(|page| {
                let (words, order, back) = (page.find.text.borrow().text(), page.find.order, page.find.back);
                page.ask(Ask::Export { text: words, order, back });
            }));
        }
        foot(one(self.status(), BODY, c.soft), some)
    }
}

/// The line under a list: what it says, and buttons for what is selected.
pub fn foot(line: El, some: Vec<El>) -> El {
    row((line, row(some).gap(10.0).across(Place::Middle))).gap(16.0).along(Place::Apart).across(Place::Middle).least(0.0, 36.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_words_in_a_search() {
        assert_eq!(plain("beach 2024"), ["beach", "2024"]);
        assert_eq!(plain("\"Beach 2024\" cat|dog"), ["beach 2024", "cat", "dog"]);
        assert!(plain("!no *.psd size:>1gb path:\"my docs\" ?x").is_empty() && plain(here!("a\\b", "a/b")).is_empty());
        assert_eq!(plain("\"a:b\" \""), ["a:b"]);
    }

    #[test]
    fn what_was_deleted_keeps_its_place() {
        let hit = |n: u32, size: u64| Hit { at: (1, n), name: format!("{n}"), place: String::new(), size, time: 0, folder: false, gone: false };
        let old = |n: u32, size: u64| Hit { gone: true, ..hit(n, size) };
        let mut hits = vec![hit(1, 90), hit(2, 50), hit(3, 10)];
        // The last of them has a number that something new was given.
        with_gone(&mut hits, &[old(4, 60), old(5, 5), old(3, 40)], Order::Size, true);
        let all: Vec<_> = hits.iter().map(|hit| (hit.at.1, hit.gone)).collect();
        assert_eq!(all, [(1, false), (4, true), (2, false), (3, false), (5, true)]);
        let mut hits = vec![hit(3, 10), hit(1, 90)];
        with_gone(&mut hits, &[old(4, 60)], Order::Size, false);
        assert_eq!(hits.iter().map(|hit| hit.at.1).collect::<Vec<_>>(), [3, 4, 1]);
    }

    #[test]
    fn marks_every_place() {
        let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(marks("Banana.txt", &words(&["an"])), [(1, 5)]);
        assert_eq!(marks("Zoë zoë", &words(&["zoë"])), [(0, 3), (4, 7)]);
        assert!(marks("İstanbul", &words(&["i"])).is_empty() && marks("a", &words(&["abc"])).is_empty());
    }
}
