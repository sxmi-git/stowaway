//! Text: which letters go where. Laying text out takes a while, so whatever was
//! needed lately is kept.

use super::glyphs::Run;
use super::shape::{Point, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Interface, Result, w};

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

/// Which letters are bold and underlined: from, to. Counted as Windows does.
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

/// Text that has been laid out.
pub struct Shaped {
    pub layout: IDWriteTextLayout,
    /// The same letters, quicker to draw. Not there if some have colours of
    /// their own.
    pub runs: Option<Vec<Run>>,
    pub w: f32,
    pub h: f32,
    /// Where the letters of the first line stand.
    pub base: f32,
    pub marks: Marks,
}

impl Shaped {
    /// The boxes around some of the letters.
    pub fn boxes(&self, from: u32, to: u32) -> Vec<Rect> {
        let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
        let mut n = 0;
        let ask = |found: &mut Vec<_>, n: &mut u32| unsafe { self.layout.HitTestTextRange(from, to - from, 0.0, 0.0, Some(found), n) };
        if ask(&mut found, &mut n).is_err() {
            found.resize(n as usize, Default::default());
            if ask(&mut found, &mut n).is_err() {
                return vec![];
            }
        }
        found.truncate(n as usize);
        found.iter().map(|m| Rect::new(m.left, m.top, m.width, m.height)).collect()
    }

    /// Between which letters a point is.
    pub fn at(&self, (x, y): Point) -> u32 {
        let (mut after, mut inside) = (BOOL(0), BOOL(0));
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = self.layout.HitTestPoint(x, y, &mut after, &mut inside, &mut hit);
        }
        hit.textPosition + if after.as_bool() { hit.length } else { 0 }
    }

    /// Where the gap before a letter is.
    pub fn gap(&self, letter: u32) -> f32 {
        let (mut x, mut y) = (0.0, 0.0);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = self.layout.HitTestTextPosition(letter, false, &mut x, &mut y, &mut hit);
        }
        x
    }
}

pub struct Letters {
    factory: IDWriteFactory,
    digits: IDWriteTypography,
    /// The names of the two typefaces, and how high and deep each reaches for
    /// every pixel of its size.
    faces: [(HSTRING, f32, f32); 2],
    /// How many pixels of the screen one of ours is.
    pub scale: f32,
    made: HashMap<Asked, (Rc<Shaped>, u32)>,
    formats: HashMap<(u32, u16, bool, u32), IDWriteTextFormat>,
    turn: u32,
}

