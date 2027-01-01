//! Lays text out with DirectWrite.

use super::gfx::Result;
use super::glyphs::Run;
use super::shape::{Point, Rect};
use super::text::{Font, Marks, Side, Wrap};
use std::collections::HashMap;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Interface, w};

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

    #[cfg(test)]
    pub fn is_cut(&self) -> bool {
        let (mut lines, mut n) = ([DWRITE_LINE_METRICS::default()], 0);
        unsafe { self.layout.GetLineMetrics(Some(&mut lines), &mut n).unwrap() };
        n == 1 && lines[0].isTrimmed.as_bool()
    }
}

pub struct Setter {
    factory: IDWriteFactory,
    digits: IDWriteTypography,
    /// The names of the two typefaces, and how high and deep each reaches for
    /// every pixel of its size.
    faces: [(HSTRING, f32, f32); 2],
    formats: HashMap<(u32, u16, bool, u32), IDWriteTextFormat>,
    /// How many pixels of the screen one of ours is.
    scale: f32,
}

impl Setter {
    pub fn new(scale: f32) -> Result<Setter> {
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
            Ok(Setter { factory, digits, faces, formats: HashMap::new(), scale })
        }
    }

    pub fn rescale(&mut self, scale: f32) {
        self.scale = scale;
        self.formats.clear();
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

    pub fn make(&mut self, text: &str, font: Font, width: Option<f32>, wrap: Wrap, side: Side, marks: &Marks) -> Result<Shaped> {
        let format = self.format(&font)?;
        let letters: Vec<u16> = text.encode_utf16().collect();
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: letters.len() as u32 };
        unsafe {
            let layout = self.factory.CreateTextLayout(&letters, &format, width.unwrap_or(1e5), 1e5)?;
            layout.SetTypography(&self.digits, all)?;
            layout.SetWordWrapping(match wrap {
                Wrap::Cut => DWRITE_WORD_WRAPPING_NO_WRAP,
                Wrap::Words => DWRITE_WORD_WRAPPING_WRAP,
                Wrap::Anywhere => DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
            })?;
            if font.tight != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, -font.tight, 0.0, all)?;
            }
            for &(from, to) in marks {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_RANGE { startPosition: from, length: to - from })?;
            }
            if wrap == Wrap::Cut && width.is_some() {
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                let how = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                layout.SetTrimming(&how, &sign)?;
            }
            if width.is_some() {
                layout.SetTextAlignment(match side {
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
            Ok(Shaped { layout, runs, w, h: m.height, base: self.base(&font), marks: marks.clone() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_can_be_drawn_quickly() {
        let mut setter = Setter::new(1.0).unwrap();
        let mut runs = |text: &str, width| setter.make(text, Font::new(14.0, 21.0), width, Wrap::Cut, Side::Left, &vec![]).unwrap().runs;
        assert!(runs("Free up space", None).is_some());
        // Emoji have colours of their own.
        assert!(runs("Free up \u{1f5d1}\u{fe0f}", None).is_none());
        // The … is one by itself.
        assert!(runs("Free up space", Some(40.0)).is_some_and(|runs| runs.len() == 2 && runs[1].at.0 < 40.0));
    }
}
