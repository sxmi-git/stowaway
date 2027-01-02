//! Things that make room without deleting anything: moving, shrinking, and the
//! files that belong to Windows.

use super::bits::*;
use super::slate::{Slab, pile};
use super::told::Told;
use super::{At, Far, Page};
use crate::app::Ask;
use super::told::{Moved, Outcome};
use crate::scan::{called, drive_of};
use crate::system::Status;
#[cfg(windows)]
use crate::system::{self, Hibernation};
use crate::ui::colour::Colour;
use crate::ui::el::{Canvas, El, Now, Place, Track, canvas, col, id, row, space, text};
use crate::ui::gfx::{Gfx, Picture};
use crate::ui::motion::{Curve, LONG, Play};
use crate::ui::shape::Rect;
use crate::ui::text::Letters;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Job {
    #[default]
    Nothing,
    /// Working out what shrinking something would save, or what is in it.
    Aim,
    Measure,
    /// A box to choose a folder with is open.
    Pick,
    Shrink,
    Undo,
    Move,
    /// Windows is changing one of its own files.
    Windows,
}

#[derive(Clone, Copy, PartialEq)]
enum Done {
    Shrunk,
    Undone,
}

/// Folders to shrink.
#[derive(Default, Clone)]
pub struct Target {
    paths: Vec<String>,
    problem: Option<String>,
    outcome: Option<Outcome>,
    stopped: bool,
    done: Option<Done>,
}

/// A folder to move.
#[derive(Default, Clone)]
struct Mover {
    from: String,
    files: Option<u64>,
    bytes: u64,
    to: Option<String>,
    link: bool,
    /// Everybody who uses that drive can read what is on it.
    open: bool,
    problem: Option<String>,
    moved: Option<Moved>,
}

#[derive(Default)]
pub struct Space {
    tools: Option<Status>,
    pub target: Option<Target>,
    mover: Option<Mover>,
    pub working: Job,
    pub bytes: u64,
    pub files: u64,
    /// Leave a link behind when something moves.
    link: bool,
    /// Goes up with every job and every result, so that each has its own
    /// movement.
    serial: u32,
}

impl Space {
    pub fn far(&self, part: impl Fn(u64, u64) -> Far) -> Far {
        match self.working {
            Job::Shrink => part(self.bytes, self.target.as_ref().and_then(|t| t.outcome.as_ref()).map_or(0, |o| o.before)),
            Job::Move => part(self.bytes, self.mover.as_ref().map_or(0, |m| m.bytes)),
            Job::Undo => part(self.bytes, self.target.as_ref().and_then(|t| t.outcome.as_ref()).map_or(0, |o| o.before.min(o.after))),
            _ => Far::Nothing,
        }
    }
}

/// A pile of slabs that is only drawn again when it changes.
#[derive(Default)]
pub struct Pile {
    a: f32,
    slabs: Vec<Slab>,
    drawn: Option<(Picture, Vec<Slab>)>,
}

impl Canvas for Pile {
    fn draw(&mut self, g: &mut Gfx, _: &mut Letters, r: Rect, _: Now, _: &crate::ui::colour::Slate) -> bool {
        // The shadow reaches further than the pile.
        const MORE: f32 = 12.0;
        if self.drawn.as_ref().is_none_or(|(picture, slabs)| !picture.lives(g) || *slabs != self.slabs) {
            let (a, slabs) = (self.a, self.slabs.clone());
            let picture = g.picture(r.w + MORE * 2.0, r.h + MORE * 2.0, |g| pile(g, Rect::new(MORE, MORE, r.w, r.h), a, &slabs));
            self.drawn = picture.map(|picture| (picture, slabs));
        }
        if let Some((picture, _)) = &self.drawn {
            g.show(picture, &r.inset(-MORE), 1.0);
        }
        false
    }
}

/// How high the larger of two piles is.
const HIGH: f32 = 62.0;
const GB: f32 = (1u64 << 30) as f32;

