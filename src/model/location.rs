//! Unit-aware location and rotation, ported from `org.openpnp.model.Location`.

use std::fmt;

use anyhow::{Result, anyhow};

use super::point::Point;
use super::units::{Length, LengthUnit};
use crate::geometry::Pose;

/// A point with optional units plus a rotation in degrees.
///
/// Java's `Location` allows null units after XML/user construction. Methods
/// that need a unit return an error instead of panicking.
#[derive(Clone, Copy, Debug)]
pub struct Location {
    units: Option<LengthUnit>,
    x: f64,
    y: f64,
    z: f64,
    rotation: f64,
}

impl Default for Location {
    fn default() -> Self {
        Self::origin()
    }
}

impl Location {
    pub const fn new(units: LengthUnit, x: f64, y: f64, z: f64, rotation: f64) -> Self {
        Self {
            units: Some(units),
            x,
            y,
            z,
            rotation,
        }
    }

    pub const fn from_optional_units(
        units: Option<LengthUnit>,
        x: f64,
        y: f64,
        z: f64,
        rotation: f64,
    ) -> Self {
        Self {
            units,
            x,
            y,
            z,
            rotation,
        }
    }

    /// Java's `Location.origin`: millimeters at zero rotation.
    pub const fn origin() -> Self {
        Self::new(LengthUnit::Millimeters, 0.0, 0.0, 0.0, 0.0)
    }

    pub const fn x(self) -> f64 {
        self.x
    }

    pub const fn y(self) -> f64 {
        self.y
    }

    pub const fn z(self) -> f64 {
        self.z
    }

    pub const fn rotation(self) -> f64 {
        self.rotation
    }

    pub const fn units(self) -> Option<LengthUnit> {
        self.units
    }

    fn require_units(self) -> Result<LengthUnit> {
        self.units.ok_or_else(|| anyhow!("location has no units"))
    }

    /// Convert linear coordinates to `units`; rotation is unchanged.
    pub fn convert_to_units(self, units: LengthUnit) -> Result<Self> {
        let from = self.units.ok_or_else(|| anyhow!("location has no units"))?;
        if from == units {
            return Ok(self);
        }
        Ok(Self::new(
            units,
            Length::new(self.x, from).convert_to_units(units)?.value(),
            Length::new(self.y, from).convert_to_units(units)?.value(),
            Length::new(self.z, from).convert_to_units(units)?.value(),
            self.rotation,
        ))
    }

    pub fn linear_length_to(self, other: Self) -> Result<Length> {
        let distance = self.linear_distance_to(other)?;
        let units = self.units.ok_or_else(|| anyhow!("location has no units"))?;
        Ok(Length::new(distance, units))
    }

    pub fn xyz_length_to(self, other: Self) -> Result<Length> {
        let distance = self.xyz_distance_to(other)?;
        let units = self.units.ok_or_else(|| anyhow!("location has no units"))?;
        Ok(Length::new(distance, units))
    }

    pub fn linear_distance_to(self, other: Self) -> Result<f64> {
        let other = other.convert_to_units(self.require_units()?)?;
        Ok((self.x - other.x).hypot(self.y - other.y))
    }

    pub fn linear_distance_to_xy(self, x: f64, y: f64) -> f64 {
        (self.x - x).hypot(self.y - y)
    }

    pub fn xyz_distance_to(self, other: Self) -> Result<f64> {
        let other = other.convert_to_units(self.require_units()?)?;
        Ok(
            ((self.x - other.x).powi(2) + (self.y - other.y).powi(2) + (self.z - other.z).powi(2))
                .sqrt(),
        )
    }

    /// Distance including rotation with Java's `% 360` rotation difference.
    pub fn xyzc_distance_to(self, other: Self) -> Result<f64> {
        let other = other.convert_to_units(self.require_units()?)?;
        Ok(((self.x - other.x).powi(2)
            + (self.y - other.y).powi(2)
            + (self.z - other.z).powi(2)
            + ((self.rotation - other.rotation) % 360.0).powi(2))
        .sqrt())
    }

    pub fn linear_distance_to_line(self, a: Self, b: Self) -> Result<f64> {
        let units = self.require_units()?;
        let a = a.convert_to_units(units)?;
        let b = b.convert_to_units(units)?;
        let normal_length = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
        Ok(((self.x - a.x) * (b.y - a.y) - (self.y - a.y) * (b.x - a.x)).abs() / normal_length)
    }

