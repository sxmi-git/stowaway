//! Lays text out with Core Text.

use super::gfx::{Lost, Result};
use super::shape::{Point, Rect};
use super::text::{Font, Marks, Side, Wrap};
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_core_foundation::{CFBoolean, CFMutableAttributedString, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint};
use objc2_core_text::*;
use std::collections::HashMap;
use std::ptr::null_mut;

/// One line of a text.
pub struct Line {
    pub letters: CFRetained<CTLine>,
    /// Where it begins, and where its letters stand.
    pub x: f32,
    pub y: f32,
    /// Its letters, counted in UTF-16.
    from: usize,
    to: usize,
}

impl Line {
    fn wide(&self) -> f32 {
        wide(&self.letters)
    }

    /// How far from its beginning the gap before a letter is.
    fn gap(&self, letter: usize) -> f32 {
        unsafe { self.letters.offset_for_string_index(letter.clamp(self.from, self.to) as _, null_mut()) as f32 }
    }
}

/// Text that has been laid out.
pub struct Shaped {
    pub lines: Vec<Line>,
    pub w: f32,
    pub h: f32,
    /// Where the letters of the first line stand.
    pub base: f32,
    pub marks: Marks,
    #[cfg(test)]
    cut: bool,
}

impl Shaped {
    fn high(&self) -> f32 {
        self.h / self.lines.len() as f32
    }

    /// The boxes around some of the letters.
    pub fn boxes(&self, from: u32, to: u32) -> Vec<Rect> {
        let (from, to) = (from as usize, to as usize);
        let lines = self.lines.iter().enumerate().filter(|(_, line)| from < line.to && to > line.from);
        lines
            .map(|(n, line)| {
                let (left, right) = (line.gap(from), if to >= line.to { line.wide() } else { line.gap(to) });
                Rect::new(line.x + left.min(right), n as f32 * self.high(), (right - left).abs(), self.high())
            })
            .collect()
    }

    /// Between which letters a point is.
    pub fn at(&self, (x, y): Point) -> u32 {
        let n = ((y / self.high()).max(0.0) as usize).min(self.lines.len() - 1);
        let line = &self.lines[n];
        let found = unsafe { line.letters.string_index_for_position(CGPoint::new((x - line.x) as f64, 0.0)) };
        (found.max(0) as usize).clamp(line.from, line.to) as u32
    }

    /// Where the gap before a letter is.
    pub fn gap(&self, letter: u32) -> f32 {
        let letter = letter as usize;
        let line = self.lines.iter().rfind(|line| line.from <= letter).unwrap_or(&self.lines[0]);
        line.x + line.gap(letter)
    }

    #[cfg(test)]
    pub fn is_cut(&self) -> bool {
        self.cut
    }
}

fn wide(line: &CTLine) -> f32 {
    unsafe { line.typographic_bounds(null_mut(), null_mut(), null_mut()) as f32 }
}

pub struct Setter {
    faces: HashMap<(u32, u16), Retained<NSFont>>,
    /// How many pixels of the screen one of ours is.
    scale: f32,
}

impl Setter {
    pub fn new(scale: f32) -> Result<Setter> {
        Ok(Setter { faces: HashMap::new(), scale })
    }

    pub fn rescale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// The font of the system. Its figures all have the same width, so that
    /// sizes line up below each other.
    fn face(&mut self, size: f32, weight: u16) -> Retained<NSFont> {
        let face = self.faces.entry((size.to_bits(), weight)).or_insert_with(|| {
            let weight = unsafe {
                match weight {
                    ..450 => NSFontWeightRegular,
                    450..550 => NSFontWeightMedium,
                    550..650 => NSFontWeightSemibold,
                    _ => NSFontWeightBold,
                }
            };
            NSFont::monospacedDigitSystemFontOfSize_weight(size as f64, weight)
        });
        face.clone()
    }

    /// Where the letters stand in a line, from its top. On a whole pixel.
    fn base(&self, face: &NSFont, font: &Font) -> f32 {
        let [up, down] = [face.ascender(), -face.descender()].map(|part| (part as f32 * self.scale).round());
        (((font.line * self.scale - up - down) / 2.0).floor() + up) / self.scale
    }