impl Page {
    /// A small pile of slabs, `a` being half as wide as they are.
    pub(super) fn pile(&mut self, of: &'static str, (w, h): (f32, f32), a: f32, slabs: Vec<Slab>) -> El {
        let pile = self.piles.entry(of).or_default().clone();
        {
            let mut pile = pile.borrow_mut();
            (pile.a, pile.slabs) = (a, slabs);
        }
        canvas(pile).size(w, h)
    }

    // ---- Starting something -----------------------------------------------------

    /// Finds out what shrinking something would save.
    pub(super) fn aim(&mut self, ask: Ask) {
        (self.space.target, self.space.mover, self.space.working) = (None, None, Job::Aim);
        self.ask(ask);
        self.go(At::Space);
    }

    /// The same for moving a folder.
    pub(super) fn shift(&mut self, ask: Ask) {
        (self.space.mover, self.space.working) = (None, Job::Measure);
        self.ask(ask);
        self.go(At::Space);
    }

    fn begin(&mut self, job: Job, ask: Ask) {
        self.say("");
        let space = &mut self.space;
        (space.working, space.bytes, space.files) = (job, 0, 0);
        space.serial += 1;
        self.ask(ask);
        self.ui.stale();
    }

    /// A button that starts something, unless something is going on.
    fn starts(&mut self, of: &'static str, look: Look, words: impl Into<String>, job: Job, ask: impl Fn() -> Ask + 'static) -> El {
        let busy = self.is_working() || self.scan.is_some();
        self.button(of, look, None, words).off(busy).when(busy, |el| el.alpha(0.5)).press(move |page| page.begin(job, ask()))
    }

    // ---- What the program says --------------------------------------------------

    pub(super) fn space_hears(&mut self, told: Told) {
        let space = &mut self.space;
        match told {
            Told::Tools { status, problem } => {
                if space.tools.replace(status).is_none() {
                    for job in ["bin", "hibernation", "page"] {
                        self.ui.play(id(("job", job)), Play::appear());
                    }
                }
                if let Some(problem) = problem {
                    self.say(problem);
                }
            }
            Told::Target { paths, problem } => {
                space.working = if problem.is_some() { Job::Nothing } else { Job::Aim };
                space.target = Some(Target { paths, problem, ..Default::default() });
            }
            Told::Estimate { outcome } => self.shrunk(outcome, false, None),
            Told::Shrunk { outcome, stopped } => self.shrunk(outcome, stopped, Some(Done::Shrunk)),
            Told::Undone { outcome, stopped } => self.shrunk(outcome, stopped, Some(Done::Undone)),
            Told::MoveFrom { from, files, bytes, problem } => {
                space.working = if files.is_none() && problem.is_none() { Job::Measure } else { Job::Nothing };
                space.link = true;
                space.mover = Some(Mover { from, files, bytes: bytes.unwrap_or(0), problem, ..Default::default() });
            }
            Told::MoveTo { to, link, open, problem } => {
                let mover = space.mover.get_or_insert_default();
                (mover.to, mover.link, mover.open, mover.problem) = (to, link == Some(true), open == Some(true), problem);
                space.working = Job::Nothing;
            }
            Told::Moved { moved } => {
                space.mover.get_or_insert_default().moved = Some(moved);
                space.working = Job::Nothing;
            }
            _ => {}
        }
    }

    fn shrunk(&mut self, outcome: Outcome, stopped: bool, done: Option<Done>) {
        let space = &mut self.space;
        let paths = space.target.take().map(|target| target.paths).unwrap_or_default();
        space.target = Some(Target { paths, problem: None, outcome: Some(outcome), stopped, done });
        space.working = Job::Nothing;
        space.serial += 1;
    }

    // ---- What it looks like -----------------------------------------------------

