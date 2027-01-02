//! Files with exactly the same contents.

use super::bits::*;
use super::tags::Tagged;
use super::told::Dupes;
use super::{Page, icons};
use crate::app::{Ask, Thing};
use crate::scan::Drive;
use crate::ui::el::{El, Place, col, icon, id, row, text};
use crate::ui::motion::{Curve, LONG, QUICK};
use crate::ui::text::{Font, Wrap};
use std::collections::{BTreeSet, HashSet};

#[derive(Default)]
pub struct Copies {
    pub working: bool,
    /// The names are read, and now files are compared.
    pub comparing: bool,
    pub bytes: u64,
    pub files: u64,
    /// How much there is to compare, once that is known.
    pub goal: u64,
    /// Where to look, by letter. All of them if nothing is chosen.
    only: BTreeSet<String>,
    same: Option<Dupes>,
    /// Where that was found.
    of: BTreeSet<String>,
    /// How often it has looked.
    looks: u32,
    /// Which groups are open, by the first path in them.
    open: HashSet<String>,
    /// Which were deleted: the group, and the number in there.
    gone: HashSet<(usize, usize)>,
}

impl Copies {
    /// Marks what was deleted: the group of each, and its number in there.
    pub fn gone(&mut self, gone: &[(usize, usize)]) {
        let Some(same) = &mut self.same else { return };
        for (g, n) in gone {
            let Some(group) = same.groups.get(*g).filter(|group| *n < group.paths.len()) else { continue };
            let left = (0..group.paths.len()).filter(|n| !self.gone.contains(&(*g, *n))).count();
            if self.gone.insert((*g, *n)) && left > 1 {
                same.extra = same.extra.saturating_sub(group.size);
            }
        }
    }

    /// Looks there as well, or not any more. Without any it is all of them, and
    /// so it is with every one.
    fn toggle(&mut self, letter: &str, all: usize) {
        if !self.only.remove(letter) {
            self.only.insert(letter.to_string());
        }
        if self.only.len() >= all {
            self.only.clear();
        }
    }
}

impl Page {
    pub(super) fn got_dupes(&mut self, dupes: Dupes) {
        self.copies.working = dupes.more;
        self.copies.comparing = dupes.more;
        self.copies.same = (dupes.total > 0 || !dupes.stopped).then_some(dupes);
    }

    fn look_for_copies(&mut self) {
        let copies = &mut self.copies;
        (copies.working, copies.comparing, copies.same) = (true, false, None);
        (copies.bytes, copies.files, copies.goal) = (0, 0, 0);
        (copies.of, copies.looks) = (copies.only.clone(), copies.looks + 1);
        copies.open.clear();
        copies.gone.clear();
        self.ask(Ask::Dupes { drives: self.copies.only.iter().cloned().collect() });
        self.ui.stale();
    }

