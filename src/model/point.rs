//! 2D point with Java OpenPnP arithmetic.
//!
//! Ported from `org.openpnp.model.Point`. Values are unitless until assigned a
//! meaning by a caller, matching the Java class.

use std::fmt;
use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Length of the position vector.
    pub fn distance(self) -> f64 {
        self.x.hypot(self.y)
    }
}

impl From<[f64; 2]> for Point {
    fn from([x, y]: [f64; 2]) -> Self {
        Self { x, y }
    }
}

impl From<Point> for [f64; 2] {
    fn from(point: Point) -> Self {
        [point.x, point.y]
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }
}

impl Mul<f64> for Point {
    type Output = Self;

    fn mul(self, factor: f64) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
        }
    }
}

impl Div<f64> for Point {
    type Output = Self;

    fn div(self, divisor: f64) -> Self {
        Self {
            x: self.x / divisor,
            y: self.y / divisor,
        }
    }
}

impl fmt::Display for Point {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "({:.6}, {:.6})", self.x, self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::Point;

    #[test]
    fn arithmetic_and_distance_follow_java_point() {
        let a = Point::new(1.5, -2.0);
        let b = Point::new(0.5, 2.0);
        assert_eq!(a + b, Point::new(2.0, 0.0));
        assert_eq!(a - b, Point::new(1.0, -4.0));
        assert_eq!(b * 2.0, Point::new(1.0, 4.0));
        assert_eq!(b / 2.0, Point::new(0.25, 1.0));
        assert_eq!(Point::new(3.0, 4.0).distance(), 5.0);
        assert_eq!(Point::from([1.5, -2.0]), a);
        assert_eq!(<[f64; 2]>::from(a), [1.5, -2.0]);
        assert_eq!(Point::new(3.0, 4.0).to_string(), "(3.000000, 4.000000)");
    }
}