    pub(super) fn space_page(&mut self) -> El {
        let c = self.ui.c;
        let mut jobs = vec![self.move_job()];
        if cfg!(windows) {
            jobs.push(self.shrink_job());
        }
        // What was just started from a scan comes first.
        if self.space.target.is_some() && self.space.mover.is_none() {
            jobs.reverse();
        }
        let tools = self.space.tools.clone();
        if let Some(t) = &tools {
            jobs.push(self.bin_job(t));
            #[cfg(windows)]
            jobs.extend(self.windows_jobs(t));
        }
        let columns = if self.ui.size.0 <= 960.0 { 2 } else { 3 };
        let note = cfg!(windows).then_some("The hibernation and page files belong to Windows, so it asks for permission before changing them.");
        self.sheet((
            text("Free up space", H1, c.ink),
            p("Nothing here happens until you press a button.", c.soft),
            col(jobs).grid(vec![Track::Share(1.0); columns]).gap(16.0).margins(20.0, 0.0, 14.0, 0.0),
            note.filter(|_| tools.is_some()).map(|note| p(note, c.soft)),
        ))
    }

    fn bin_job(&mut self, t: &Status) -> El {
        let note = if t.bin_items > 0 {
            format!(
                here!(
                    "Holds {} from all your drives. Emptying it can't be undone, so Windows asks you to confirm.",
                    "Holds {}. Emptying it can't be undone, so you are asked to confirm."
                ),
                count(t.bin_items, "deleted item")
            )
        } else {
            t.closed_bin().unwrap_or("It's empty.").into()
        };
        let empty = (t.bin_items > 0).then(|| self.starts("empty bin", Look::Plain, here!("Empty the Recycle Bin", "Empty the Trash"), Job::Windows, || Ask::EmptyBin));
        self.job("bin", here!("Recycle Bin", "Trash"), self.ui.c.yours, t.bin_size, &note, empty.into_iter().collect())
    }

    #[cfg(windows)]
    fn windows_jobs(&mut self, t: &Status) -> [El; 2] {
        let note = match t.hibernation {
            Hibernation::Full => {
                "Windows saves memory to this file when the PC hibernates, and for fast start-up. The smaller version keeps fast start-up but not hibernation."
            }
            Hibernation::Reduced => "This is the smaller version. Fast start-up works, hibernation doesn't.",
            Hibernation::Off => "Hibernation and fast start-up are off, so there is no file.",
        };
        let mut some = vec![];
        let to = |to: &'static str| move || Ask::Hibernation { to: to.into() };
        if t.hibernation == Hibernation::Full {
            some.push(self.starts("smaller", Look::Plain, "Make it smaller", Job::Windows, to("reduced")));
        }
        if t.hibernation != Hibernation::Off {
            some.push(self.starts("hibernation off", Look::Plain, "Turn it off", Job::Windows, to("off")));
        }
        if t.hibernation != Hibernation::Full {
            let words = if t.hibernation == Hibernation::Off { "Turn it on" } else { "Bring hibernation back" };
            some.push(self.starts("hibernation on", Look::Plain, words, Job::Windows, to("full")));
        }
        let hibernation = self.job("hibernation", "Hibernation file", self.ui.c.yours, t.hibernation_size, note, some);

        let limit = t.page_limit;
        let note = match t.page {
            system::Page::Automatic if limit > 0 => format!(
                "Windows uses this when memory runs short. Going by the most this PC has needed since it last started, up to {limit} GB is enough. If a program ever says memory is low, put it back."
            ),
            system::Page::Automatic => "Windows uses this when memory runs short. It's already about as small as it should be.".into(),
            system::Page::Limited => "You have limited this file. If a program says memory is low, let Windows choose the size again.".into(),
            system::Page::Custom => "This was set up by hand, so Stowaway leaves it alone. You can change it in Windows' advanced system settings.".into(),
        };
        let some = match t.page {
            system::Page::Automatic if limit > 0 => vec![self.starts("limit", Look::Plain, format!("Limit it to {limit} GB"), Job::Windows, || Ask::PageFile { limit: true })],
            system::Page::Limited => vec![self.starts("no limit", Look::Plain, "Let Windows choose", Job::Windows, || Ask::PageFile { limit: false })],
            _ => vec![],
        };
        let page = self.job("page", "Page file", self.ui.c.keep, t.page_size, &note, some);
        [hibernation, page]
    }

