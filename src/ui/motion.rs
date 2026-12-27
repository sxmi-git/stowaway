//! Movement: one set of speeds and curves for everything. Nothing swings past
//! where it is going.

use super::shape::Rect;
use windows_numerics::{Matrix3x2, Vector2};

/// Answers to the pointer, and whatever goes away. In milliseconds.
pub const QUICK: f32 = 130.0;
/// Something appears.
pub const SOON: f32 = 220.0;
/// Something travels.
pub const LONG: f32 = 340.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    Even,
    /// For colours.
    Ease,
    Out,
    /// Comes in and settles.
    Rest,
    /// Sets off gently as well.
    Travel,
}

impl Curve {
    pub fn at(self, t: f32) -> f32 {
        let (a, b, c, d) = match self {
            Curve::Even => return t.clamp(0.0, 1.0),
            Curve::Ease => (0.25, 0.1, 0.25, 1.0),
            Curve::Out => (0.0, 0.0, 0.58, 1.0),
            Curve::Rest => (0.22, 1.0, 0.36, 1.0),
            Curve::Travel => (0.4, 0.0, 0.1, 1.0),
        };
        if t <= 0.0 || t >= 1.0 {
            return t.clamp(0.0, 1.0);
        }
        let bend = |p: f32, q: f32, s: f32| {
            let r = 1.0 - s;
            3.0 * r * r * s * p + 3.0 * r * s * s * q + s * s * s
        };
        // Which way along the curve is this far to the right?
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = (low + high) / 2.0;
            if bend(a, c, middle) < t { low = middle } else { high = middle }
        }
        bend(b, d, (low + high) / 2.0)
    }
}