    pub fn linear_distance_to_line_segment(self, a: Self, b: Self) -> Result<f64> {
        let units = self.require_units()?;
        let a = a.convert_to_units(units)?;
        let b = b.convert_to_units(units)?;
        let ab = Point::new(b.x - a.x, b.y - a.y);
        let ap = Point::new(self.x - a.x, self.y - a.y);
        let bp = Point::new(self.x - b.x, self.y - b.y);
        let e = ap.x * ab.x + ap.y * ab.y;
        if e <= 0.0 {
            return Ok(ap.distance());
        }
        let f = ab.x * ab.x + ab.y * ab.y;
        if e >= f {
            return Ok(bp.distance());
        }
        Ok((ap.x * ap.x + ap.y * ap.y - e * e / f).max(0.0).sqrt())
    }

    pub fn length_x(self) -> Length {
        Length::from_optional_units(self.x, self.units)
    }

    pub fn length_y(self) -> Length {
        Length::from_optional_units(self.y, self.units)
    }

    pub fn length_z(self) -> Length {
        Length::from_optional_units(self.z, self.units)
    }

    /// Subtract X, Y and Z in this location's units; rotation is unchanged.
    pub fn checked_subtract(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            self.x - other.x,
            self.y - other.y,
            self.z - other.z,
            self.rotation,
        ))
    }

    pub fn checked_subtract_with_rotation(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            self.x - other.x,
            self.y - other.y,
            self.z - other.z,
            self.rotation - other.rotation,
        ))
    }

    pub fn checked_add(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            self.x + other.x,
            self.y + other.y,
            self.z + other.z,
            self.rotation,
        ))
    }

    pub fn checked_add_with_rotation(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            self.x + other.x,
            self.y + other.y,
            self.z + other.z,
            self.rotation + other.rotation,
        ))
    }

    pub fn checked_multiply(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            self.x * other.x,
            self.y * other.y,
            self.z * other.z,
            self.rotation,
        ))
    }

    pub const fn scaled_axes(self, x: f64, y: f64, z: f64, rotation: f64) -> Self {
        Self {
            units: self.units,
            x: x * self.x,
            y: y * self.y,
            z: z * self.z,
            rotation: rotation * self.rotation,
        }
    }

    pub const fn scaled(self, factor: f64) -> Self {
        self.scaled_axes(factor, factor, factor, factor)
    }

    pub const fn inverted(self, x: bool, y: bool, z: bool, rotation: bool) -> Self {
        Self {
            units: self.units,
            x: if x { -self.x } else { self.x },
            y: if y { -self.y } else { self.y },
            z: if z { -self.z } else { self.z },
            rotation: if rotation {
                -self.rotation
            } else {
                self.rotation
            },
        }
    }

    pub fn unit_vector_to(self, other: Self) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        let vector = other.checked_subtract(self)?;
        let distance = self.xyz_distance_to(other)?;
        if distance == 0.0 {
            return Self::origin().convert_to_units(units);
        }
        let factor = 1.0 / distance;
        Ok(vector.scaled_axes(factor, factor, factor, 0.0))
    }

    pub fn dot_product(self, other: Self) -> Result<Length> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Length::new(
            self.x * other.x + self.y * other.y + self.z * other.z,
            units,
        ))
    }

    pub fn derive(
        self,
        x: Option<f64>,
        y: Option<f64>,
        z: Option<f64>,
        rotation: Option<f64>,
    ) -> Self {
        Self {
            units: self.units,
            x: x.unwrap_or(self.x),
            y: y.unwrap_or(self.y),
            z: z.unwrap_or(self.z),
            rotation: rotation.unwrap_or(self.rotation),
        }
    }

    pub fn derive_lengths(
        self,
        x: Option<Length>,
        y: Option<Length>,
        z: Option<Length>,
        rotation: Option<f64>,
    ) -> Result<Self> {
        let units = self.require_units()?;
        Ok(Self::new(
            units,
            x.map(|value| value.convert_to_units(units).map(Length::value))
                .transpose()?
                .unwrap_or(self.x),
            y.map(|value| value.convert_to_units(units).map(Length::value))
                .transpose()?
                .unwrap_or(self.y),
            z.map(|value| value.convert_to_units(units).map(Length::value))
                .transpose()?
                .unwrap_or(self.z),
            rotation.unwrap_or(self.rotation),
        ))
    }

    pub fn derive_from(
        self,
        other: Self,
        x: bool,
        y: bool,
        z: bool,
        rotation: bool,
    ) -> Result<Self> {
        let units = self.require_units()?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(
            units,
            if x { other.x } else { self.x },
            if y { other.y } else { self.y },
            if z { other.z } else { self.z },
            if rotation {
                other.rotation
            } else {
                self.rotation
            },
        ))
    }

    /// Rotate X/Y around the origin; Z and rotation stay unchanged.
    pub fn rotate_xy(self, angle: f64) -> Self {
        if angle == 0.0 {
            return self;
        }
        let mut normalized = angle;
        while normalized < 180.0 {
            normalized += 360.0;
        }
        while normalized > 180.0 {
            normalized -= 360.0;
        }
        let (sin, cos) = normalized.to_radians().sin_cos();
        Self {
            x: self.x * cos - self.y * sin,
            y: self.x * sin + self.y * cos,
            ..self
        }
    }

    pub fn rotate_xy_center_point(self, center: Self, angle: f64) -> Result<Self> {
        self.checked_subtract(center)?
            .rotate_xy(angle)
            .checked_add(center)
    }

    pub fn xy_point(self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Check whether `target` lies inside the rectangle from `origin` to this point.
    pub fn contains_location(self, origin: Self, target: Self) -> Result<bool> {
        let units = self.require_units()?;
        let target = target.convert_to_units(units)?;
        let origin = origin.convert_to_units(units)?;
        let x1 = origin.x;
        let y1 = origin.y;
        let x2 = x1 + self.x;
        let y2 = y1 + self.y;
        Ok(target.x >= x1 && target.x <= x2 && target.y > y1 && target.y < y2)
    }

    pub fn offset_with_rotation_from(self, base: Self) -> Result<Self> {
        let offset = self
            .convert_to_units(base.require_units()?)?
            .rotate_xy(base.rotation);
        base.checked_add_with_rotation(offset)
    }

    pub fn local_location_relative_to(self, base: Self) -> Result<Self> {
        Ok(self
            .checked_subtract_with_rotation(base)?
            .rotate_xy(-base.rotation))
    }

    pub fn is_initialized(self) -> bool {
        self != Self::origin()
    }

    /// Convert to the millimeter-based [`Pose`] used by existing Rust code.
    pub fn to_pose(self) -> Result<Pose> {
        let location = self.convert_to_units(LengthUnit::Millimeters)?;
        Ok(Pose {
            x_mm: location.x,
            y_mm: location.y,
            z_mm: location.z,
            rotation_deg: location.rotation,
        })
    }

    pub const fn from_pose(pose: Pose) -> Self {
        Self::new(
            LengthUnit::Millimeters,
            pose.x_mm,
            pose.y_mm,
            pose.z_mm,
            pose.rotation_deg,
        )
    }
}