    /// The slab in each picture is as thick as the file is large.
    fn job(&mut self, of: &'static str, title: &str, kind: Colour, bytes: u64, note: &str, some: Vec<El>) -> El {
        let c = self.ui.c;
        let mut slabs = vec![(c.unknown, 6.0, None)];
        if bytes > 0 {
            slabs.push((kind, (5.0 + bytes as f32 / GB * 2.6).min(52.0), None));
        }
        let picture = self.pile(of, (190.0, 128.0), 76.0, slabs).own(Place::Middle).below(10.0);
        let some = (!some.is_empty()).then(|| buttons(some));
        panel((picture, text(title, H2, c.ink), text(size(bytes), figure(24.0, 31.0), c.ink), p(note, c.soft).above(5.0), space().least(0.0, 0.0), some), &c)
            .pads(18.0, 20.0, 20.0, 20.0)
            .id(id(("job", of)))
    }

    /// A job with its text on the left and a picture on the right.
    fn wide_job(&mut self, words: Vec<El>, picture: El) -> El {
        let c = self.ui.c;
        let tracks = if self.ui.size.0 <= 960.0 { vec![Track::Share(1.0)] } else { vec![Track::Share(1.0), Track::Px(300.0)] };
        panel((col(words).own(Place::Middle), picture.own(Place::Middle)), &c).grid(tracks).gap(28.0).pads(18.0, 20.0, 20.0, 20.0).spans(0)
    }

    /// Two piles beside each other, each with something underneath.
    fn two(&mut self, of: [&'static str; 2], slabs: [Vec<Slab>; 2], under: [Vec<El>; 2]) -> El {
        let [left, right] = slabs;
        let [below_left, below_right] = under;
        let left = col((self.pile(of[0], (136.0, 122.0), 58.0, left), below_left)).across(Place::Middle);
        let right = col((self.pile(of[1], (136.0, 122.0), 58.0, right), below_right)).across(Place::Middle);
        row((left, right)).gap(14.0).along(Place::Middle).across(Place::End)
    }

    /// How far a job is, going smoothly from one figure to the next.
    fn flow(&mut self, total: u64) -> f32 {
        let part = (self.space.bytes as f32 / total.max(1) as f32).min(1.0);
        self.ui.follow(id(("flow", self.space.serial)), part)
    }

    fn done_so_far(&self, first: &str) -> String {
        if self.space.files == 0 && self.space.bytes == 0 {
            return first.into();
        }
        format!("{} done, {} in all.", count(self.space.files, "file"), size(self.space.bytes))
    }

    fn stop_button(&mut self) -> El {
        let stop = self.button("stop job", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop));
        buttons(vec![stop])
    }