/// Fast at first, for things that fall or fill up.
pub fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// How far `t` is from one time to another.
pub fn span(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

pub fn between(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// How something is shown for now, compared with how it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub alpha: f32,
    pub x: f32,
    pub y: f32,
    /// How wide it is, measured from its left side.
    pub wide: f32,
    /// How much is cut off at the top, right, bottom and left, and how round
    /// the corners are then.
    pub cut: Option<([f32; 4], f32)>,
    /// How strongly it is marked.
    pub flash: f32,
}

impl Pose {
    pub const STILL: Pose = Pose { alpha: 1.0, x: 0.0, y: 0.0, wide: 1.0, cut: None, flash: 0.0 };
    pub const GONE: Pose = Pose { alpha: 0.0, ..Pose::STILL };

    pub fn moved(x: f32, y: f32) -> Pose {
        Pose { x, y, ..Pose::STILL }
    }

    pub fn a(self, alpha: f32) -> Pose {
        Pose { alpha, ..self }
    }

    fn toward(&self, to: &Pose, t: f32) -> Pose {
        let part = |a, b| between(a, b, t);
        let cut = match (self.cut, to.cut) {
            (None, None) => None,
            (a, b) => {
                let ((a, r), (b, q)) = (a.unwrap_or(([0.0; 4], 0.0)), b.unwrap_or(([0.0; 4], 0.0)));
                Some((std::array::from_fn(|i| part(a[i], b[i])), part(r, q)))
            }
        };
        Pose {
            alpha: part(self.alpha, to.alpha),
            x: part(self.x, to.x),
            y: part(self.y, to.y),
            wide: part(self.wide, to.wide),
            cut,
            flash: part(self.flash, to.flash),
        }
    }

    /// Two at once.
    pub fn with(&self, other: &Pose) -> Pose {
        Pose {
            alpha: self.alpha * other.alpha,
            x: self.x + other.x,
            y: self.y + other.y,
            wide: self.wide * other.wide,
            cut: self.cut.or(other.cut),
            flash: self.flash.max(other.flash),
        }
    }

    pub fn matrix(&self, r: &Rect) -> Matrix3x2 {
        if self.wide != 1.0 {
            return Matrix3x2::scale_around(self.wide, 1.0, Vector2 { X: r.x, Y: r.y }) * Matrix3x2::translation(self.x, self.y);
        }
        Matrix3x2::translation(self.x, self.y)
    }
}

/// One movement of one thing.
#[derive(Clone, Copy, Debug)]
pub struct Play {
    pub from: Pose,
    pub to: Pose,
    pub wait: f32,
    pub time: f32,
    pub curve: Curve,
    /// Stays as it was at the end.
    pub holds: bool,
    /// Of these there is one at a time.
    pub glides: bool,
    pub start: f64,
}

impl Play {
    pub fn new(from: Pose, to: Pose) -> Play {
        Play { from, to, wait: 0.0, time: SOON, curve: Curve::Rest, holds: false, glides: false, start: 0.0 }
    }

    pub fn appear() -> Play {
        Play::new(Pose::GONE, Pose::STILL).curve(Curve::Out)
    }

    /// From another place to its own.
    pub fn travel(x: f32, y: f32) -> Play {
        Play { glides: true, ..Play::new(Pose::moved(x, y), Pose::STILL).time(LONG).curve(Curve::Travel) }
    }

    pub fn time(self, time: f32) -> Play {
        Play { time, ..self }
    }

    pub fn wait(self, wait: f32) -> Play {
        Play { wait, ..self }
    }

    pub fn curve(self, curve: Curve) -> Play {
        Play { curve, ..self }
    }

    pub fn holds(self) -> Play {
        Play { holds: true, ..self }
    }

    pub fn over(&self, now: f64) -> bool {
        now - self.start >= (self.wait + self.time) as f64
    }

    pub fn pose(&self, now: f64) -> Pose {
        let t = ((now - self.start) as f32 - self.wait) / self.time;
        self.from.toward(&self.to, self.curve.at(t))
    }
}

/// A number on its way to another.
#[derive(Clone, Copy)]
pub struct Ease {
    from: f32,
    to: f32,
    start: f64,
    time: f32,
    curve: Curve,
}

impl Ease {
    pub fn at(value: f32) -> Ease {
        Ease { from: value, to: value, start: 0.0, time: 0.0, curve: Curve::Even }
    }

    pub fn value(&self, now: f64) -> f32 {
        if self.over(now) { self.to } else { between(self.from, self.to, self.curve.at((now - self.start) as f32 / self.time)) }
    }

    pub fn over(&self, now: f64) -> bool {
        now - self.start >= self.time as f64
    }

    /// Sets off to somewhere else from wherever it is.
    pub fn aim(&mut self, to: f32, now: f64, time: f32, curve: Curve) {
        if self.to != to {
            *self = Ease { from: self.value(now), to, start: now, time, curve };
        }
    }
}

/// A number that keeps close behind another, which only changes now and then.
/// The same on every screen, because it goes by time.
pub fn follow(at: f32, to: f32, passed: f32) -> f32 {
    let next = at + (to - at) * (1.0 - (-passed / 90.0).exp());
    if (to - next).abs() < to.abs() * 1e-4 { to } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_begin_and_end_where_they_should() {
        for curve in [Curve::Even, Curve::Ease, Curve::Out, Curve::Rest, Curve::Travel] {
            assert_eq!((curve.at(-1.0), curve.at(0.0), curve.at(1.0), curve.at(2.0)), (0.0, 0.0, 1.0, 1.0));
            // Never back, and never past the end.
            let all: Vec<f32> = (0..=50).map(|i| curve.at(i as f32 / 50.0)).collect();
            assert!(all.windows(2).all(|w| w[1] >= w[0] - 1e-3) && all.iter().all(|v| (0.0..=1.0).contains(v)), "{curve:?}");
        }
    }

    #[test]
    fn a_number_changes_its_mind_on_the_way() {
        let mut ease = Ease::at(0.0);
        ease.aim(10.0, 100.0, 50.0, Curve::Even);
        assert_eq!((ease.value(100.0), ease.value(125.0), ease.value(150.0)), (0.0, 5.0, 10.0));
        ease.aim(0.0, 125.0, 50.0, Curve::Even);
        assert_eq!((ease.value(125.0), ease.value(150.0), ease.value(200.0)), (5.0, 2.5, 0.0));
    }

    #[test]
    fn a_play_waits_moves_and_ends() {
        let play = Play { start: 1000.0, ..Play::travel(0.0, 40.0).wait(100.0) };
        assert_eq!(play.pose(1050.0).y, 40.0);
        assert!(play.pose(1200.0).y < 40.0 && play.pose(1200.0).y > 0.0);
        assert!(!play.over(1439.0) && play.over(1440.0));
        assert_eq!(play.pose(1440.0), Pose::STILL);
    }
}
