//! Deleting: asks first, shows how far it is, and takes what is gone off the
//! page. What may be deleted is decided in `src/delete.rs`, not here.

use super::bits::*;
use super::told::{Deleted, Doomed};
use super::{Page, icons};
use crate::app::Ask;
use crate::ui::Key;
use crate::ui::colour::Colour;
use crate::ui::el::{El, Place, col, id, layers, row, text};
use crate::ui::motion::{Curve, Play, Pose, QUICK, SOON};
use crate::ui::text::Font;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    /// Finding out how much it is.
    Measuring,
    /// It can't be deleted here.
    Refused,
    Asking,
    /// Being deleted, for good or not.
    Running { bin: bool },
}

pub struct Asking {
    about: Doomed,
    step: Step,
    pub bytes: u64,
    files: u64,
}

impl Asking {
    pub fn progress(&mut self, bytes: u64, files: u64) {
        (self.bytes, self.files) = (bytes, files);
    }

    pub fn runs(&self) -> bool {
        matches!(self.step, Step::Running { .. })
    }

    /// How much has to go.
    pub fn all(&self) -> u64 {
        self.about.bytes
    }
}

impl Page {
    pub(super) fn doomed(&mut self, about: Doomed) {
        self.questions += 1;
        let measuring = about.files.is_none() && about.problem.is_none();
        if !measuring || self.asking.is_some() {
            return self.show_question(about);
        }
        // Usually the answer follows at once, and then this would only flash.
        let mine = self.questions;
        self.ui.later(
            180.0,
            Rc::new(move |page| {
                if page.questions == mine {
                    page.show_question(about.clone());
                }
            }),
        );
    }

    fn show_question(&mut self, about: Doomed) {
        let step = match (&about.problem, about.files) {
            (Some(_), _) => Step::Refused,
            (_, None) => Step::Measuring,
            _ => Step::Asking,
        };
        if self.asking.is_none() {
            for part in ["asked", "asked shade"] {
                self.ui.settle(id(part));
            }
            self.ui.play(id("asked"), Play::new(Pose::moved(0.0, 10.0).a(0.0), Pose::STILL));
            self.ui.play(id("asked shade"), Play::appear());
        }
        self.close_tagger();
        self.step_to(step, about);
    }

    fn step_to(&mut self, step: Step, about: Doomed) {
        if self.asking.is_some() {
            self.ui.play(id("asked more"), Play::appear());
        }
        let first = match step {
            Step::Asking if about.bin => "to bin",
            Step::Running { .. } => "stop deleting",
            _ => "leave it",
        };
        self.ui.focus(id(("button", first)));
        self.asking = Some(Asking { about, step, bytes: 0, files: 0 });
        self.ui.stale();
    }

    pub(super) fn close_question(&mut self) {
        // One that is about to be shown isn't.
        self.questions += 1;
        if self.asking.take().is_none() {
            return;
        }
        for part in ["asked", "asked shade", "asked more"] {
            self.ui.settle(id(part));
        }
        let away = |to: Pose| Play::new(Pose::STILL, to).time(QUICK);
        self.ui.leave(id("asked shade"), id("window"), away(Pose::GONE).curve(Curve::Out));
        self.ui.leave(id("asked"), id("window"), away(Pose::moved(0.0, 6.0).a(0.0)));
        self.ui.blur();
    }

    /// Leaves everything as it is.
    pub(super) fn dismiss(&mut self) {
        match self.asking.as_ref().map(|asking| asking.step) {
            None | Some(Step::Running { .. }) => return,
            Some(Step::Measuring) => self.ask(Ask::Stop),
            Some(_) => self.ask(Ask::Forget),
        }
        self.close_question();
    }

    fn run_delete(&mut self, bin: bool) {
        let Some(about) = self.asking.as_ref().filter(|a| a.step == Step::Asking).map(|a| a.about.clone()) else { return };
        self.step_to(Step::Running { bin }, about);
        self.say("");
        self.ask(Ask::Delete { bin });
    }