impl Letters {
    pub fn new(scale: f32) -> Result<Letters> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // Figures of the same width, so that sizes line up below each other.
            let digits = factory.CreateTypography()?;
            digits.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let mut all = None;
            factory.GetSystemFontCollection(&mut all, false)?;
            let all = all.ok_or_else(windows::core::Error::empty)?;
            let face = |names: [&str; 2]| -> Result<(HSTRING, f32, f32)> {
                for name in names {
                    let name = HSTRING::from(name);
                    let (mut n, mut there) = (0, BOOL(0));
                    all.FindFamilyName(&name, &mut n, &mut there)?;
                    if there.as_bool() {
                        let font = all.GetFontFamily(n)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
                        let mut m = DWRITE_FONT_METRICS::default();
                        font.GetMetrics(&mut m);
                        let em = m.designUnitsPerEm as f32;
                        return Ok((name, m.ascent as f32 / em, m.descent as f32 / em));
                    }
                }
                Ok((HSTRING::from("Segoe UI"), 1.079, 0.251))
            };
            let faces = [face(["Segoe UI Variable Text", "Segoe UI"])?, face(["Segoe UI Variable Display", "Segoe UI"])?];
            Ok(Letters { factory, digits, faces, scale, made: HashMap::new(), formats: HashMap::new(), turn: 0 })
        }
    }

    /// Where the letters stand in a line, from its top. On a whole pixel.
    fn base(&self, font: &Font) -> f32 {
        let (_, up, down) = &self.faces[font.display as usize];
        let [up, down] = [up, down].map(|part| (part * font.size * self.scale).round());
        (((font.line * self.scale - up - down) / 2.0).floor() + up) / self.scale
    }

    fn format(&mut self, font: &Font) -> Result<IDWriteTextFormat> {
        let key = (font.size.to_bits(), font.weight, font.display, font.line.to_bits());
        if let Some(format) = self.formats.get(&key) {
            return Ok(format.clone());
        }
        let base = self.base(font);
        let format = unsafe {
            let face = &self.faces[font.display as usize].0;
            let weight = DWRITE_FONT_WEIGHT(font.weight as i32);
            let format = self.factory.CreateTextFormat(face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, font.size, w!("en-GB"))?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, font.line, base)?;
            format
        };
        self.formats.insert(key, format.clone());
        Ok(format)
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
        let shaped = Rc::new(self.make(&asked, font, width).expect("Windows could not lay out text"));
        self.made.insert(asked, (shaped.clone(), self.turn));
        shaped
    }

    fn make(&mut self, asked: &Asked, font: Font, width: Option<f32>) -> Result<Shaped> {
        let format = self.format(&font)?;
        let letters: Vec<u16> = asked.text.encode_utf16().collect();
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: letters.len() as u32 };
        unsafe {
            let layout = self.factory.CreateTextLayout(&letters, &format, width.unwrap_or(1e5), 1e5)?;
            layout.SetTypography(&self.digits, all)?;
            layout.SetWordWrapping(match asked.wrap {
                Wrap::Cut => DWRITE_WORD_WRAPPING_NO_WRAP,
                Wrap::Words => DWRITE_WORD_WRAPPING_WRAP,
                Wrap::Anywhere => DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
            })?;
            if font.tight != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, -font.tight, 0.0, all)?;
            }
            for &(from, to) in &asked.marks {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_RANGE { startPosition: from, length: to - from })?;
            }
            if asked.wrap == Wrap::Cut && width.is_some() {
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                let how = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                layout.SetTrimming(&how, &sign)?;
            }
            if width.is_some() {
                layout.SetTextAlignment(match asked.side {
                    Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                })?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            // Rounded up, or the last letter wouldn't fit in what was measured.
            let w = (m.widthIncludingTrailingWhitespace * self.scale).ceil() / self.scale;
            let runs = super::glyphs::runs(&self.factory, &layout);
            Ok(Shaped { layout, runs, w, h: m.height, base: self.base(&font), marks: asked.marks.clone() })
        }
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
            self.formats.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_measured_cut_and_wrapped() {
        let cut = |shaped: &Shaped| {
            let (mut lines, mut n) = ([DWRITE_LINE_METRICS::default()], 0);
            unsafe { shaped.layout.GetLineMetrics(Some(&mut lines), &mut n).unwrap() };
            n == 1 && lines[0].isTrimmed.as_bool()
        };
        let mut letters = Letters::new(1.0).unwrap();
        let font = Font::new(14.0, 21.0);
        let mut shape = |text: &str, width, wrap| letters.shape(text, font, width, wrap, Side::Left, &vec![]);
        let one = shape("Free up space", None, Wrap::Cut);
        assert!(one.w > 60.0 && one.w < 120.0 && one.h == 21.0 && !cut(&one));
        assert!(cut(&shape("Free up space", Some(40.0), Wrap::Cut)));
        assert!(!cut(&shape("Free up space", Some(one.w), Wrap::Cut)));
        assert_eq!(shape("Free up space", Some(60.0), Wrap::Words).h, 42.0);
        let path = r"C:\Users\sam\AppData\Local\Temp\something_very_long_without_any_spaces";
        assert!(shape(path, Some(80.0), Wrap::Anywhere).w <= 80.0);
        // The same figures take the same room.
        assert_eq!(shape("1111", None, Wrap::Cut).w, shape("8888", None, Wrap::Cut).w);
        // Emoji have colours of their own.
        assert!(one.runs.is_some() && shape("Free up \u{1f5d1}\u{fe0f}", None, Wrap::Cut).runs.is_none());
        let short = shape("Free up space", Some(40.0), Wrap::Cut);
        assert!(short.runs.as_ref().is_some_and(|runs| runs.len() == 2 && runs[1].at.0 < 40.0));
        assert_eq!(one.at((-5.0, 5.0)), 0);
        assert_eq!(one.at((500.0, 5.0)), 13);
        assert!(one.gap(4) > one.gap(3));
    }
}
