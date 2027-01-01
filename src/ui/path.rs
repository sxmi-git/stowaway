//! Reads the drawings of icons, which are written the way SVG writes paths.
//! Only what the icons use is understood.

use super::shape::Point;

/// Draws what is read.
pub trait Pen {
    fn begin(&mut self, at: Point);
    fn line(&mut self, to: Point);
    fn curve(&mut self, a: Point, b: Point, to: Point);
    /// Part of an oval that is `turn` degrees askew.
    fn arc(&mut self, size: (f32, f32), turn: f32, large: bool, clockwise: bool, to: Point);
    fn end(&mut self, closed: bool);
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.at += 1;
        }
    }

    fn letter(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.text.get(self.at).filter(|c| c.is_ascii_alphabetic())?;
        self.at += 1;
        Some(c)
    }

    /// Numbers may follow each other without a gap, as in `1.5-2` and `.5.5`.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let from = self.at;
        let mut dot = false;
        while let Some(c) = self.text.get(self.at) {
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if self.at == from => {}
                b'.' if !dot => dot = true,
                _ => break,
            }
            self.at += 1;
        }
        std::str::from_utf8(&self.text[from..self.at]).ok()?.parse().ok()
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.number()?;
        }
        Some(out)
    }
}

pub fn draw(path: &str, pen: &mut dyn Pen) {
    let mut read = Reader { text: path.as_bytes(), at: 0 };
    let (mut x, mut y, mut from) = (0.0f32, 0.0f32, (0.0, 0.0));
    let mut open = false;
    let mut how = 0;
    loop {
        let new = read.letter();
        how = new.unwrap_or(how);
        // More numbers after a move are lines.
        if new.is_none() {
            how = match how {
                b'M' => b'L',
                b'm' => b'l',
                other => other,
            };
        }
        let (ox, oy) = if how.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        match how.to_ascii_uppercase() {
            b'Z' if new.is_some() => {
                pen.end(true);
                (open, x, y) = (false, from.0, from.1);
                continue;
            }
            b'M' => {
                let Some([nx, ny]) = read.numbers() else { break };
                if open {
                    pen.end(false);
                }
                (x, y) = (ox + nx, oy + ny);
                from = (x, y);
                pen.begin(from);
                open = true;
                continue;
            }
            _ => {}
        }
        if !open {
            if new.is_none() {
                break;
            }
            pen.begin((x, y));
            open = true;
        }
        match how.to_ascii_uppercase() {
            b'L' => {
                let Some([nx, ny]) = read.numbers() else { break };
                (x, y) = (ox + nx, oy + ny);
                pen.line((x, y));
            }
            b'H' => {
                let Some(nx) = read.number() else { break };
                x = ox + nx;
                pen.line((x, y));
            }
            b'V' => {
                let Some(ny) = read.number() else { break };
                y = oy + ny;
                pen.line((x, y));
            }
            b'C' => {
                let Some([ax, ay, bx, by, nx, ny]) = read.numbers() else { break };
                (x, y) = (ox + nx, oy + ny);
                pen.curve((ox + ax, oy + ay), (ox + bx, oy + by), (x, y));
            }
            b'A' => {
                let Some([rx, ry, turn, large, sweep, nx, ny]) = read.numbers() else { break };
                (x, y) = (ox + nx, oy + ny);
                pen.arc((rx, ry), turn, large > 0.0, sweep > 0.0, (x, y));
            }
            _ => break,
        }
    }
    if open {
        pen.end(false);
    }
}