    pub(super) fn deleted(&mut self, told: Deleted) {
        self.close_question();
        self.say(outcome(&told));
        self.copies.gone(&told.copies);
        self.hits_gone(&told.gone);
        if let (Some(new), Some(mut old)) = (told.found, self.found.as_deref().cloned()) {
            // Not everything about a scan is told again.
            let new = *new;
            old = super::told::Found { since: old.since, all: old.all, changes: old.changes, ..new };
            let found = Rc::new(old);
            self.found = Some(found.clone());
            self.recut(&found, &told.cuts);
            self.pop_after(&told.cuts);
        }
        self.seek(false);
    }

    pub(super) fn question(&mut self) -> Option<El> {
        let asking = self.asking.as_ref()?;
        let (step, about, bytes, files) = (asking.step, asking.about.clone(), asking.bytes, asking.files);
        let c = self.ui.c;
        let what = if about.many == 1 { format!("“{}”", name_of(about.paths.first().map_or("", |p| p))) } else { count(about.many as u64, "thing") };
        let title = match step {
            Step::Refused => {
                let mut letters = what.chars();
                letters.next().map_or(String::new(), |first| format!("{}{} can't be deleted here", first.to_uppercase(), letters.as_str()))
            }
            Step::Running { bin: true } => here!("Moving to the Recycle Bin", "Moving to the Trash").into(),
            Step::Running { bin: false } => "Deleting".into(),
            _ if about.contents => format!("Empty {what}?"),
            _ if about.copy => format!("Delete this copy of {what}?"),
            _ => format!("Delete {what}?"),
        };
        let mut all = vec![path(title, Font { size: 20.0, line: 27.0, ..H2 }, c.ink)];
        if !matches!(step, Step::Running { .. }) {
            let mut lines: Vec<El> = about.paths.iter().map(|path| one(path.as_str(), SMALL, c.soft)).collect();
            if about.many > about.paths.len() {
                lines.push(one(format!("and {} more", number((about.many - about.paths.len()) as u64)), SMALL, c.soft));
            }
            all.push(col(lines).above(5.0));
        }
        let note = |words: &str| p(words, c.ink).above(12.0).selectable();
        let mut more = vec![];
        let some = match step {
            Step::Refused => {
                more.push(note(about.problem.as_deref().unwrap_or_default()));
                vec![self.button("leave it", Look::Main, None, "OK").press(Page::dismiss)]
            }
            Step::Measuring => {
                let line = match (files, about.copy) {
                    (1.., _) => format!("{} so far, {}.", count(files, "file"), size(bytes)),
                    (_, true) => "Checking that another copy is the same.".into(),
                    _ => "Adding up what is in it.".into(),
                };
                more.push(note(&line).ink(c.soft));
                vec![self.button("leave it", Look::Plain, None, "Cancel").press(Page::dismiss)]
            }
            Step::Asking => {
                let many = about.files.unwrap_or(0);
                let amount = (text(size(about.bytes), figure(27.0, 32.4), c.ink), (many != 1).then(|| p(count(many, "file"), c.soft)));
                more.push(row(amount).gap(10.0).above(12.0).across(Place::End));
                more.extend(about.notes.iter().map(|words| note(words)));
                if !about.contents {
                    more.extend(about.how.iter().map(|words| note(words)));
                }
                if about.copy {
                    more.push(note("Another copy with the same contents stays where it is."));
                }
                more.push(
                    note(if about.bin {
                        here!(
                            "From the Recycle Bin you can still get it back. The space comes free when the bin is emptied.",
                            "From the Trash you can still get it back. The space comes free when the Trash is emptied."
                        )
                    } else {
                        here!("The Recycle Bin can't take this, so it can only be deleted for good.", "There is no Trash on that drive, so this can only be deleted for good.")
                    })
                    .ink(c.soft),
                );
                let mut some = vec![];
                if about.bin {
                    some.push(self.button("to bin", Look::Main, Some(icons::BIN), here!("Move to Recycle Bin", "Move to Trash")).press(|page| page.run_delete(true)));
                }
                some.push(self.button("for good", Look::Risk, None, "Delete for good").press(|page| page.run_delete(false)));
                some.push(self.button("leave it", Look::Plain, None, "Cancel").press(Page::dismiss));
                some
            }
            Step::Running { bin } => {
                // The bin takes something whole, so there is nothing to count.
                let goal = if bin { 0 } else { about.files.unwrap_or(0) };
                if goal > 1 {
                    let part = self.ui.ease(id(("deleted", self.questions)), (files as f32 / goal as f32).min(1.0), SOON, Curve::Even);
                    more.push(bar(8.0, part, c.ground, c.press).above(16.0));
                }
                let line = match (goal, files) {
                    (_, 0) => here!("Windows is working on it.", "macOS is working on it.").into(),
                    (0, _) => format!("{} moved.", count(files, "thing")),
                    _ => format!("{} of {} done.", count(files, "file"), number(goal)),
                };
                more.push(note(&line).ink(c.soft));
                vec![self.button("stop deleting", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop))]
            }
        };
        more.push(buttons(some).above(22.0));
        all.push(col(more).id(id("asked more")));