    pub(super) fn copies_page(&mut self) -> El {
        let c = self.ui.c;
        let note = here!(
            "Finds files of 1 MB and up with exactly the same contents, whatever they are called. Windows' own files are left out.",
            "Finds files of 1 MB and up with exactly the same contents, whatever they are called. Those of macOS and inside apps are left out."
        );
        let mut all = vec![text("Duplicates", H1, c.ink), p(note, c.soft)];
        if self.copies.working {
            let goal = self.copies.goal;
            let line = match (self.copies.comparing, self.copies.files) {
                (true, _) if goal > 0 => format!("Comparing files, {} of {} read.", size(self.copies.bytes.min(goal)), size(goal)),
                (true, _) => "Picking out the files that could be the same.".into(),
                (_, 0) => "Reading the names on your drives.".into(),
                (_, files) => format!("Reading names, {} so far.", count(files, "file")),
            };
            let part = (self.copies.comparing && goal > 0).then(|| {
                let part = (self.copies.bytes as f64 / goal as f64).min(1.0) as f32;
                let part = self.ui.ease(id(("copies read", self.copies.looks)), part, 200.0, Curve::Even);
                bar(8.0, part, c.ground, c.press).above(10.0)
            });
            let stop = self.button("stop copies", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop));
            let same = self.copies.same.clone();
            let so_far = same.as_ref().map(|same| p(format!("{} is in extra copies so far. Stop keeps what was found.", size(same.extra)), c.soft).above(8.0));
            all.push(wide(col((p(line, c.ink), part, so_far)).grow(), Some(stop), &c).above(18.0));
            all.extend(same.map(|same| self.groups(&same)));
            return self.sheet(all);
        }
        let drives = self.drives.clone().unwrap_or_default();
        // One that was pulled out can't be looked through.
        self.copies.only.retain(|letter| drives.iter().any(|d| d.letter == *letter));
        let only = self.copies.only.clone();
        // What is there is about other drives than those that are chosen now.
        let same = self.copies.same.clone().filter(|_| self.copies.of == only);
        let found = same.as_ref().filter(|same| same.total > 0);
        let title = match &same {
            None => match (only.len(), drives.iter().find(|d| only.contains(&d.letter))) {
                (1, Some(d)) => format!("Only {} is searched", d.name()),
                (n @ 2.., _) => format!("{n} drives are searched"),
                _ => "Every drive is searched".to_string(),
            },
            Some(same) if same.total == 0 => "No duplicates were found".into(),
            Some(same) if same.stopped => format!("{} is in the extra copies found so far", size(same.extra)),
            Some(same) => format!("{} is in extra copies", size(same.extra)),
        };
        let note = if found.is_some() {
            "Programs and games often need their own copy. Photos, videos and downloads are the ones to look at."
        } else {
            "Only files that could be the same are read, so the more copies there are, the longer it takes."
        };
        let (look, words) = match &same {
            None => (Look::Main, "Look for duplicates"),
            Some(same) if same.stopped => (Look::Main, "Carry on"),
            _ => (Look::Plain, "Look again"),
        };
        let start = self.button("copies", look, None, words).press(Page::look_for_copies);
        let where_to = (drives.len() > 1).then(|| self.where_to(&drives));
        let mut head = vec![wide(col((text(title, H2, c.ink), p(note, c.soft))), Some(start), &c)];
        head.extend(where_to);
        all.push(col(head).above(18.0));
        all.extend(found.map(|same| self.groups(same)));
        self.sheet(all)
    }

    fn groups(&mut self, same: &Dupes) -> El {
        let c = self.ui.c;
        let groups: Vec<El> = (0..same.groups.len()).filter_map(|g| self.group(same, g)).collect();
        let rest = (same.total > same.groups.len())
            .then(|| text(format!("Showing the largest {} of {}.", same.groups.len(), number(same.total as u64)), LINE, c.soft).pad(14.0));
        col((panel(groups, &c).pad(6.0), rest)).above(16.0)
    }

    /// The drives to look through: all of them, or any that are chosen.
    fn where_to(&mut self, drives: &[Drive]) -> El {
        let c = self.ui.c;
        let only = self.copies.only.clone();
        let mut all = vec![text("Look on", LINE, c.soft).wrap(Wrap::Cut).margins(0.0, 4.0, 0.0, 2.0)];
        all.push(self.pill("all drives", only.is_empty(), None, "All drives").press(|page| {
            page.copies.only.clear();
            page.ui.stale();
        }));
        let n = drives.len();
        for d in drives {
            let letter = d.letter.clone();
            let pill = self.pill(("drive", &d.letter), only.contains(&d.letter), Some(icons::DRIVE), &d.name());
            all.push(pill.press(move |page| {
                page.copies.toggle(&letter, n);
                page.ui.stale();
            }));
        }
        row(all).wraps().gap(8.0).across(Place::Middle).above(12.0)
    }

    /// One of several things that can be chosen together.
    fn pill(&mut self, of: impl std::hash::Hash, on: bool, picture: Option<&'static str>, words: &str) -> El {
        let of = id(("pill", of));
        let c = self.ui.c;
        let over = self.ui.over(of);
        let on = self.ui.ease(id((of, "on")), on as u8 as f32, QUICK, Curve::Ease);
        let ink = c.ink.mix(c.press_ink, on);
        row((picture.map(|path| icon(path, 15.0, ink)), text(words, LINE, ink).wrap(Wrap::Cut)))
            .id(of)
            .gap(7.0)
            .across(Place::Middle)
            .pads(5.0, 12.0, 5.0, 12.0)
            .radius(7.0)
            .back(c.panel.mix(c.raised, over).mix(c.press, on))
            .border(c.edge.mix(c.soft, over).mix(c.press, on))
    }

    fn group(&mut self, same: &Dupes, g: usize) -> Option<El> {
        let c = self.ui.c;
        let group = &same.groups[g];
        let gone = |n: usize| self.copies.gone.contains(&(g, n));
        let left: Vec<&String> = group.paths.iter().enumerate().filter(|(n, _)| !gone(*n)).map(|(_, path)| path).collect();
        let none = left.is_empty();
        let first = *left.first().or(group.paths.first().as_ref())?;
        let several = left.len() > 1;
        let key = group.paths.first()?.clone();
        let of = id(("group", &key));
        let open = self.copies.open.contains(&key);
        let over = self.ui.over(of);
        let part = self.ui.ease(id((of, "open")), open as u8 as f32, LONG, Curve::Travel);
        let note = match left.len() {
            0 => format!("{DELETED}, was {}", size(group.size)),
            1 => "Only this copy is left".into(),
            n => format!("{n} copies of {}", size(group.size)),
        };
        let red = self.ui.ease(id((of, "gone")), none as u8 as f32, LONG, Curve::Ease);
        let extra = several.then(|| text(size(group.size * (left.len() as u64 - 1)), figure(14.0, 21.0), c.ink));
        let name = col((one(name_of(first), BOLD, c.ink.mix(c.gone, red)).struck(red), one(note, Font::new(12.5, 17.0), c.soft.mix(c.gone, red))));
        let head = row((name.grow(), extra)).id(of).gap(16.0).across(Place::Middle).pads(8.0, 12.0, 8.0, 12.0).radius(8.0).back(c.raised.a(over)).ring(-2.0).press(move |page| {
            if !page.copies.open.remove(&key) {
                page.copies.open.insert(key.clone());
            }
            page.ui.stale();
        });
        let body = (part > 0.0).then(|| {
            let lines: Vec<El> = group.paths.iter().enumerate().map(|(n, path)| self.copy(g, n, path, several)).collect();
            let mut body = col(lines).pads(2.0, 12.0, 12.0, 12.0);
            let wide = self.sheet_width() - 14.0;
            let (_, natural) = body.measure(&mut self.ui.letters, wide, true);
            col(body).h(natural * part).clips().alpha(part)
        });
        Some(col((head, body)).radius(8.0).back(c.raised.a(part)))
    }

    fn copy(&mut self, g: usize, n: usize, path: &str, several: bool) -> El {
        let c = self.ui.c;
        let of = id(("copy", path));
        // While more of them come in, they aren't in their places yet.
        if self.copies.working {
            return row(one(path, SMALL, c.soft)).across(Place::Middle).pads(2.0, 0.0, 2.0, 0.0).least(0.0, 26.0);
        }
        let gone = self.copies.gone.contains(&(g, n));
        let red = self.ui.ease(id((of, "gone")), gone as u8 as f32, LONG, Curve::Ease);
        if gone {
            let name = one(path, SMALL, c.soft.mix(c.gone, red)).struck(red);
            return row((name, text(DELETED, SMALL, c.gone.a(red)).wrap(Wrap::Cut))).gap(8.0).across(Place::Middle).pads(2.0, 0.0, 2.0, 0.0).least(0.0, 26.0);
        }
        let on = self.ui.on(of);
        let name = super::bits::path(path, SMALL, if on { c.ink } else { c.soft })
            .underlined(on)
            .id(of)
            .shrink()
            .tip(here!("Show in File Explorer", "Show in Finder"))
            .press(move |page| page.ask(Ask::OpenSame { group: g, path: n }));
        let toss = several.then(|| {
            self.small(("toss copy", g, n), icons::BIN, (24.0, 22.0, 15.0), c.ink, c.panel.mix(c.risk, 0.3))
                .tip("Delete this one")
                .press(move |page| page.ask(Ask::DeleteSame { group: g, path: n }))
        });
        let tagged = Tagged { name: name_of(path).into(), paths: vec![path.into()], what: Thing::Same(g, n) };
        row((name, self.tags_for(&tagged.paths), toss))
            .gap(8.0)
            .across(Place::Middle)
            .pads(2.0, 0.0, 2.0, 0.0)
            .least(0.0, 26.0)
            .menu(move |page, at| page.open_tagger(tagged.clone(), at))
    }
}

#[cfg(test)]
mod tests {
    use super::super::told::Same;
    use super::*;

    #[test]
    fn what_was_deleted_is_no_longer_extra() {
        let paths = ["a", "b", "c"].map(String::from).to_vec();
        let mut copies = Copies { same: Some(Dupes { groups: vec![Same { size: 10, paths }], total: 1, extra: 20, ..Default::default() }), ..Default::default() };
        let mut extra = |gone: &[(usize, usize)]| {
            copies.gone(gone);
            copies.same.as_ref().unwrap().extra
        };
        // Twice the same one, and one that isn't there.
        assert_eq!((extra(&[(0, 1), (0, 1), (4, 0), (0, 9)]), extra(&[(0, 0)]), extra(&[(0, 2)])), (10, 0, 0));
    }

    #[test]
    fn choosing_every_drive_is_all_of_them() {
        let mut copies = Copies::default();
        let mut toggle = |letter: &str| {
            copies.toggle(letter, 3);
            copies.only.iter().cloned().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(["D:", "C:", "D:", "D:", "E:"].map(&mut toggle), ["D:", "C: D:", "C:", "C: D:", ""]);
        assert_eq!(["E:", "E:"].map(toggle), ["E:", ""]);
    }
}