    pub fn make(&mut self, text: &str, font: Font, width: Option<f32>, wrap: Wrap, side: Side, marks: &Marks) -> Result<Shaped> {
        let face = self.face(font.size, font.weight);
        let base = self.base(&face, &font);
        let letters: Vec<u16> = text.encode_utf16().collect();
        let long = letters.len();
        let set = CFMutableAttributedString::new(None, 0).ok_or(Lost)?;
        let give = |range: (usize, usize), name: &CFString, value: &CFType| unsafe {
            CFMutableAttributedString::set_attribute(Some(&set), span(range.0, range.1), Some(name), Some(value));
        };
        // The two kinds of fonts are the same thing.
        let as_type = |face: &NSFont| unsafe { &*(face as *const NSFont as *const CFType) };
        unsafe {
            CFMutableAttributedString::replace_string(Some(&set), span(0, 0), Some(&CFString::from_str(text)));
            give((0, long), kCTFontAttributeName, as_type(&face));
            // They take the colour that is set when they are drawn.
            give((0, long), kCTForegroundColorFromContextAttributeName, CFBoolean::new(true).as_ref());
            if font.tight != 0.0 {
                give((0, long), kCTKernAttributeName, CFNumber::new_f64(-font.tight as f64).as_ref());
            }
            for &(from, to) in marks {
                let bold = self.face(font.size, 700);
                give((from as usize, (to as usize).min(long)), kCTFontAttributeName, as_type(&bold));
            }
        }

        let limit = width.filter(|_| wrap != Wrap::Cut).unwrap_or(1e6) as f64;
        let setter = unsafe { CTTypesetter::with_attributed_string(set.as_ref()) };
        let mut lines = vec![];
        let mut from = 0;
        #[cfg(test)]
        let mut cut = false;
        loop {
            let many = unsafe { setter.suggest_line_break(from as _, limit) }.max(1) as usize;
            let next = (from + many).min(long);
            let broken = next > from && letters[next - 1] == b'\n' as u16;
            let to = if broken { next - 1 } else { next };
            let mut line = unsafe { setter.line(span(from, to)) };
            if let Some(width) = width.filter(|width| wrap == Wrap::Cut && wide(&line) > width + 0.01) {
                let mut dots = CFMutableAttributedString::new(None, 0).ok_or(Lost)?;
                unsafe {
                    CFMutableAttributedString::replace_attributed_string(Some(&mut dots), span(0, 0), Some(set.as_ref()));
                    CFMutableAttributedString::replace_string(Some(&dots), span(0, long), Some(&CFString::from_static_str("…")));
                    let dots = CTLine::with_attributed_string(dots.as_ref());
                    if let Some(short) = line.truncated_line(width as f64, CTLineTruncationType::End, Some(&dots)) {
                        line = short;
                    }
                }
                #[cfg(test)]
                {
                    cut = true;
                }
            }
            lines.push(Line { letters: line, x: 0.0, y: lines.len() as f32 * font.line + base, from, to });
            from = next;
            if from >= long && !broken {
                break;
            }
        }
        let widest = lines.iter().map(Line::wide).fold(0.0, f32::max);
        if let Some(width) = width {
            for line in &mut lines {
                let room = width - (line.wide() - unsafe { line.letters.trailing_whitespace_width() } as f32);
                line.x = match side {
                    Side::Left => 0.0,
                    Side::Middle => (room / 2.0 * self.scale).round() / self.scale,
                    Side::Right => room,
                };
            }
        }
        // Rounded up, or the last letter wouldn't fit in what was measured.
        let w = (widest * self.scale).ceil() / self.scale;
        Ok(Shaped {
            w,
            h: lines.len() as f32 * font.line,
            lines,
            base,
            marks: marks.clone(),
            #[cfg(test)]
            cut,
        })
    }
}

fn span(from: usize, to: usize) -> CFRange {
    CFRange { location: from as _, length: to.saturating_sub(from) as _ }
}
