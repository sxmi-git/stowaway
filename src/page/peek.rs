//! What the pointer is on in the folder tree and on the map, on a card beside
//! it.

use super::bits::*;
use super::map::{About, colour_of_type, type_of};
use super::stack::colour_of;
use super::storage::verdict;
use super::told::Node;
use super::Page;
use crate::scan::{SEP, called};
use crate::app::Ask;
use crate::explain::Verdict;
use crate::ui::card::Card;
use crate::ui::el::{Id, id};
use std::rc::Rc;

/// The name of the fact that takes a look at the file itself.
const CHANGED: &str = "Changed";

fn card_of(node: &Node) -> Id {
    id(("card", node))
}

impl Page {
    /// Shows the card about something once the pointer has been there for so
    /// long.
    pub(super) fn explain_place(&mut self, about: About, wait: f64) {
        let of = if about.small { id(("small card", &about.node)) } else { card_of(&about.node) };
        if self.ui.explained() == Some(of) {
            return;
        }
        let card = self.card(&about);
        self.ui.explain(of, card, wait);
        if about.file && !about.gone && self.ui.explained() == Some(of) {
            // Not for everything that the pointer only passes.
            let ask: Rc<dyn Fn(&mut Page)> = Rc::new(move |page| {
                if page.ui.explained() == Some(of) {
                    page.ask(Ask::Peek { node: about.node.clone() });
                }
            });
            self.ui.later(40.0, ask);
        }
    }

    pub(super) fn explain_spot(&mut self, spot: usize) {
        let about = self.tree.as_ref().and_then(|tree| tree.map.borrow().about(spot));
        if let Some(about) = about {
            self.explain_place(about, 120.0);
        }
    }

    /// The pointer has left the map, or a line of the list.
    pub(super) fn unexplain(&mut self) {
        if let Some(of) = self.ui.explained() {
            self.ui.unexplain(of);
        }
    }

    fn card(&self, about: &About) -> Card {
        let c = self.ui.c;
        let About { path, size: bytes, files, file, small, gone, .. } = about;
        let kind = type_of(&about.name);
        let mark = if *gone { c.gone } else if *file { colour_of_type(&kind) } else if *small { c.unknown } else { c.yours };
        let title = if *small { count(*files, "smaller file") } else { about.name.clone() };
        let exact = if *bytes >= 1024 { format!(" ({} bytes)", number(*bytes)) } else { String::new() };
        let mut facts = vec![(if *gone { "It was" } else { "Size" }, format!("{}{exact}", size(*bytes)))];
        // Of the folder around it, and of everything that was scanned.
        let whole = self.found.as_ref().map(|f| (name_of(&called(&f.base)).to_string(), f.counted));
        let shares: Vec<String> = [Some(about.around.clone()), whole.clone()]
            .into_iter()
            .flatten()
            .filter(|(_, all)| *all > 0 && !gone && (*small || !about.node.is_empty()))
            .map(|(name, all)| format!("{} of {name}", percent((*bytes).min(all), all)))
            .collect();
        let same = about.node.len() + *small as usize <= 1;
        if !shares.is_empty() {
            facts.push(("Share", shares[..if same { 1 } else { shares.len() }].join(", ")));
        }
        match (*file, *small) {
            (true, _) => {
                facts.push(("Type", if kind.is_empty() { "No type".into() } else { format!(".{kind}") }));
                if !gone {
                    facts.push((CHANGED, "…".into()));
                }
            }
            (_, false) => facts.push(("Files", number(*files))),
            _ => {}
        }
        let tags: &[String] = if *small || *gone { &[] } else { self.tags.of(path) };
        if !tags.is_empty() {
            facts.push(("Tags", tags.join(", ")));
        }
        let note = if *gone {
            Some((c.gone, DELETED.to_string(), "It stays here in red until the next scan, so you can see what you deleted.".to_string()))
        } else if *small { Some((c.unknown, "Too small to show one by one".to_string(), "You can find them by name in Search.".to_string())) } else { self.known(path) };
        // All of the drive that a Mac starts from.
        let path = if path.is_empty() { SEP.to_string() } else { path.clone() };
        Card { mark, title, path, facts, note }
    }

    /// What is known about a place: that it is safe to delete, for example, and
    /// what it belongs to.
    fn known(&self, path: &str) -> Option<(crate::ui::colour::Colour, String, String)> {
        let found = self.found.as_ref()?;
        let all = found.items.iter().filter(|item| !item.gone).flat_map(|item| item.paths.iter().map(move |place| (place, item)));
        let within = |place: &str| path.strip_prefix(place).is_some_and(|rest| rest.is_empty() || rest.starts_with(SEP));
        let (place, item) = all.filter(|(place, _)| within(place)).max_by_key(|(place, _)| place.len())?;
        let kind = self.tags.look(item).0;
        if kind == Verdict::Unknown {
            return None;
        }
        let what = if place == path && item.paths.len() == 1 { item.what.clone() } else { format!("Part of {}. {}", item.name, item.what) };
        Some((colour_of(Some(kind), &self.ui.c), verdict(kind).to_string(), what.trim_end().to_string()))
    }

    pub(super) fn got_peek(&mut self, node: &Node, time: u64, full: u64) {
        self.ui.explain_more(card_of(node), |card| {
            card.facts.retain(|fact| fact.0 != CHANGED || time > 0);
            if let Some(fact) = card.facts.iter_mut().find(|fact| fact.0 == CHANGED) {
                fact.1 = day(time);
            }
            // Shrunk, or with holes in it.
            let shown = size(full);
            if !card.facts[0].1.starts_with(&shown) && card.facts.iter().all(|fact| fact.0 != "In full") {
                card.facts.insert(1, ("In full", shown));
            }
        });
    }
}
