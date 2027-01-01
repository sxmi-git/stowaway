//! How things are moved, turned and stretched, the way Windows counts it too.

use std::ops::Mul;

#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(non_snake_case)]
pub struct Vector2 {
    pub X: f32,
    pub Y: f32,
}

/// A point goes through it from the left: `(x, y, 1) * matrix`.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
#[allow(non_snake_case)]
pub struct Matrix3x2 {
    pub M11: f32,
    pub M12: f32,
    pub M21: f32,
    pub M22: f32,
    pub M31: f32,
    pub M32: f32,
}

impl Matrix3x2 {
    pub const fn identity() -> Self {
        Self::translation(0.0, 0.0)
    }

    pub const fn translation(x: f32, y: f32) -> Self {
        Self { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: y }
    }

    pub fn scale_around(x: f32, y: f32, middle: Vector2) -> Self {
        Self { M11: x, M12: 0.0, M21: 0.0, M22: y, M31: middle.X - x * middle.X, M32: middle.Y - y * middle.Y }
    }

    pub fn rotation_around(degrees: f32, middle: Vector2) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let Vector2 { X, Y } = middle;
        Self { M11: cos, M12: sin, M21: -sin, M22: cos, M31: X * (1.0 - cos) + Y * sin, M32: Y * (1.0 - cos) - X * sin }
    }
}

impl Mul for Matrix3x2 {
    type Output = Self;

    /// First this one, then the other.
    fn mul(self, then: Self) -> Self {
        Self {
            M11: self.M11 * then.M11 + self.M12 * then.M21,
            M12: self.M11 * then.M12 + self.M12 * then.M22,
            M21: self.M21 * then.M11 + self.M22 * then.M21,
            M22: self.M21 * then.M12 + self.M22 * then.M22,
            M31: self.M31 * then.M11 + self.M32 * then.M21 + then.M31,
            M32: self.M31 * then.M12 + self.M32 * then.M22 + then.M32,
        }
    }
}
