//! One line of text that can be typed in.

use super::{Key, Mods};

#[derive(Default)]
pub struct Edit {
    text: Vec<u16>,
    /// Where the next letter goes, and where a selection began.
    pub caret: usize,
    pub anchor: usize,
    /// How far it is moved to the left to keep that in view.
    pub shift: f32,
    /// When it was last touched, so that the caret is there right after.
    pub since: f64,
    most: usize,
    undo: Vec<(Vec<u16>, usize)>,
    redo: Vec<(Vec<u16>, usize)>,
    /// Typing on adds to the last step back.
    typing: bool,
}

/// What a key did.
#[derive(PartialEq, Debug)]
pub enum Did {
    Nothing,
    Moved,
    Changed,
    /// Put this on the clipboard, and whether the text has changed as well.
    Copy(String, bool),
    /// Whatever is on the clipboard should be typed.
    Paste,
}

impl Edit {
    pub fn new(most: usize) -> Edit {
        Edit { most, ..Default::default() }
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn set(&mut self, text: &str) {
        self.remember(false);
        self.text = text.encode_utf16().take(self.most).collect();
        (self.caret, self.anchor) = (self.text.len(), self.text.len());
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    pub fn chosen(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push((self.text.clone(), self.caret));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing;
    }

    /// Puts text where the caret is, in place of what is selected.
    pub fn type_in(&mut self, new: &str) -> bool {
        let new: Vec<u16> = new.chars().map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c }).filter(|c| !c.is_control()).collect::<String>().encode_utf16().collect();
        let (from, to) = self.chosen();
        if new.is_empty() || self.text.len() - (to - from) + new.len() > self.most {
            return false;
        }
        self.remember(new.len() == 1 && from == to && new[0] != b' ' as u16);
        self.text.splice(from..to, new.iter().copied());
        self.caret = from + new.len();
        self.anchor = self.caret;
        true
    }

    fn cut_out(&mut self, from: usize, to: usize) -> Did {
        if from == to {
            return Did::Nothing;
        }
        self.remember(false);
        self.text.drain(from..to);
        (self.caret, self.anchor) = (from, from);
        Did::Changed
    }

    /// The place before or after this one. Letters outside the basic set are
    /// two numbers that stay together.
    fn step(&self, at: usize, on: bool) -> usize {
        let pair = |i: usize| self.text.get(i).is_some_and(|c| (0xDC00..0xE000).contains(c));
        match on {
            true if at < self.text.len() => at + if pair(at + 1) { 2 } else { 1 },
            false if at > 0 => at - if at > 1 && pair(at - 1) { 2 } else { 1 },
            _ => at,
        }
    }

    fn word(&self, mut at: usize, on: bool) -> usize {
        let gap = |i: usize| self.text.get(i).is_none_or(|c| *c == b' ' as u16);
        if on {
            while at < self.text.len() && !gap(at) {
                at += 1;
            }
            while at < self.text.len() && gap(at) {
                at += 1;
            }
        } else {
            while at > 0 && gap(at - 1) {
                at -= 1;
            }
            while at > 0 && !gap(at - 1) {
                at -= 1;
            }
        }
        at
    }

    /// Selects the word around a place.
    pub fn choose_word(&mut self, at: usize) {
        let gap = |i: usize| self.text.get(i).is_none_or(|c| *c == b' ' as u16);
        let (mut from, mut to) = (at.min(self.text.len()), at.min(self.text.len()));
        while from > 0 && !gap(from - 1) {
            from -= 1;
        }
        while to < self.text.len() && !gap(to) {
            to += 1;
        }
        (self.anchor, self.caret) = (from, to);
    }

    fn go(&mut self, to: usize, keep: bool) -> Did {
        self.caret = to.min(self.text.len());
        if !keep {
            self.anchor = self.caret;
        }
        self.typing = false;
        Did::Moved
    }

    fn swap(&mut self, back: bool) -> Did {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some((text, caret)) = from.pop() else { return Did::Nothing };
        to.push((std::mem::replace(&mut self.text, text), self.caret));
        (self.caret, self.anchor, self.typing) = (caret.min(self.text.len()), caret.min(self.text.len()), false);
        Did::Changed
    }

    pub fn key(&mut self, key: Key, mods: Mods) -> Did {
        let (from, to) = self.chosen();
        let Mods { ctrl, shift, alt } = mods;
        match key {
            _ if alt => Did::Nothing,
            Key::Left if from != to && !shift && !ctrl => self.go(from, false),
            Key::Right if from != to && !shift && !ctrl => self.go(to, false),
            Key::Left | Key::Right => {
                let on = key == Key::Right;
                let at = if ctrl { self.word(self.caret, on) } else { self.step(self.caret, on) };
                self.go(at, shift)
            }
            Key::Home => self.go(0, shift),
            Key::End => self.go(self.text.len(), shift),
            Key::Backspace | Key::Delete if from != to && !(key == Key::Delete && shift) => self.cut_out(from, to),
            Key::Backspace => {
                let at = if ctrl { self.word(self.caret, false) } else { self.step(self.caret, false) };
                self.cut_out(at, self.caret)
            }
            Key::Delete if !shift => {
                let at = if ctrl { self.word(self.caret, true) } else { self.step(self.caret, true) };
                self.cut_out(self.caret, at)
            }
            Key::Letter('A') if ctrl => {
                self.select_all();
                Did::Moved
            }
            Key::Letter('C') | Key::Insert if ctrl && from != to => Did::Copy(String::from_utf16_lossy(&self.text[from..to]), false),
            Key::Letter('X') if ctrl && from != to => {
                let text = String::from_utf16_lossy(&self.text[from..to]);
                self.cut_out(from, to);
                Did::Copy(text, true)
            }
            Key::Letter('V') if ctrl => Did::Paste,
            Key::Insert if shift => Did::Paste,
            Key::Letter('Z') if ctrl => self.swap(!shift),
            Key::Letter('Y') if ctrl => self.swap(false),
            _ => Did::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };

    #[test]
    fn typing_moving_and_undoing() {
        let mut edit = Edit::new(30);
        for c in "beach".chars() {
            assert!(edit.type_in(&c.to_string()));
        }
        edit.type_in(" ");
        edit.type_in("2024");
        assert_eq!(edit.text(), "beach 2024");
        assert_eq!(edit.key(Key::Backspace, CTRL), Did::Changed);
        assert_eq!(edit.text(), "beach ");
        assert_eq!(edit.key(Key::Letter('Z'), CTRL), Did::Changed);
        assert_eq!(edit.text(), "beach 2024");
        edit.key(Key::Home, Mods::default());
        edit.key(Key::Right, SHIFT);
        edit.key(Key::Right, SHIFT);
        assert_eq!(edit.key(Key::Letter('X'), CTRL), Did::Copy("be".into(), true));
        assert_eq!(edit.text(), "ach 2024");
        edit.select_all();
        edit.type_in("x\r\ny");
        assert_eq!(edit.text(), "x  y");
        assert!(!edit.type_in(&"z".repeat(40)));
    }

    #[test]
    fn two_part_letters_stay_together() {
        let mut edit = Edit::new(30);
        edit.type_in("a😀b");
        edit.key(Key::Left, Mods::default());
        edit.key(Key::Backspace, Mods::default());
        assert_eq!(edit.text(), "ab");
    }
}