impl TryFrom<Location> for Pose {
    type Error = anyhow::Error;

    fn try_from(location: Location) -> Result<Self> {
        location.to_pose()
    }
}

impl From<Pose> for Location {
    fn from(pose: Pose) -> Self {
        Self::from_pose(pose)
    }
}

impl PartialEq for Location {
    /// Unit-agnostic equality, matching Java's `Location.equals`.
    fn eq(&self, other: &Self) -> bool {
        match (self.units, other.units) {
            (Some(units), Some(_)) => match other.convert_to_units(units) {
                Ok(other) => {
                    self.x == other.x
                        && self.y == other.y
                        && self.z == other.z
                        && self.rotation == other.rotation
                }
                Err(_) => false,
            },
            (None, None) => {
                self.x == other.x
                    && self.y == other.y
                    && self.z == other.z
                    && self.rotation == other.rotation
            }
            _ => false,
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "({:.6}, {:.6}, {:.6}, {:.6} {})",
            self.x,
            self.y,
            self.z,
            self.rotation,
            self.units.map_or("?", LengthUnit::short_name)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Location;
    use crate::{
        geometry::Pose,
        model::{Length, LengthUnit, Point},
    };

    fn mm(x: f64, y: f64, z: f64, rotation: f64) -> Location {
        Location::new(LengthUnit::Millimeters, x, y, z, rotation)
    }

    #[test]
    fn converts_units_and_compares_unit_agnostically() {
        let location = Location::new(LengthUnit::Inches, 1.0, 2.0, 0.0, 45.0);
        let converted = location.convert_to_units(LengthUnit::Millimeters).unwrap();
        assert_eq!(converted.units(), Some(LengthUnit::Millimeters));
        assert!((converted.x() - 25.4).abs() < 1e-12);
        assert!((converted.y() - 50.8).abs() < 1e-12);
        assert_eq!(converted.z(), 0.0);
        assert_eq!(converted.rotation(), 45.0);
        assert_eq!(
            location,
            Location::new(LengthUnit::Millimeters, 25.4, 50.8, 0.0, 45.0)
        );
        assert_ne!(location, mm(25.4, 50.8, 0.0, 46.0));
        let with_z = Location::new(LengthUnit::Inches, 0.0, 0.0, 3.0, 0.0);
        assert!(
            (with_z
                .convert_to_units(LengthUnit::Millimeters)
                .unwrap()
                .z()
                - 76.2)
                .abs()
                < 1e-12
        );
        let bare = Location::from_optional_units(None, 1.0, 2.0, 3.0, 4.0);
        assert!(bare.convert_to_units(LengthUnit::Millimeters).is_err());
        assert_ne!(bare, mm(1.0, 2.0, 3.0, 4.0));
        assert_eq!(Location::origin().xy_point(), Point::new(0.0, 0.0));
    }

    #[test]
    fn distances_and_length_components_follow_java() {
        let a = mm(0.0, 0.0, 0.0, 0.0);
        let b = mm(3.0, 4.0, 12.0, 90.0);
        assert_eq!(a.linear_distance_to(b).unwrap(), 5.0);
        assert_eq!(a.linear_distance_to_xy(3.0, 4.0), 5.0);
        assert_eq!(a.xyz_distance_to(b).unwrap(), 13.0);
        assert_eq!(
            a.xyzc_distance_to(b).unwrap(),
            (13.0_f64.powi(2) + 90.0_f64.powi(2)).sqrt()
        );
        assert_eq!(
            a.linear_length_to(b).unwrap(),
            Length::new(5.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            a.xyz_length_to(b).unwrap(),
            Length::new(13.0, LengthUnit::Millimeters)
        );
        assert_eq!(b.length_x(), Length::new(3.0, LengthUnit::Millimeters));
        assert_eq!(b.length_y(), Length::new(4.0, LengthUnit::Millimeters));
        assert_eq!(b.length_z(), Length::new(12.0, LengthUnit::Millimeters));
        let line = mm(0.0, 10.0, 0.0, 0.0);
        let line_a = mm(0.0, 0.0, 0.0, 0.0);
        let line_b = mm(10.0, 0.0, 0.0, 0.0);
        assert!((line.linear_distance_to_line(line_a, line_b).unwrap() - 10.0).abs() < 1e-12);
        assert!(
            (line
                .linear_distance_to_line_segment(line_a, line_b)
                .unwrap()
                - 10.0)
                .abs()
                < 1e-12
        );
        let outside = mm(-3.0, 4.0, 0.0, 0.0);
        assert_eq!(
            outside
                .linear_distance_to_line_segment(line_a, line_b)
                .unwrap(),
            5.0
        );
        let beyond = mm(13.0, 4.0, 0.0, 0.0);
        assert_eq!(
            beyond
                .linear_distance_to_line_segment(line_a, line_b)
                .unwrap(),
            5.0
        );
    }

    #[test]
    fn arithmetic_derivation_and_rotation_follow_java() {
        let a = mm(1.0, 2.0, 3.0, 30.0);
        let b = Location::new(LengthUnit::Centimeters, 0.5, 0.5, 0.5, 15.0);
        assert_eq!(a.checked_add(b).unwrap(), mm(6.0, 7.0, 8.0, 30.0));
        assert_eq!(
            a.checked_add_with_rotation(b).unwrap(),
            mm(6.0, 7.0, 8.0, 45.0)
        );
        assert_eq!(a.checked_subtract(b).unwrap(), mm(-4.0, -3.0, -2.0, 30.0));
        assert_eq!(
            a.checked_subtract_with_rotation(b).unwrap(),
            mm(-4.0, -3.0, -2.0, 15.0)
        );
        assert_eq!(
            a.checked_multiply(mm(2.0, 3.0, 4.0, 0.0)).unwrap(),
            mm(2.0, 6.0, 12.0, 30.0)
        );
        assert_eq!(a.scaled_axes(2.0, 3.0, 4.0, 0.0), mm(2.0, 6.0, 12.0, 0.0));
        assert_eq!(a.scaled(2.0), mm(2.0, 4.0, 6.0, 60.0));
        assert_eq!(
            a.inverted(true, false, true, true),
            mm(-1.0, 2.0, -3.0, -30.0)
        );
        assert_eq!(
            a.derive(Some(9.0), None, Some(8.0), None),
            mm(9.0, 2.0, 8.0, 30.0)
        );
        assert_eq!(
            a.derive_lengths(
                Some(Length::new(1.0, LengthUnit::Centimeters)),
                None,
                None,
                Some(10.0)
            )
            .unwrap(),
            mm(10.0, 2.0, 3.0, 10.0)
        );
        assert_eq!(
            a.derive_from(b, true, false, true, false).unwrap(),
            mm(5.0, 2.0, 5.0, 30.0)
        );
        assert_eq!(
            a.dot_product(mm(2.0, 3.0, 4.0, 0.0)).unwrap(),
            Length::new(20.0, LengthUnit::Millimeters)
        );
        let vector = mm(0.0, 0.0, 0.0, 0.0)
            .unit_vector_to(mm(3.0, 4.0, 0.0, 0.0))
            .unwrap();
        assert!((vector.x() - 0.6).abs() < 1e-12);
        assert!((vector.y() - 0.8).abs() < 1e-12);
        assert_eq!(vector.rotation(), 0.0);
        assert_eq!(a.rotate_xy(0.0), a);
        let rotated = mm(1.0, 0.0, 5.0, 7.0).rotate_xy(90.0);
        assert!(rotated.x().abs() < 1e-12);
        assert!((rotated.y() - 1.0).abs() < 1e-12);
        assert_eq!(rotated.z(), 5.0);
        assert_eq!(rotated.rotation(), 7.0);
        let around = mm(2.0, 1.0, 0.0, 0.0)
            .rotate_xy_center_point(mm(1.0, 1.0, 0.0, 0.0), 90.0)
            .unwrap();
        assert!((around.x() - 1.0).abs() < 1e-12);
        assert!((around.y() - 2.0).abs() < 1e-12);
    }

    #[test]
    fn contains_local_frame_and_pose_roundtrip() {
        let size = mm(10.0, 20.0, 0.0, 0.0);
        let origin = mm(5.0, 5.0, 0.0, 0.0);
        assert!(
            size.contains_location(origin, mm(15.0, 24.9, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            !size
                .contains_location(origin, mm(15.0, 25.0, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            !size
                .contains_location(origin, mm(15.0, 5.0, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            size.contains_location(origin, mm(5.0, 10.0, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            !size
                .contains_location(origin, mm(4.9, 10.0, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            !size
                .contains_location(origin, mm(15.1, 10.0, 0.0, 0.0))
                .unwrap()
        );
        assert!(
            !size
                .contains_location(origin, mm(15.0, 25.1, 0.0, 0.0))
                .unwrap()
        );
        let local = mm(1.0, 0.0, 0.0, 10.0);
        let base = mm(10.0, 20.0, 3.0, 90.0);
        let global = local.offset_with_rotation_from(base).unwrap();
        assert_eq!(global, mm(10.0, 21.0, 3.0, 100.0));
        assert!(
            global
                .local_location_relative_to(base)
                .unwrap()
                .xyzc_distance_to(local)
                .unwrap()
                < 1e-12
        );
        let pose = Pose {
            x_mm: 1.0,
            y_mm: 2.0,
            z_mm: 3.0,
            rotation_deg: 4.0,
        };
        let location = Location::from(pose);
        assert_eq!(location.to_pose().unwrap(), pose);
        assert_eq!(Pose::try_from(location).unwrap(), pose);
        assert!(!Location::origin().is_initialized());
        assert!(mm(1.0, 0.0, 0.0, 0.0).is_initialized());
        assert_eq!(
            mm(1.0, 2.0, 3.0, 4.0).to_string(),
            "(1.000000, 2.000000, 3.000000, 4.000000 mm)"
        );
    }
}
