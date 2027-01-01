//! Which folders grew or shrank since the last scan.

use super::bits::*;
use super::{At, Page, icons};
use crate::scan::called;
use crate::app::Ask;
use crate::ui::el::{El, Place, Track, blank, col, id, row, space, text};
use crate::ui::motion::{LONG, Play, Pose};
use crate::ui::text::Font;
use std::time::{SystemTime, UNIX_EPOCH};

fn ago(time: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let hours = now.saturating_sub(time) as f64 / 3600.0;
    if hours < 1.0 {
        "less than an hour ago".into()
    } else if hours < 36.0 {
        format!("{} ago", count(hours.round() as u64, "hour"))
    } else {
        format!("{} ago", count((hours / 24.0).round() as u64, "day"))
    }
}

impl Page {
    /// The bars fill when the page opens.
    pub(super) fn grow_changes(&mut self) {
        for i in 0..24usize {
            let of = id(("grew", i));
            self.ui.settle(of);
            self.ui.play(of, Play::new(Pose { wide: 0.0, ..Pose::STILL }, Pose::STILL).time(LONG * 1.5));
        }
    }

    pub(super) fn changes_page(&mut self) -> El {
        let c = self.ui.c;
        let title = text("What has changed", H1, c.ink);
        let Some(f) = self.found.clone().filter(|f| f.whole) else {
            let choose = self.button("choose drive", Look::Main, Some(icons::DRIVE), "Choose a drive").press(|page| {
                page.found = None;
                page.ask(Ask::Drives);
                page.go(At::Storage);
            });
            let first = col((text("Scan a whole drive first", H2, c.ink), p(here!("Folder sizes are remembered once a day, on this PC only.", "Folder sizes are remembered once a day, on this Mac only."), c.soft)));
            let note = "See which folders grew or shrank since the last time you scanned a drive.";
            return self.sheet((title, p(note, c.soft), wide(first, Some(choose), &c).above(18.0)));
        };
        if f.all && cfg!(windows) {
            let note = "What a scan as administrator finds isn't remembered, because other programs could read it. So there is nothing to compare it with.";
            return self.sheet((title, p(note, c.soft)));
        }
        let Some(since) = f.since else {
            let note = format!("This is the first scan of {} that Stowaway remembers. Scan it again another day to see what has grown.", called(&f.base));
            return self.sheet((title, p(note, c.soft)));
        };
        let (now, was) = f.changes.iter().fold((0, 0), |(now, was), change| (now + change.now, was + change.was));
        let sum = match f.changes.len() {
            0 => "Nothing changed by more than 50 MB.".to_string(),
            _ if now >= was => format!("Together these take up {} more.", size(now - was)),
            _ => format!("Together these take up {} less.", size(was - now)),
        };
        let line = format!("On {}, compared with {}. {sum}", called(&f.base), ago(since));
        let most = f.changes.iter().map(|change| change.now.abs_diff(change.was)).max().unwrap_or(0).max(1);
        let mut rows = vec![];
        for (i, change) in f.changes.iter().enumerate() {
            let of = id(("change", i));
            let more = change.now.abs_diff(change.was);
            let (sign, kind) = if change.now > change.was { ("+", c.yours) } else { ("−", c.safe) };
            let note = match (change.was, change.now) {
                (0, _) => "New".to_string(),
                (_, 0) => "Gone".into(),
                (was, now) => format!("{} before, {} now", size(was), size(now)),
            };
            let there = change.now > 0;
            let over = if there { self.ui.over(of) } else { 0.0 };
            let part = (more as f32 / most as f32).max(0.01);
            let bar = row((col(()).h(4.0).radius(2.0).back(kind).grows(part).id(id(("grew", i))), space().grows((1.0 - part).max(1e-4))));
            let name = col((one(name_of(&change.path), BOLD, c.ink), one(change.path.as_str(), Font::new(12.5, 17.0), c.soft)));
            let cells = (
                text(format!("{sign}{}", size(more)), figure(16.0, 24.0), c.ink).own(Place::Middle),
                name,
                text(note, LINE, c.soft).own(Place::Middle),
                blank(0.0, 4.0),
                bar.spans(2),
            );
            let row = col(cells).grid([Track::Px(96.0), Track::Share(1.0), Track::Fit]).gaps(2.0, 16.0).pads(9.0, 12.0, 9.0, 12.0).radius(8.0).back(c.raised.a(over)).id(of).ring(-2.0);
            rows.push(if there { row.tip(here!("Show in File Explorer", "Show in Finder")).press(move |page| page.ask(Ask::OpenChange { change: i })) } else { row });
        }
        let list = (!rows.is_empty()).then(|| panel(rows, &c).pad(6.0).above(16.0));
        self.sheet((title, p(line, c.soft), list))
    }
}
