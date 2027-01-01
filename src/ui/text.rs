//! Text: which letters go where. Laying text out takes a while, so whatever was
//! needed lately is kept.

use super::gfx::Result;
use super::setter::Setter;
pub use super::setter::Shaped;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Font {
    pub size: f32,
    pub weight: u16,
    /// For headings and large figures.
    pub display: bool,
    /// The height of a line.
    pub line: f32,
    /// How much closer the letters are.
    pub tight: f32,
}

impl Font {
    pub const fn new(size: f32, line: f32) -> Font {
        Font { size, weight: 400, display: false, line, tight: 0.0 }
    }
}

/// What happens to text that is wider than its place.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Wrap {
    /// Cut off, with … at the end.
    Cut,
    /// More lines, broken between words.
    Words,
    /// More lines, broken anywhere if a word is too long. For paths.
    Anywhere,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// Which letters are bold and underlined: from, to. Counted in UTF-16, as Windows
/// and macOS do.
pub type Marks = Vec<(u32, u32)>;

#[derive(PartialEq, Eq, Hash)]
struct Asked {
    text: String,
    font: (u32, u16, bool, u32, u32),
    width: u32,
    wrap: Wrap,
    side: Side,
    marks: Marks,
}

fn asked(text: &str, font: Font, width: Option<f32>, wrap: Wrap, side: Side, marks: &Marks) -> Asked {
    Asked {
        text: text.to_string(),
        font: (font.size.to_bits(), font.weight, font.display, font.line.to_bits(), font.tight.to_bits()),
        width: width.unwrap_or(f32::INFINITY).to_bits(),
        wrap,
        side,
        marks: marks.clone(),
    }
}

pub struct Letters {
    setter: Setter,
    pub scale: f32,
    made: HashMap<Asked, (Rc<Shaped>, u32)>,
    turn: u32,
}

impl Letters {
    pub fn new(scale: f32) -> Result<Letters> {
        Ok(Letters { setter: Setter::new(scale)?, scale, made: HashMap::new(), turn: 0 })
    }

    /// How wide a text is that was laid out lately with as much room as it
    /// liked.
    pub fn known(&self, text: &str, font: Font, wrap: Wrap, side: Side, marks: &Marks) -> Option<f32> {
        self.made.get(&asked(text, font, None, wrap, side, marks)).map(|(shaped, _)| shaped.w)
    }

    /// Lays text out in `width`, or as wide as it likes.
    pub fn shape(&mut self, text: &str, font: Font, width: Option<f32>, wrap: Wrap, side: Side, marks: &Marks) -> Rc<Shaped> {
        let asked = asked(text, font, width, wrap, side, marks);
        if let Some((shaped, used)) = self.made.get_mut(&asked) {
            *used = self.turn;
            return shaped.clone();
        }
        let shaped = Rc::new(self.setter.make(text, font, width, wrap, side, marks).expect("text could not be laid out"));
        self.made.insert(asked, (shaped.clone(), self.turn));
        shaped
    }

    /// Called once for every picture that is drawn: forgets what wasn't needed
    /// for a while.
    pub fn turn(&mut self) {
        self.turn = self.turn.wrapping_add(1);
        if self.turn.is_multiple_of(240) || self.made.len() > 6000 {
            let now = self.turn;
            self.made.retain(|_, (_, used)| now.wrapping_sub(*used) < 120);
        }
    }

    pub fn rescale(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            self.made.clear();
            self.setter.rescale(scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_measured_cut_and_wrapped() {
        let mut letters = Letters::new(1.0).unwrap();
        let font = Font::new(14.0, 21.0);
        let mut shape = |text: &str, width, wrap| letters.shape(text, font, width, wrap, Side::Left, &vec![]);
        let one = shape("Free up space", None, Wrap::Cut);
        assert!(one.w > 60.0 && one.w < 120.0 && one.h == 21.0 && !one.is_cut());
        assert!(shape("Free up space", Some(40.0), Wrap::Cut).is_cut());
        assert!(!shape("Free up space", Some(one.w), Wrap::Cut).is_cut());
        assert_eq!(shape("Free up space", Some(60.0), Wrap::Words).h, 42.0);
        let path = r"C:\Users\sam\AppData\Local\Temp\something_very_long_without_any_spaces";
        assert!(shape(path, Some(80.0), Wrap::Anywhere).w <= 80.0);
        // The same figures take the same room.
        assert_eq!(shape("1111", None, Wrap::Cut).w, shape("8888", None, Wrap::Cut).w);
        assert_eq!(one.at((-5.0, 5.0)), 0);
        assert_eq!(one.at((500.0, 5.0)), 13);
        assert!(one.gap(4) > one.gap(3));
    }
}
