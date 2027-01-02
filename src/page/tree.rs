//! The other look: every folder in a list, with a map of blocks underneath.

use super::bits::*;
use super::map::{About, Map, colour_of_type, type_of};
use super::search::foot;
use super::tags::Tagged;
use super::told::{Away, Block, Found, How, Kids, Node};
use super::{At, Page, icons};
use crate::app::{Ask, Thing};
use crate::ui::el::{Act, El, Id, Place, Poke, Track, What, blank, canvas, col, id, row, space, text};
use crate::settings::{SPLIT, TYPES};
use crate::ui::motion::{Curve, LONG, Play, Pose, SOON};
use crate::ui::shape::Rect;
use crate::ui::text::{Font, Wrap};
use crate::ui::{BAR, Key, Mods, Pointer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// How high a line is.
const ROW: f32 = 29.0;

/// What lies between the panes, to make them larger or smaller with.
const BETWEEN: f32 = 14.0;
/// How low the list and the map can be before they go away altogether.
const LOW: (f32, f32) = (96.0, 124.0);
/// The heading of the map, and what else of its pane isn't map.
const MAP_HEAD: f32 = 34.0;
const MAP_EDGE: f32 = 9.0;

/// A line in the list.
#[derive(Clone)]
struct Line {
    /// Where it is, or which folder it is about when it stands for everything
    /// in there that is too small.
    node: Node,
    small: bool,
    name: String,
    size: u64,
    files: u64,
    file: bool,
    /// Whether there is anything in it, and whether that is shown.
    can: bool,
    open: bool,
    /// It was deleted, and is only still shown.
    gone: bool,
    /// How much of its folder it is, from 0 to 1.
    share: f32,
}

impl Line {
    fn id(&self) -> Id {
        id(("line", self.small, &self.node))
    }

    fn deep(&self) -> usize {
        self.node.len() + self.small as usize
    }
}

/// Lines that were folded away and are still being covered.
struct Gone {
    lines: Vec<Line>,
    /// Below this many others.
    at: usize,
    serial: u32,
}

pub struct Tree {
    pub map: Rc<RefCell<Map>>,
    /// Which folder the map was asked for last, and in how many pieces.
    wants: Node,
    pieces: u64,
    /// How much the list had before the map got all of the page.
    before: f32,
    lines: Vec<Line>,
    /// Where the map was before each zoom, and where this one comes from.
    back: Vec<Node>,
    from: Option<Node>,
    /// The names of places that the list or an earlier map has shown.
    names: HashMap<Node, String>,
    picked: Option<Node>,
    /// A place that is shown as soon as the folders around it are open.
    waiting: Option<Node>,
    gone: Option<Gone>,
    /// Lines that are leaving the view and are still seen.
    passing: Vec<usize>,
    serial: u32,
}

/// The largest first, each with what is shown of it below.
fn by_size(lines: Vec<Line>) -> Vec<Line> {
    let Some(deep) = lines.first().map(Line::deep) else { return lines };
    let mut blocks: Vec<(Line, Vec<Line>)> = vec![];
    for line in lines {
        match blocks.last_mut() {
            Some((_, below)) if line.deep() > deep => below.push(line),
            _ => blocks.push((line, vec![])),
        }
    }
    blocks.sort_by_key(|(line, _)| std::cmp::Reverse(line.size));
    blocks.into_iter().flat_map(|(line, below)| std::iter::once(line).chain(by_size(below))).collect()
}

impl Tree {
    fn new(f: &Found) -> Tree {
        let root = Line { node: vec![], small: false, name: crate::scan::called(&f.base), size: f.counted, files: f.files, file: false, can: true, open: false, gone: false, share: 1.0 };
        Tree {
            map: Rc::default(),
            wants: vec![],
            pieces: 0,
            before: SPLIT,
            lines: vec![root],
            back: vec![],
            from: None,
            names: HashMap::from([(vec![], f.base.clone())]),
            picked: None,
            waiting: None,
            gone: None,
            passing: vec![],
            serial: 0,
        }
    }

    fn at(&self, node: &[usize]) -> Option<usize> {
        self.lines.iter().position(|line| !line.small && line.node == node)
    }

    /// The first line after everything in this one.
    fn after(&self, i: usize) -> usize {
        let deep = self.lines[i].deep();
        self.lines[i + 1..].iter().position(|line| line.deep() <= deep).map_or(self.lines.len(), |n| i + 1 + n)
    }

    fn name(&self, node: &[usize]) -> String {
        let known = self.names.get(node).cloned();
        known.or_else(|| self.map.borrow().name(node).map(String::from)).unwrap_or_else(|| "…".into())
    }

    /// The same for people: a drive has a name that isn't a part of any path.
    fn title(&self, node: &[usize]) -> String {
        let name = self.name(node);
        if node.is_empty() { crate::scan::called(&name) } else { name }
    }

    fn path(&self, node: &[usize]) -> String {
        (0..=node.len()).map(|n| self.name(&node[..n])).collect::<Vec<_>>().join(std::path::MAIN_SEPARATOR_STR)
    }

    /// Where every line is now.
    fn places(&self) -> HashMap<Id, usize> {
        self.lines.iter().enumerate().map(|(i, line)| (line.id(), i)).collect()
    }

    /// Puts what is in a folder below it. Says whether that changed anything.
    fn unfold(&mut self, node: &Node, kids: Kids) -> bool {
        let Some(i) = self.at(node).filter(|i| !self.lines[*i].open) else { return false };
        self.lines[i].open = true;
        let whole = self.lines[i].size.max(1) as f32;
        let mut new = vec![];
        for kid in kids.shown {
            let at = [&node[..], &[kid.at]].concat();
            self.names.insert(at.clone(), kid.name.clone());
            new.push(Line { node: at, small: false, name: kid.name, size: kid.size, files: kid.files, file: kid.file, can: kid.open, open: false, gone: kid.gone, share: if kid.gone { 0.0 } else { kid.size as f32 / whole } });
        }
        if kids.rest > 0 {
            let share = kids.rest as f32 / whole;
            new.push(Line { node: node.clone(), small: true, name: "Smaller files".into(), size: kids.rest, files: kids.rest_files, file: false, can: false, open: false, gone: false, share });
            new.sort_by_key(|line| std::cmp::Reverse(line.size));
        }
        self.lines.splice(i + 1..i + 1, new);
        true
    }

    /// Takes away what is shown of a folder.
    fn fold(&mut self, i: usize) -> Vec<Line> {
        if !std::mem::take(&mut self.lines[i].open) {
            return vec![];
        }
        let end = self.after(i);
        self.lines.drain(i + 1..end).collect()
    }

    /// The closest to a line that is still there: beside it, or around it.
    fn near(&self, i: usize) -> Option<Node> {
        let node = &self.lines[i].node;
        let (_, around) = node.split_last()?;
        let beside = |line: &&Line| !line.small && !line.gone && line.node.len() == node.len() && line.node.starts_with(around);
        let near = self.lines[i + 1..].iter().find(beside).or_else(|| self.lines[..i].iter().rev().find(beside));
        Some(near.map_or_else(|| around.to_vec(), |line| line.node.clone()))
    }

    /// Marks what was deleted, and brings the sizes up to date.
    fn prune(&mut self, cuts: &[Away]) {
        for Away { node, how, trail, open } in cuts {
            for (n, (size, files)) in trail.iter().enumerate() {
                if let Some(line) = node.get(..n).and_then(|around| self.at(around)).map(|i| &mut self.lines[i]) {
                    (line.size, line.files) = (*size, *files);
                }
            }
            if *how == How::Less {
                continue;
            }
            self.names.retain(|known, _| known.len() <= node.len() || !known.starts_with(node));
            let Some(i) = self.at(node) else { continue };
            self.fold(i);
            self.lines[i].can = *open;
            if *how == How::Gone {
                self.lines[i].gone = true;
                if self.picked.as_ref().is_some_and(|picked| picked.starts_with(node)) {
                    self.picked = self.near(i);
                }
            }
        }
        // What is too small to be listed is whatever the others don't account
        // for.
        let whole: HashMap<Node, (u64, u64)> = self.lines.iter().filter(|line| line.open).map(|line| (line.node.clone(), (line.size, line.files))).collect();
        let mut named: HashMap<&[usize], (u64, u64)> = HashMap::new();
        for line in self.lines.iter().filter(|line| !line.small && !line.gone) {
            if let Some((_, around)) = line.node.split_last() {
                let sum = named.entry(around).or_default();
                *sum = (sum.0 + line.size, sum.1 + line.files);
            }
        }
        let named: HashMap<Node, (u64, u64)> = named.into_iter().map(|(node, sum)| (node.to_vec(), sum)).collect();
        for line in &mut self.lines {
            let around = if line.small { &line.node[..] } else { line.node.split_last().map_or(&[][..], |(_, around)| around) };
            let Some(all) = whole.get(around) else { continue };
            if line.small {
                let sum = named.get(around).copied().unwrap_or_default();
                (line.size, line.files) = (all.0.saturating_sub(sum.0), all.1.saturating_sub(sum.1));
            }
            if line.deep() > 0 {
                line.share = if all.0 > 0 && !line.gone { line.size as f32 / all.0 as f32 } else { 0.0 };
            }
        }
        self.lines = by_size(std::mem::take(&mut self.lines));
    }

    /// The closest folder to the one on the map that is still there.
    fn root_after(&self, cuts: &[Away]) -> Node {
        let mut root = self.map.borrow().root().to_vec();
        for cut in cuts {
            if root.starts_with(&cut.node) && cut.how == How::Gone && !cut.node.is_empty() {
                root = cut.node[..cut.node.len() - 1].to_vec();
            } else if root.starts_with(&cut.node) && cut.how == How::New {
                root = cut.node.clone();
            }
        }
        root
    }
}

impl Page {
    // ---- What the program says ------------------------------------------------

    /// The folders can be opened now.
    pub(super) fn start_tree(&mut self) {
        if self.ready && self.tree.as_ref().is_some_and(|tree| tree.map.borrow().is_empty() && !tree.lines[0].open) {
            self.ask_map(vec![]);
            self.ask(Ask::Kids { node: vec![] });
        }
    }

    fn ask_map(&mut self, node: Node) {
        let Some(tree) = &mut self.tree else { return };
        // Before it was ever drawn, a guess has to do.
        let guess = self.ui.size.0 * self.ui.size.1 / 18.0;
        tree.pieces = tree.map.borrow().pieces().unwrap_or(guess as u64).max(4000);
        tree.wants = node.clone();
        let pieces = tree.pieces;
        self.ask(Ask::Map { node, pieces });
    }

    pub(super) fn tree_kids(&mut self, node: Node, kids: Kids) {
        let Some(tree) = &mut self.tree else { return };
        let was = tree.places();
        if !tree.unfold(&node, kids) {
            return;
        }
        self.move_lines(&was, true);
        if let Some(node) = self.tree.as_mut().and_then(|tree| tree.waiting.take()) {
            self.show_line(node);
        }
    }

    pub(super) fn got_map(&mut self, node: Node, block: Block) {
        // Something else can have been asked for since.
        let Some(tree) = self.tree.as_mut().filter(|tree| tree.wants == node) else { return };
        // Kept only when it gets there, so a second press doesn't count twice.
        tree.back.extend(tree.from.take());
        // Once zoomed in, the names of the folders around are no longer in the
        // map.
        for n in 1..=node.len() {
            let name = tree.name(&node[..n]);
            tree.names.insert(node[..n].to_vec(), name);
        }
        let path = tree.path(&node);
        tree.map.borrow_mut().show(block, node, path);
        self.mark_map();
    }

    /// Shows which blocks have a tag.
    pub(super) fn mark_map(&mut self) {
        if let Some(tree) = &self.tree {
            tree.map.borrow_mut().tag(self.tags.colours(&self.ui.c));
        }
    }

    pub(super) fn prune(&mut self, cuts: &[Away]) {
        let Some(tree) = &mut self.tree else { return };
        let was = tree.places();
        let root = tree.root_after(cuts);
        // Those are folded, because there are other things in them now.
        let open: Vec<Node> = cuts.iter().filter(|cut| cut.how == How::New && cut.open && tree.at(&cut.node).is_some_and(|i| tree.lines[i].open)).map(|cut| cut.node.clone()).collect();
        tree.prune(cuts);
        tree.gone = None;
        tree.back.retain(|node| node.len() < root.len() && !cuts.iter().any(|cut| node.len() > cut.node.len() && node.starts_with(&cut.node)));
        tree.from = None;
        self.move_lines(&was, false);
        self.ask_map(root);
        open.into_iter().for_each(|node| self.ask(Ask::Kids { node }));
    }

    // ---- Opening, folding and choosing ----------------------------------------

    /// Lets the lines that are in view travel from where they were.
    fn move_lines(&mut self, was: &HashMap<Id, usize>, fresh: bool) {
        let Some(tree) = &mut self.tree else { return };
        let scroll = self.ui.scroll(id("lines"));
        let old_view = self.ui.seen(id("lines"), 0.0, ROW, was.len());
        let new_view = self.ui.seen(id("lines"), 0.0, ROW, tree.lines.len());
        let far = scroll.view.max(ROW);
        tree.passing.clear();
        let mut new = 0;
        for (i, line) in tree.lines.iter().enumerate() {
            let of = line.id();
            let Some(old) = was.get(&of).copied() else {
                if fresh && new_view.contains(&i) && new < 40 {
                    self.ui.settle(of);
                    self.ui.play(of, Play::appear().time(LONG));
                    new += 1;
                }
                continue;
            };
            if old == i || !(old_view.contains(&old) || new_view.contains(&i)) {
                continue;
            }
            self.ui.play(of, Play::travel(0.0, ((old as f32 - i as f32) * ROW).clamp(-far, far)));
            if !new_view.contains(&i) {
                tree.passing.push(i);
            }
        }
        if !tree.passing.is_empty() {
            tree.serial += 1;
            let serial = tree.serial;
            self.ui.later(LONG, Rc::new(move |page| if let Some(tree) = page.tree.as_mut().filter(|tree| tree.serial == serial) { tree.passing.clear() }));
        }
        self.ui.stale();
    }

    fn choose_line(&mut self, node: &[usize]) {
        let Some(tree) = &mut self.tree else { return };
        let Some(i) = tree.at(node) else { return };
        tree.picked = Some(node.to_vec());
        tree.map.borrow_mut().pick(node);
        self.ui.focus(id("tree"));
        self.ui.reveal_part(id("lines"), (i as f32 * ROW, (i + 1) as f32 * ROW), 0.0);
    }

    /// Opens a folder in the list, or folds it.
    fn toggle_line(&mut self, node: &[usize]) {
        let Some(tree) = &mut self.tree else { return };
        let Some(i) = tree.at(node).filter(|i| tree.lines[*i].can) else { return };
        if !tree.lines[i].open {
            return self.ask(Ask::Kids { node: node.to_vec() });
        }
        let was = tree.places();
        let gone = tree.fold(i);
        // What was selected in there isn't in the list any more.
        let lost = tree.picked.as_ref().is_some_and(|picked| picked.len() > node.len() && picked.starts_with(node));
        self.cover_lines(i, gone);
        self.move_lines(&was, false);
        if lost {
            self.choose_line(node);
        }
    }

    /// Shows what was just taken out a little longer, while the lines below move
    /// over it.
    fn cover_lines(&mut self, i: usize, mut lines: Vec<Line>) {
        let view = self.ui.scroll(id("lines")).view;
        let Some(tree) = self.tree.as_mut().filter(|_| !self.ui.calm && !lines.is_empty()) else { return };
        let far = (lines.len() as f32 * ROW).min(view);
        lines.truncate((view / ROW).ceil() as usize);
        let rest = lines.len() as f32 * ROW - far;
        tree.serial += 1;
        let serial = tree.serial;
        tree.gone = Some(Gone { lines, at: i + 1, serial });
        let cut = |bottom: f32, alpha: f32| Pose { cut: Some(([0.0, 0.0, bottom, 0.0], 0.0)), ..Pose::STILL.a(alpha) };
        self.ui.play(id(("folded", serial)), Play::new(cut(rest, 1.0), cut(rest + far, 0.4)).time(LONG).curve(Curve::Travel).holds());
        let done: Act = Rc::new(move |page: &mut Page| {
            page.ui.settle(id(("folded", serial)));
            if let Some(tree) = page.tree.as_mut().filter(|tree| tree.gone.as_ref().is_some_and(|gone| gone.serial == serial)) {
                tree.gone = None;
                page.ui.stale();
            }
        });
        self.ui.later(LONG, done);
    }

    /// Opens folders one after another until the wanted line is there.
    fn show_line(&mut self, node: Node) {
        let Some(tree) = &mut self.tree else { return };
        for n in 0..=node.len() {
            let Some(i) = tree.at(&node[..n]) else { return };
            if n == node.len() {
                return self.choose_line(&node);
            }
            if !tree.lines[i].open {
                let around = node[..n].to_vec();
                tree.waiting = Some(node);
                return self.ask(Ask::Kids { node: around });
            }
        }
    }

    fn tree_keys(&mut self, key: Key, mods: Mods) -> bool {
        let Some(tree) = self.tree.as_ref().filter(|_| !mods.ctrl && !mods.alt) else { return false };
        let picked = tree.picked.clone().unwrap_or_default();
        let Some(i) = tree.at(&picked) else { return false };
        let line = &tree.lines[i];
        let (can, open, gone) = (line.can, line.open, line.gone);
        let next = |mut all: Box<dyn Iterator<Item = &Line> + '_>| all.find(|line| !line.small).map(|line| line.node.clone());
        let to = match key {
            _ if tree.picked.is_none() && key == Key::Down => Some(vec![]),
            Key::Down => next(Box::new(tree.lines[i + 1..].iter())),
            Key::Up => next(Box::new(tree.lines[..i].iter().rev())),
            Key::Home => Some(vec![]),
            Key::End => next(Box::new(tree.lines.iter().rev())),
            Key::PageDown => next(Box::new(tree.lines[(i + 10).min(tree.lines.len() - 1)..].iter())).or_else(|| next(Box::new(tree.lines.iter().rev()))),
            Key::PageUp => next(Box::new(tree.lines[..=i.saturating_sub(10)].iter().rev())),
            Key::Right if can && open => next(Box::new(tree.lines[i + 1..].iter())),
            Key::Left if !open => picked.split_last().map(|(_, around)| around.to_vec()),
            Key::Right | Key::Left => {
                self.toggle_line(&picked);
                return true;
            }
            Key::Delete | Key::Enter if gone => return true,
            Key::Delete if !picked.is_empty() => {
                self.ask(Ask::DeleteNode { node: picked });
                return true;
            }
            Key::Enter => {
                self.ask(Ask::OpenNode { node: picked });
                return true;
            }
            _ => return false,
        };
        if let Some(to) = to {
            self.choose_line(&to);
        }
        true
    }

    // ---- Zooming the map --------------------------------------------------------

    pub(super) fn zoom_in(&mut self, node: Node) {
        let Some(tree) = &mut self.tree else { return };
        let root = tree.map.borrow().root().to_vec();
        if node != root {
            tree.from = Some(root);
            self.ask_map(node);
        }
    }

    /// Straight to a folder around the one the map shows.
    fn zoom_to(&mut self, deep: usize) {
        let Some(tree) = &mut self.tree else { return };
        let node = tree.map.borrow().root()[..deep].to_vec();
        tree.back.retain(|back| back.len() < deep);
        tree.from = None;
        self.ask_map(node);
    }

    /// Back to where the map was. Says whether there was anywhere to go.
    pub(super) fn zoom_out(&mut self) -> bool {
        let Some(node) = self.tree.as_mut().filter(|_| self.at == At::Storage).and_then(|tree| tree.back.pop()) else { return false };
        self.ask_map(node);
        true
    }

    // ---- How much room each pane has --------------------------------------------

    /// Gives the list so much of the room, from its top to the divider.
    fn pull_split(&mut self, r: Rect, high: f32) {
        let room = r.h - BETWEEN;
        let high = match high {
            _ if high < LOW.0 * 0.6 => 0.0,
            _ if room - high < LOW.1 * 0.6 => room,
            _ => high.min(room - LOW.1).max(LOW.0),
        };
        self.settings.split = if high >= room { 1.0 } else { high / (room - MAP_EDGE).max(1.0) };
        self.ui.stale();
    }

    fn move_split(&mut self, to: f32) {
        self.settings.split = to.clamp(0.0, 1.0);
        self.save();
    }

    /// The map gets all of the page, or gives back what it took.
    fn map_only(&mut self) {
        let split = self.settings.split;
        let Some(tree) = &mut self.tree else { return };
        if split > 0.0 {
            tree.before = split;
        }
        let to = if split > 0.0 { 0.0 } else { tree.before };
        self.move_split(to);
    }

    /// How much the list has right now, on its way to what it should have.
    fn split_now(&mut self) -> f32 {
        let goal = if self.settings.split.is_finite() { self.settings.split.clamp(0.0, 1.0) } else { SPLIT };
        let time = if self.ui.pulled(id("divide")) { 0.0 } else { LONG };
        let split = self.ui.ease(id("split"), goal, time, Curve::Travel);
        let room = self.ui.rect(id("panes")).map(|r| r.h - BETWEEN - MAP_EDGE);
        if let Some(tree) = &self.tree {
            let mut map = tree.map.borrow_mut();
            let wide = map.pieces().and(self.ui.rect(id("map"))).map(|r| r.w);
            map.goal = wide.zip(room).filter(|_| split != goal && goal < 1.0).map(|(w, room)| (w, room * (1.0 - goal) - MAP_HEAD));
        }
        split
    }

    /// What can be dragged between two panes. `down` says that it is moved up
    /// and down.
    fn divider(&mut self, of: &'static str, down: bool) -> El {
        let c = self.ui.c;
        let of = id(of);
        let over = if self.ui.pulled(of) { 1.0 } else { self.ui.over(of) };
        let (w, h) = if down { (44.0, 4.0) } else { (4.0, 44.0) };
        let pill = blank(w, h).radius(2.0).back(c.edge.mix(c.soft, 0.35 + 0.65 * over)).own(Place::Middle);
        let el = col(pill).along(Place::Middle).id(of).radius(6.0).stops(true).ring(-2.0);
        if down { el.h(BETWEEN) } else { el.w(BETWEEN) }.tip("Drag to resize, or double-click to put it back")
    }

    // ---- What it looks like -----------------------------------------------------

    pub(super) fn tree_page(&mut self) -> El {
        let Some(f) = self.found.clone() else { return col(()) };
        if self.tree.is_none() {
            self.tree = Some(Tree::new(&f));
            self.start_tree();
            self.mark_map();
        }
        let top = self.top(&f, None);
        let split = self.split_now();
        let panes = (split > 0.0).then(|| {
            let lines = self.lines_pane();
            let types = (self.ui.size.0 > 960.0).then(|| {
                let most = (self.room() * 0.5).max(TYPES);
                let wide = if self.settings.types.is_finite() { self.settings.types.clamp(190.0, most) } else { TYPES };
                let between = self.divider("beside", false).pull(Pointer::Across, move |page, to, done| {
                    let Some(r) = page.ui.rect(id("panes")) else { return };
                    page.settings.types = (r.right() - to.0 - BETWEEN).clamp(190.0, most);
                    if done { page.save() } else { page.ui.stale() }
                });
                (between.twice(|page| page.keep(|s| s.types = TYPES)), self.types_pane(&f).w(wide))
            });
            row((lines, types)).grows(split)
        });
        let divide = self.divider("divide", true).pull(Pointer::Down, |page, to, done| {
            if let Some(r) = page.ui.rect(id("panes")) {
                page.pull_split(r, to.1 - r.y);
            }
            if done {
                page.save();
            }
        });
        let divide = divide.twice(|page| page.move_split(SPLIT)).keys(|page, key, mods| {
            let by = match key {
                Key::Up => -0.05,
                Key::Down => 0.05,
                _ => return false,
            };
            if !mods.ctrl && !mods.alt {
                page.move_split(page.settings.split + by);
            }
            true
        });
        let land = (split < 1.0).then(|| self.map_pane().grows(1.0 - split));
        let foot = self.tree_foot().above(14.0);
        col((top, col((panes, divide, land)).id(id("panes")).grow(), foot)).grow()
    }

    fn lines_pane(&mut self) -> El {
        let c = self.ui.c;
        let bar = if self.ui.scroll(id("lines")).overflows() { BAR } else { 0.0 };
        const HEAD: Font = Font::new(12.0, 18.0);
        let name = |words: &str| text(words, HEAD, c.soft).wrap(Wrap::Cut);
        let head = col((name("Folder"), name("Share of its folder"), name("Size").right(), name("Files").right()));
        let head = head.grid(COLUMNS).gap(12.0).h(33.0).pads(0.0, 14.0 + bar, 0.0, 14.0).across(Place::Middle);
        let edge = col(()).h(1.0).back(c.edge);
        let Some(tree) = &self.tree else { return col(()) };
        let n = tree.lines.len();
        let seen = self.ui.seen(id("lines"), 0.0, ROW, n);
        let shown: Vec<(usize, Line)> = seen.clone().chain(tree.passing.iter().copied().filter(|i| *i < n && !seen.contains(i))).map(|i| (i, tree.lines[i].clone())).collect();
        let picked = tree.picked.clone();
        let gone = tree.gone.as_ref().map(|gone| (gone.lines.clone(), gone.at, gone.serial));
        let lit = self.ui.lit(id("tree"));
        let mut rows: Vec<El> = vec![];
        for (i, line) in shown {
            let on = !line.small && picked.as_ref() == Some(&line.node);
            let el = self.line(&line, on).id(line.id()).pin(Some(i as f32 * ROW), Some(0.0), None, Some(0.0)).h(ROW);
            rows.push(if on && lit { el.put(ring(&c, 0.0)) } else { el });
        }
        if let Some((lines, at, serial)) = gone {
            let lines: Vec<El> = lines.iter().map(|line| self.line(line, false).h(ROW).id(id(("folded", serial, line.id())))).collect();
            rows.push(col(lines).whole().id(id(("folded", serial))).pin(Some(at as f32 * ROW), Some(0.0), None, Some(0.0)));
        }
        let rows = col(rows).id(id("tree")).h(n as f32 * ROW).stops(true).unringed().keys(|page, key, mods| page.tree_keys(key, mods));
        panel((head, edge, col(rows).id(id("lines")).scrolls().grow()), &c).clips().grow()
    }

    fn line(&mut self, line: &Line, on: bool) -> El {
        let c = self.ui.c;
        let of = line.id();
        let deep = line.deep();
        let red = self.ui.ease(id((of, "gone")), line.gone as u8 as f32, LONG, Curve::Ease);
        let (ink, soft) = (if line.small { c.soft } else { c.ink }.mix(c.gone, red), c.soft.mix(c.gone, red));
        let arrow = {
            let can = id((of, "can"));
            let turn = self.ui.ease(id((of, "turn")), line.open as u8 as f32, SOON, Curve::Rest);
            let el = blank(18.0, ROW).id(can);
            if line.can {
                let sign = super::inside::chevron(if self.ui.on(can) { c.ink } else { c.soft }, turn).pin(Some(8.5), None, None, Some(5.0 - 2.0 * turn));
                let node = line.node.clone();
                el.put(sign).stops(false).down(move |page| {
                    page.choose_line(&node);
                    page.toggle_line(&node);
                })
            } else {
                el
            }
        };
        let (path, tint, fill) = match line {
            // A file is marked in the colour that it has in the map.
            Line { file: true, .. } => (icons::DOC, colour_of_type(&type_of(&line.name)), None),
            Line { node, small: false, .. } if node.is_empty() => (icons::DRIVE, c.ink, None),
            Line { .. } => (icons::FOLDER, c.folder, Some(c.folder.a(0.24))),
        };
        let (tint, fill) = (tint.mix(c.gone, red), fill.map(|fill| fill.mix(c.gone.a(0.24), red)));
        let sign = El::new(What::Icon(path, tint, fill)).size(17.0, 17.0).margins(0.0, 8.0, 0.0, 0.0);
        let place = self.tree.as_ref().filter(|_| !line.small && !line.gone).map(|tree| tree.path(&line.node));
        let tags = place.as_ref().and_then(|path| self.tags_for(std::slice::from_ref(path))).map(|el| el.margins(0.0, 0.0, 0.0, 8.0));
        // One thin line down from each folder that this is in.
        let guides: Vec<El> = (0..deep).map(|n| blank(1.0, ROW).back(c.edge).pin(Some(0.0), None, None, Some(17.0 + n as f32 * 18.0))).collect();
        let name = row((guides, arrow, sign, one(line.name.as_str(), LINE, ink).struck(red), tags)).h(ROW).across(Place::Middle).pads(0.0, 0.0, 0.0, 10.0 + deep as f32 * 18.0);
        let long = self.ui.ease(id((of, "share")), line.share, LONG, Curve::Travel);
        let words = if line.gone { DELETED.into() } else { share_words(line.share) };
        let share = row((
            bar(6.0, long, c.ink.mix(c.gone, red).a(0.09 + 0.06 * red), c.panel.mix(c.press, 0.74)).grow(),
            text(words, Font::new(12.0, 18.0), soft).right().w(if line.gone { 46.0 } else { 42.0 }),
        ))
        .gap(10.0)
        .across(Place::Middle);
        let files = if line.file { String::new() } else { number(line.files) };
        let cells = (name, share, text(size(line.size), LINE, ink).right(), text(files, LINE, soft).right());
        let back = if on { c.panel.mix(c.press, 0.2) } else if self.ui.on(of) { c.raised } else if c.glass { c.panel.a(0.0) } else { c.panel }.mix(c.gone, 0.09 * red);
        let el = col(cells).grid(COLUMNS).gap(12.0).pads(0.0, 14.0, 0.0, 0.0).across(Place::Middle).back(back);
        let el = if on { el.put(blank(3.0, ROW).back(c.press).pin(Some(0.0), None, None, Some(0.0))) } else { el };
        let el = {
            let line = line.clone();
            el.over(move |page, on| if on { page.explain_line(&line) } else { page.unexplain() })
        };
        if line.small {
            return el;
        }
        let [a, b, node] = [(); 3].map(|_| line.node.clone());
        let el = el.press(move |page| page.choose_line(&a)).twice(move |page| page.toggle_line(&b)).stops(false);
        let Some(path) = place.filter(|_| !node.is_empty()) else { return el };
        let tagged = Tagged { name: line.name.clone(), paths: vec![path], what: Thing::Node(node.clone()) };
        el.menu(move |page, at| {
            page.choose_line(&node);
            page.open_tagger(tagged.clone(), at);
        })
    }

    fn explain_line(&mut self, line: &Line) {
        let Some(tree) = &self.tree else { return };
        let node = &line.node;
        let up = if line.small { &node[..] } else { node.split_last().map_or(&[][..], |(_, up)| up) };
        let around = (tree.title(up), tree.at(up).map_or(0, |i| tree.lines[i].size));
        let about = About { node: node.clone(), path: tree.path(node), name: line.name.clone(), size: line.size, files: line.files, file: line.file, small: line.small, gone: line.gone, around };
        self.explain_place(about, 450.0);
    }

    /// How the space is divided between types of files.
    fn types_pane(&mut self, f: &Found) -> El {
        let c = self.ui.c;
        const TYPES: [Track; 3] = [Track::Share(1.0), Track::Px(66.0), Track::Px(50.0)];
        let of = id("types");
        let bar = if self.ui.scroll(of).overflows() { BAR } else { 0.0 };
        let small = Font::new(12.0, 18.0);
        let head = col((text("File type", small, c.soft), text("Size", small, c.soft).right(), text("Files", small, c.soft).right()));
        let head = head.grid(TYPES).gap(8.0).h(33.0).pads(0.0, 14.0 + bar, 0.0, 14.0).across(Place::Middle);
        let named = |name: &str| if name.is_empty() { "No type".to_string() } else { format!(".{name}") };
        let whole = f.counted.max(1) as f32;
        let mut strip: Vec<El> = vec![];
        let mut left = 1.0;
        for (i, t) in f.types.iter().take(12).enumerate().filter(|(_, t)| t.size > 0) {
            let part = t.size as f32 / whole;
            left -= part;
            strip.push(col(()).back(colour_of_type(&t.name)).grows(part.max(1e-4)).least(2.0, 0.0).tip(named(&t.name)).id(id(("strip", i))));
        }
        strip.push(space().grows(left.max(1e-4)));
        let strip = row(strip).gap(2.0).h(8.0).radius(4.0).clips().back(c.ink.a(0.09)).margins(12.0, 14.0, 8.0, 14.0);
        const TOP: f32 = 28.0;
        let n = f.types.len();
        let mut rows = vec![];
        for i in self.ui.seen(of, TOP, ROW, n) {
            let t = &f.types[i];
            let line = id(("type", &t.name));
            let dot = blank(10.0, 10.0).radius(3.0).back(colour_of_type(&t.name));
            let name = row((dot, one(named(&t.name), LINE, c.ink))).gap(9.0).across(Place::Middle);
            let back = if self.ui.on(line) { c.raised } else if c.glass { c.panel.a(0.0) } else { c.panel };
            let el = col((name, text(size(t.size), LINE, c.ink).right(), text(number(t.files), LINE, c.soft).right()));
            let el = el.grid(TYPES).gap(8.0).pads(0.0, 14.0, 0.0, 14.0).across(Place::Middle).back(back).id(line).ring(-2.0);
            let el = el.pin(Some(i as f32 * ROW), Some(0.0), None, Some(0.0)).h(ROW);
            let place = if f.base.is_empty() { String::new() } else { format!(" path:\"{}\"", f.base) };
            let words = format!("ext:{}{place}", t.name);
            rows.push(if t.name.is_empty() { el } else { el.press(move |page| page.search_for(&words)) });
        }
        let edge = col(()).h(1.0).back(c.edge);
        panel((head, edge, col((strip, col(rows).h(n as f32 * ROW))).id(of).scrolls().grow()), &c).clips()
    }

    fn map_pane(&mut self) -> El {
        let c = self.ui.c;
        let Some(tree) = &self.tree else { return col(()) };
        let map = tree.map.clone();
        let root = map.borrow().root().to_vec();
        let steps: Vec<String> = (0..=root.len()).map(|n| tree.title(&root[..n])).collect();
        let hint = if tree.back.is_empty() { "Double-click a folder to zoom in" } else { "Press Esc to zoom out" };
        // It has become so much larger that there is more to show.
        let more = tree.wants == root && !map.borrow().is_empty() && map.borrow().pieces().is_some_and(|pieces| pieces > tree.pieces * 3 / 2);
        let crumbs = self.crumbs("map", steps, |page, n| page.zoom_to(n));
        let all = self.settings.split <= 0.0;
        let (sign, tip) = if all { (icons::REDUCE, "Bring the folder tree back") } else { (icons::EXPAND, "Give the map the whole page") };
        let button = self.small("map only", sign, (28.0, 26.0, 16.0), c.soft, c.ink.a(0.08)).radius(6.0).tip(tip).press(Page::map_only);
        let right = row((one(hint, SMALL, c.soft), button)).gap(10.0).across(Place::Middle).shrink();
        let head = row((crumbs, right)).gap(18.0).h(MAP_HEAD).pads(0.0, 1.0, 0.0, 6.0).across(Place::Middle).along(Place::Apart);
        if more {
            self.ask_map(root);
        }
        let of = id("map");
        let (poked, tagged) = (map.clone(), map.clone());
        let picture = canvas(map)
            .id(of)
            .poke(move |page, how, at| {
                let spot = poked.borrow().at(at).filter(|_| how != Poke::Out);
                if poked.borrow_mut().point(spot) {
                    page.ui.stale();
                }
                let Some(spot) = spot else { return page.unexplain() };
                page.ui.pointer = Pointer::Arrow;
                if how == Poke::Over {
                    return page.explain_spot(spot);
                }
                let Some(About { mut node, file, gone, .. }) = poked.borrow().about(spot) else { return };
                match how {
                    Poke::Press => page.show_line(node),
                    Poke::Twice if !gone => {
                        if file {
                            node.pop();
                        }
                        page.zoom_in(node);
                    }
                    _ => {}
                }
            })
            .menu(move |page, at| {
                let Some(r) = page.ui.rect(of) else { return };
                let map = tagged.borrow();
                let about = map.at((at.0 - r.x, at.1 - r.y)).and_then(|spot| map.about(spot));
                let Some(About { name, path, node, .. }) = about.filter(|about| !about.node.is_empty() && !about.gone) else { return };
                page.open_tagger(Tagged { name, paths: vec![path], what: Thing::Node(node) }, at);
            })
            .grow();
        panel((head, col(picture.grow()).radius(6.0).clips().grow()), &c).pads(0.0, 7.0, 7.0, 7.0)
    }

    fn tree_foot(&mut self) -> El {
        let c = self.ui.c;
        let chosen = self.tree.as_ref().and_then(|tree| {
            let node = tree.picked.as_ref()?;
            let line = &tree.lines[tree.at(node)?];
            let path = if node.is_empty() { tree.title(node) } else { tree.path(node) };
            Some((path, line.size, line.file, line.gone, node.clone()))
        });
        let Some((path, bytes, file, gone, node)) = chosen else {
            return foot(one(here!("Click a row or a block to select it. Right-click it to show it in File Explorer, copy its path or tag it.", "Click a row or a block to select it. Right-click it to show it in Finder, copy its path or tag it."), BODY, c.soft), vec![]);
        };
        if gone {
            let words = format!("{DELETED}, was {}. It stays here until the next scan.", size(bytes));
            return foot(row((one(path, BOLD, c.gone).struck(1.0), text(words, BODY, c.soft).wrap(Wrap::Cut))).gap(10.0).shrink(), vec![]);
        }
        let line = row((one(path, BOLD, c.ink), text(size(bytes), BODY, c.soft).wrap(Wrap::Cut))).gap(4.0).shrink();
        let [delete, show, shrink, shift] = [(); 4].map(|_| node.clone());
        let mut some = vec![];
        if !node.is_empty() {
            some.push(self.button("line delete", Look::Plain, Some(icons::BIN), "Delete").tip("Or press Delete").press(move |page| page.ask(Ask::DeleteNode { node: delete.clone() })));
        }
        some.push(self.button("line show", Look::Plain, None, here!("Show in File Explorer", "Show in Finder")).press(move |page| page.ask(Ask::OpenNode { node: show.clone() })));
        if !file && !node.is_empty() {
            if cfg!(windows) {
                some.push(self.button("line shrink", Look::Plain, None, "Shrink in place").press(move |page| page.aim(Ask::CompressNode { node: shrink.clone() })));
            }
            some.push(self.button("line move", Look::Plain, None, "Move to another drive").press(move |page| page.shift(Ask::MoveNode { node: shift.clone() })));
        }
        foot(line, some)
    }
}

const COLUMNS: [Track; 4] = [Track::Share(1.0), Track::Px(176.0), Track::Px(78.0), Track::Px(74.0)];

fn share_words(share: f32) -> String {
    let share = share * 100.0;
    if share < 10.0 { format!("{share:.1}%") } else { format!("{share:.0}%") }
}

#[cfg(test)]
mod tests {
    use super::super::told::Kid;
    use super::*;
    use std::collections::HashSet;

    fn kid(at: usize, size: u64, open: bool) -> Kid {
        Kid { at, name: format!("k{at}"), size, files: 1, file: !open, open, gone: false }
    }

    fn tree() -> Tree {
        let found = serde_json::json!({ "base": "C:", "drive": null, "whole": true, "items": [], "small": 0, "counted": 100, "files": 10, "types": [] });
        let mut tree = Tree::new(&serde_json::from_value(found).unwrap());
        assert!(tree.unfold(&vec![], Kids { shown: vec![kid(3, 60, true), kid(1, 30, false)], rest: 10, rest_files: 8 }));
        assert!(tree.unfold(&vec![3], Kids { shown: vec![kid(0, 50, false)], rest: 10, rest_files: 2 }));
        tree
    }

    fn lines(tree: &Tree) -> Vec<(String, u64)> {
        tree.lines.iter().map(|line| (line.name.clone(), line.size)).collect()
    }

    #[test]
    fn folders_open_and_fold() {
        let mut tree = tree();
        let names: Vec<_> = tree.lines.iter().map(|line| (line.name.as_str(), line.deep())).collect();
        assert_eq!(names, [("C:", 0), ("k3", 1), ("k0", 2), ("Smaller files", 2), ("k1", 1), ("Smaller files", 1)]);
        assert_eq!(tree.path(&[3, 0]), here!(r"C:\k3\k0", "C:/k3/k0"));
        assert!(!tree.unfold(&vec![3], Kids::default()), "it is open already");
        assert_eq!(tree.fold(1).len(), 2);
        assert_eq!((tree.lines.len(), tree.at(&[1])), (4, Some(2)));
        assert_eq!(tree.lines.iter().map(|line| line.id()).collect::<HashSet<_>>().len(), 4);
    }

    #[test]
    fn smaller_files_go_where_their_size_puts_them() {
        let mut tree = tree();
        assert!(tree.fold(1).len() == 2 && tree.unfold(&vec![3], Kids { shown: vec![kid(0, 20, false), kid(1, 5, false)], rest: 35, rest_files: 9 }));
        assert_eq!(lines(&tree)[1..5], [("k3".into(), 60), ("Smaller files".into(), 35), ("k0".into(), 20), ("k1".into(), 5)]);
    }

    #[test]
    fn what_is_deleted_stays_as_gone() {
        let away = |node: &[usize], trail: &[(u64, u64)]| Away { node: node.to_vec(), how: How::Gone, trail: trail.to_vec(), open: false };
        let gone = |tree: &Tree| tree.lines.iter().filter(|line| line.gone).map(|line| line.name.clone()).collect::<Vec<_>>();
        let mut tree = tree();
        tree.picked = Some(vec![3, 0]);
        tree.prune(&[away(&[3, 0], &[(50, 9), (10, 1), (50, 1)])]);
        // It keeps its size and its place, and the folders around it have less.
        let some = [("C:", 50), ("k1", 30), ("k3", 10), ("k0", 50), ("Smaller files", 10), ("Smaller files", 10)];
        assert_eq!(lines(&tree), some.map(|(name, size)| (name.to_string(), size)));
        assert_eq!((gone(&tree), tree.lines[2].share, tree.lines[3].share), (vec!["k0".into()], 0.2, 0.0));
        // Nothing else is left beside it, so the folder is chosen.
        assert_eq!(tree.picked, Some(vec![3]));
        // Then a whole folder, with what was gone from it before.
        tree.prune(&[away(&[3], &[(40, 8), (10, 1)])]);
        assert_eq!((gone(&tree), tree.picked.clone(), tree.lines.len()), (vec!["k3".into()], Some(vec![1]), 4));
        assert!(!tree.lines[2].can && tree.lines.last().unwrap().size == 10);
    }

    #[test]
    fn a_folder_that_was_emptied_can_still_be_opened() {
        let mut tree = tree();
        tree.prune(&[Away { node: vec![3], how: How::New, trail: vec![(40, 5), (0, 0)], open: true }]);
        let line = &tree.lines[tree.at(&[3]).unwrap()];
        assert!(line.can && !line.open && !line.gone && line.size == 0);
    }
}