    fn shrink_job(&mut self) -> El {
        let c = self.ui.c;
        let target = self.space.target.clone();
        let note = "Windows can store files in a smaller form that every program still opens as normal. It works well on games and programs, and hardly at all on videos, photos and music. You can undo it.";
        let mut words = vec![text("Shrink a folder in place", H2, c.ink), p(note, c.soft).above(5.0)];
        if let Some(t) = &target {
            let more = if t.paths.len() > 3 { format!(" and {} more", t.paths.len() - 3) } else { String::new() };
            let paths = t.paths[..t.paths.len().min(3)].join(", ") + &more;
            words.push(path(paths, BOLD, c.ink).above(5.0).selectable());
        }
        let line = |words: &str| p(words, c.ink).above(5.0);
        const PILES: [&str; 2] = ["before", "after"];
        let plain = |c: Colour, thick: f32| vec![(c, thick, Some(7))];
        let outcome = target.as_ref().and_then(|t| t.outcome.clone());
        match self.space.working {
            Job::Aim => {
                words.push(line("Working out how much it would save."));
                let picture = self.two(PILES, [plain(c.unknown, HIGH), plain(c.safe, HIGH * 0.63)], [vec![], vec![]]);
                return self.wide_job(words, picture);
            }
            job @ (Job::Shrink | Job::Undo) => {
                let (from, to) = outcome.map_or((1, 1), |o| (o.before, o.after));
                let most = from.max(to).max(1);
                // When undoing, the last result is the wrong way round.
                let (total, goal, first) = if job == Job::Shrink { (from, to, "Shrinking.") } else { (from.min(to), most, "Putting files back.") };
                let done = self.flow(total);
                let (thick, thin) = (total as f32 / most as f32 * HIGH, goal as f32 / most as f32 * HIGH);
                words.push(line(&self.done_so_far(first)));
                words.push(self.stop_button());
                let picture = self.two(PILES, [plain(c.unknown, thick * (1.0 - done)), plain(c.safe, thin * done)], [vec![], vec![]]);
                return self.wide_job(words, picture);
            }
            _ => {}
        }
        let target = target.unwrap_or_default();
        if let Some(problem) = &target.problem {
            words.push(line(problem));
        }
        let Some(o) = outcome else {
            let choose = self.starts("shrink pick", Look::Main, "Choose a folder", Job::Pick, || Ask::CompressPick);
            words.push(buttons(vec![choose]));
            let picture = self.two(PILES, [plain(c.unknown, HIGH), plain(c.safe, HIGH * 0.63)], [vec![], vec![]]);
            return self.wide_job(words, picture);
        };
        let saved = o.before.saturating_sub(o.after);
        let worth = saved > o.before / 50 && saved > 1 << 20;
        let early = if target.stopped { "Stopped early. " } else { "" };
        let refused = if o.refused > 0 { format!(" {} couldn't be changed, because they are in use or need an administrator.", count(o.refused, "file")) } else { String::new() };
        match target.done {
            Some(Done::Shrunk) => words.push(line(&format!("{early}Saved {} across {}.{refused}", size(saved), count(o.changed, "file")))),
            Some(Done::Undone) => words.push(line(&format!("{early}{} back to full size.{refused}", count(o.changed, "file")))),
            None if worth => {}
            None if o.already > 0 => words.push(line("This folder is already shrunk.")),
            None => words.push(line("Shrinking this folder would save almost nothing, so it isn't worth doing.")),
        }
        let mut some = vec![];
        if target.done.is_none() && worth {
            some.push(self.starts("shrink", Look::Main, format!("Shrink and save about {}", size(saved)), Job::Shrink, || Ask::Shrink));
        }
        if (target.done.is_none() && o.already > 0) || (target.done == Some(Done::Shrunk) && o.changed > 0) {
            some.push(self.starts("undo", Look::Plain, "Undo", Job::Undo, || Ask::Undo));
        }
        some.push(self.starts("shrink other", Look::Plain, "Choose another folder", Job::Pick, || Ask::CompressPick));
        words.push(buttons(some));

        // The second pile gets to its height from that of the first.
        let t = self.ui.ease_from(id(("result", self.space.serial)), 0.0, 1.0, LONG * 1.5, Curve::Rest);
        let thick = |bytes: u64| (if o.before > 0 { bytes as f32 / o.before as f32 * HIGH } else { HIGH }).max(4.0);
        let now = o.before as f64 + (o.after as f64 - o.before as f64) * t as f64;
        let [left, right] = if target.done.is_some() { ["Before", "Now"] } else { ["Now", "After, roughly"] };
        let under = |bytes: u64, name: &str| vec![text(size(bytes), figure(18.0, 23.4), c.ink), p(name, c.soft).above(5.0)];
        let high = HIGH + (thick(o.after) - HIGH) * t;
        let picture = self.two(PILES, [plain(c.unknown, HIGH), plain(c.safe, high)], [under(o.before, left), under(if t < 1.0 { now as u64 } else { o.after }, right)]);
        self.wide_job(words, picture)
    }

