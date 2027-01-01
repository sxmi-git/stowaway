//! Files with exactly the same contents.

use super::bits::*;
use super::tags::Tagged;
use super::told::Dupes;
use super::{Page, icons};
use crate::app::{Ask, Thing};
use crate::ui::el::{El, Place, col, id, row, text};
use crate::ui::motion::{Curve, LONG};
use crate::ui::text::Font;
use std::collections::HashSet;

#[derive(Default)]
pub struct Copies {
    pub working: bool,
    /// The names are read, and now files are compared.
    pub comparing: bool,
    pub bytes: u64,
    pub files: u64,
    same: Option<Dupes>,
    /// Which groups are open.
    open: HashSet<usize>,
}

impl Copies {
    /// Takes out what was deleted: the group of each, and its number in there.
    pub fn gone(&mut self, gone: &[(usize, usize)]) {
        let Some(same) = &mut self.same else { return };
        for (g, n) in gone {
            let Some(group) = same.groups.get_mut(*g).filter(|group| group.paths.get(*n).is_some_and(|p| !p.is_empty())) else { continue };
            if group.paths.iter().filter(|p| !p.is_empty()).count() > 1 {
                same.extra = same.extra.saturating_sub(group.size);
            }
            group.paths[*n].clear();
        }
    }
}

impl Page {
    pub(super) fn got_dupes(&mut self, dupes: Dupes) {
        (self.copies.working, self.copies.comparing) = (false, false);
        if !dupes.stopped {
            self.copies.same = Some(dupes);
            self.copies.open.clear();
        }
    }

    pub(super) fn copies_page(&mut self) -> El {
        let c = self.ui.c;
        let note = here!(
            "Finds files of 1 MB and up with exactly the same contents, whatever they are called. Windows' own files are left out.",
            "Finds files of 1 MB and up with exactly the same contents, whatever they are called. Those of macOS and inside apps are left out."
        );
        let mut all = vec![text("Duplicates", H1, c.ink), p(note, c.soft)];
        if self.copies.working {
            let line = match (self.copies.comparing, self.copies.files) {
                (true, _) => format!("Comparing files, {} read so far.", size(self.copies.bytes)),
                (_, 0) => "Reading the names on your drives.".into(),
                (_, files) => format!("Reading names, {} so far.", count(files, "file")),
            };
            let stop = self.button("stop copies", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop));
            all.push(wide(p(line, c.ink), Some(stop), &c).above(18.0));
            return self.sheet(all);
        }
        let same = self.copies.same.clone();
        let found = same.as_ref().filter(|same| same.total > 0);
        let title = match &same {
            None => "Every drive is searched".to_string(),
            Some(same) if same.total == 0 => "No duplicates were found".into(),
            Some(same) => format!("{} is in extra copies", size(same.extra)),
        };
        let note = if found.is_some() {
            "Programs and games often need their own copy. Photos, videos and downloads are the ones to look at."
        } else {
            "This reads the files that could be the same, so it can take a few minutes."
        };
        let (look, words) = if same.is_some() { (Look::Plain, "Look again") } else { (Look::Main, "Look for duplicates") };
        let start = self.button("copies", look, None, words).press(|page| {
            (page.copies.working, page.copies.comparing) = (true, false);
            (page.copies.bytes, page.copies.files) = (0, 0);
            page.ask(Ask::Dupes);
            page.ui.stale();
        });
        all.push(wide(col((text(title, H2, c.ink), p(note, c.soft))), Some(start), &c).above(18.0));
        if let Some(same) = found {
            let groups: Vec<El> = (0..same.groups.len()).filter_map(|g| self.group(same, g)).collect();
            all.push(panel(groups, &c).pad(6.0).above(16.0));
            if same.total > same.groups.len() {
                all.push(text(format!("Showing the largest {} of {}.", same.groups.len(), number(same.total as u64)), LINE, c.soft).pad(14.0));
            }
        }
        self.sheet(all)
    }

    fn group(&mut self, same: &Dupes, g: usize) -> Option<El> {
        let c = self.ui.c;
        let group = &same.groups[g];
        // Those that were deleted here have no path any more.
        let left: Vec<&String> = group.paths.iter().filter(|p| !p.is_empty()).collect();
        let first = *left.first()?;
        let several = left.len() > 1;
        let of = id(("group", g));
        let open = self.copies.open.contains(&g);
        let over = self.ui.over(of);
        let part = self.ui.ease(id((of, "open")), open as u8 as f32, LONG, Curve::Travel);
        let note = if several { format!("{} copies of {}", left.len(), size(group.size)) } else { "Only this copy is left".into() };
        let extra = several.then(|| text(size(group.size * (left.len() as u64 - 1)), figure(14.0, 21.0), c.ink));
        let name = col((one(name_of(first), BOLD, c.ink), one(note, Font::new(12.5, 17.0), c.soft)));
        let head = row((name.grow(), extra)).id(of).gap(16.0).across(Place::Middle).pads(8.0, 12.0, 8.0, 12.0).radius(8.0).back(c.raised.a(over)).ring(-2.0).press(move |page| {
            if !page.copies.open.remove(&g) {
                page.copies.open.insert(g);
            }
            page.ui.stale();
        });
        let body = (part > 0.0).then(|| {
            let lines: Vec<El> = group.paths.iter().enumerate().filter(|(_, p)| !p.is_empty()).map(|(n, path)| self.copy(g, n, path, several)).collect();
            let mut body = col(lines).pads(2.0, 12.0, 12.0, 12.0);
            let wide = self.sheet_width() - 14.0;
            let (_, natural) = body.measure(&mut self.ui.letters, wide, true);
            col(body).h(natural * part).clips().alpha(part)
        });
        Some(col((head, body)).radius(8.0).back(c.raised.a(part)))
    }

    fn copy(&mut self, g: usize, n: usize, path: &str, several: bool) -> El {
        let c = self.ui.c;
        let of = id(("copy", g, n));
        let on = self.ui.on(of);
        let name = super::bits::path(path, SMALL, if on { c.ink } else { c.soft })
            .underlined(on)
            .id(of)
            .shrink()
            .tip(here!("Show in File Explorer", "Show in Finder"))
            .press(move |page| page.ask(Ask::OpenSame { group: g, path: n }));
        let toss = several.then(|| {
            self.small(("toss copy", g, n), icons::BIN, (24.0, 22.0, 15.0), c.ink, c.panel.mix(c.keep, 0.3))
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
}