        let wide = (self.ui.size.0 - 48.0).min(500.0);
        let el = raise(col(all).pads(22.0, 24.0, 24.0, 24.0).back(c.sheet), &c).scrolls().frosts();
        let el = self.grown(id("asked high"), el, wide, self.ui.size.1 - 48.0).id(id("asked")).whole().own(Place::Middle);
        let shade = col(()).back(Colour::hex(0x0c1218).a(0.45)).id(id("asked shade"));
        let keys = |page: &mut Page, key: Key, _| {
            if key == Key::Escape {
                page.dismiss();
            }
            key == Key::Escape
        };
        Some(layers((shade, el)).modal().id(id("asked layer")).keys(keys))
    }
}

/// One sentence for what happened and one for each reason something stayed.
fn outcome(r: &Deleted) -> String {
    let mut parts: Vec<String> = vec![];
    if r.stopped {
        parts.push("Stopped.".into());
    }
    if r.files > 0 || r.bytes > 0 || r.done {
        parts.push(if r.bin {
            format!(here!("Moved {} to the Recycle Bin. Empty it in Free up space to get the room back.", "Moved {} to the Trash. Empty it in Free up space to get the room back."), size(r.bytes))
        } else {
            format!("Deleted {} for good.", size(r.bytes))
        });
    } else if !r.stopped {
        parts.push("Nothing was deleted.".into());
    }
    let mut some = |n: usize, one: &str, many: &str| match n {
        0 => {}
        1 => parts.push(one.into()),
        _ => parts.push(format!("{} {many}", number(n as u64))),
    };
    some(
        r.in_use,
        "One thing is in use, so it stayed. Close the program it belongs to and try again.",
        "things are in use, so they stayed. Close the programs they belong to and try again.",
    );
    some(
        r.denied,
        here!("One thing can only be deleted by an administrator, so it stayed.", "macOS didn't allow one thing to be deleted, so it stayed."),
        here!("things can only be deleted by an administrator, so they stayed.", "things stayed, because macOS didn't allow it."),
    );
    some(
        r.no_bin,
        here!("The Recycle Bin had no room for it.", "The drive it is on has no Trash."),
        here!("things didn't fit in the Recycle Bin.", "things are on a drive without a Trash."),
    );
    some(r.other, "One thing couldn't be deleted.", "things couldn't be deleted.");
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_happened() {
        let told = |r: Deleted| outcome(&r);
        assert_eq!(told(Deleted::default()), "Nothing was deleted.");
        assert_eq!(told(Deleted { stopped: true, ..Default::default() }), "Stopped.");
        assert_eq!(told(Deleted { files: 3, bytes: 2 << 30, ..Default::default() }), "Deleted 2.0 GB for good.");
        let mixed = told(Deleted { bin: true, files: 1, bytes: 1 << 20, in_use: 1, denied: 1200, ..Default::default() });
        assert!(mixed.starts_with(here!("Moved 1.0 MB to the Recycle Bin.", "Moved 1.0 MB to the Trash.")) && mixed.contains("One thing is in use") && mixed.contains("1,200 things "));
    }
}
