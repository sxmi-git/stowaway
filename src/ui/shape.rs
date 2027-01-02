//! Points and boxes, in pixels of a screen at 100%.

pub type Point = (f32, f32);

/// For what isn't cut off by anything.
pub const EVERYWHERE: Rect = Rect { x: -1e6, y: -1e6, w: 2e6, h: 2e6 };

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn middle(&self) -> Point {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn has(&self, (x, y): Point) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// Smaller by this much on every side, or larger when it is below zero.
    pub fn inset(&self, by: f32) -> Rect {
        self.within([by; 4])
    }

    /// Smaller by so much at the top, right, bottom and left.
    pub fn within(&self, [top, right, bottom, left]: [f32; 4]) -> Rect {
        Rect::new(self.x + left, self.y + top, (self.w - left - right).max(0.0), (self.h - top - bottom).max(0.0))
    }

    pub fn moved(&self, (x, y): Point) -> Rect {
        Rect::new(self.x + x, self.y + y, self.w, self.h)
    }

    /// The part that both have.
    pub fn both(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }

    pub fn touches(&self, other: &Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
}

/// Whether a point is inside a shape with these corners.
pub fn inside(shape: &[Point], (x, y): Point) -> bool {
    let mut odd = false;
    for (i, &(ax, ay)) in shape.iter().enumerate() {
        let (bx, by) = shape[(i + shape.len() - 1) % shape.len()];
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            odd = !odd;
        }
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_found_in_shapes() {
        let diamond = [(0.0, 5.0), (10.0, 0.0), (20.0, 5.0), (10.0, 10.0)];
        assert!(inside(&diamond, (10.0, 5.0)) && inside(&diamond, (2.0, 5.0)));
        assert!(!inside(&diamond, (2.0, 1.0)) && !inside(&diamond, (21.0, 5.0)));
        assert_eq!(Rect::new(0.0, 0.0, 10.0, 10.0).both(&Rect::new(5.0, 8.0, 10.0, 10.0)), Rect::new(5.0, 8.0, 5.0, 2.0));
    }
}