    fn move_job(&mut self) -> El {
        let c = self.ui.c;
        let mover = self.space.mover.clone();
        let note = "The folder is copied and every file compared before the original is removed. A link can stay behind, so games and programs still find it where it was.";
        let mut words = vec![text("Move a folder to another drive", H2, c.ink), p(note, c.soft).above(5.0)];
        let line = |words: &str| path(words, BODY, c.ink).above(5.0).selectable();
        const PILES: [&str; 2] = ["from", "to"];
        let bytes = mover.as_ref().map_or(0, |m| m.bytes);
        let thick = if bytes > 0 { (8.0 + bytes as f32 / GB * 1.2).min(58.0) } else { 34.0 };
        let there = mover.as_ref().is_some_and(|m| m.moved.is_some());
        let drive = |path: Option<&str>| path.map(|path| called(drive_of(path)));
        let to = mover.as_ref().and_then(|m| m.moved.as_ref().map(|moved| moved.to.as_str()).or(m.to.as_deref()));
        let names = [drive(mover.as_ref().map(|m| m.from.as_str())), drive(to)];
        let under = names.map(|name| name.into_iter().map(|name| text(name, figure(18.0, 23.4), c.ink)).collect::<Vec<_>>());
        let side = |kind: Option<Colour>| {
            let mut slabs: Vec<Slab> = vec![(c.unknown, 8.0, None)];
            slabs.extend(kind.map(|kind| (kind, thick, None)));
            slabs
        };
        if let Some(m) = &mover {
            words.push(path(m.from.as_str(), BOLD, c.ink).above(5.0).selectable());
        }
        if self.space.working == Job::Move {
            let done = self.flow(bytes);
            words.push(line(&self.done_so_far("Copying.")));
            words.push(self.stop_button());
            let slabs = [vec![(c.unknown, 8.0, Some(3)), (c.yours, thick * (1.0 - done), Some(7))], vec![(c.unknown, 8.0, Some(3)), (c.safe, thick * done, Some(7))]];
            let picture = self.two(PILES, slabs, under);
            return self.wide_job(words, picture);
        }
        let slabs = [side((!there).then_some(c.yours)), side((there || mover.is_none()).then_some(c.safe))];
        let picture = self.two(PILES, slabs, under);
        if self.space.working == Job::Measure {
            words.push(line("Checking what is in it."));
            return self.wide_job(words, picture);
        }
        let m = mover.clone().unwrap_or_default();
        if let Some(moved) = &m.moved {
            let link = if moved.link { " The old place now links to it. Don't delete the new folder, because that is where the files are." } else { "" };
            words.push(line(&format!("Moved {}, {}, to {}.{link}", count(moved.files, "file"), size(moved.bytes), moved.to)));
            if let Some(leftover) = &moved.leftover {
                words.push(line(&format!("Some of the original couldn't be deleted. The copy is complete, so you can delete {leftover} yourself.")));
            }
            let another = self.starts("move other", Look::Plain, "Move another folder", Job::Pick, || Ask::MovePick);
            words.push(buttons(vec![another]));
            return self.wide_job(words, picture);
        }
        if let Some(files) = m.files {
            words.push(p(format!("{}, {}", count(files, "file"), size(m.bytes)), c.soft).above(5.0));
        }
        if let Some(to) = &m.to {
            words.push(line(&format!("It will go to {to}")));
            if m.open && m.problem.is_none() {
                words.push(line(here!(
                    "Windows can't keep files private on that drive, so anybody who uses the drive can open them.",
                    "That drive doesn't keep files private, so anybody who uses it can open them."
                )));
            }
        }
        if let Some(problem) = &m.problem {
            words.push(line(problem));
        }
        let ready = m.to.is_some() && m.problem.is_none();
        let mut some = vec![];
        if ready {
            let link = m.link && self.space.link;
            if m.link {
                words.push(self.tick("link", link, "Leave a link so programs still find it", |page, on| {
                    page.space.link = on;
                    page.ui.stale();
                }));
            }
            some.push(self.starts("move it", Look::Main, "Move it", Job::Move, move || Ask::Move { link }));
        }
        if m.files.is_some() {
            let (look, label) = (if ready { Look::Plain } else { Look::Main }, if m.to.is_some() { "Put it somewhere else" } else { "Choose where to put it" });
            some.push(self.starts("move to", look, label, Job::Pick, || Ask::MoveTo));
        }
        let (look, label) = if mover.is_some() { (Look::Plain, "Choose another folder") } else { (Look::Main, "Choose a folder") };
        some.push(self.starts("move pick", look, label, Job::Pick, || Ask::MovePick));
        words.push(buttons(some));
        self.wide_job(words, picture)
    }
}

pub type Piles = std::collections::HashMap<&'static str, Rc<RefCell<Pile>>>;
