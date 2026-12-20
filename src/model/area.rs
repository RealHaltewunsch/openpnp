//! Area units and quantities, ported from `org.openpnp.model.AreaUnit` and
//! `org.openpnp.model.Area`.
//!
//! Conversion uses square millimeters as the base, derived from the matching
//! Java [`LengthUnit`] conversion factors.

use std::fmt;

use super::units::{Length, LengthUnit};

/// Units of two-dimensional space. Names match the Java enum and XML values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AreaUnit {
    SquareMeters,
    SquareCentimeters,
    SquareMillimeters,
    SquareFeet,
    SquareInches,
    SquareMils,
    SquareMicrons,
}

impl AreaUnit {
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::SquareMeters => "m²",
            Self::SquareCentimeters => "cm²",
            Self::SquareMillimeters => "mm²",
            Self::SquareFeet => "ft²",
            Self::SquareInches => "in²",
            Self::SquareMils => "mil²",
            Self::SquareMicrons => "μm²",
        }
    }

    pub const fn singular_name(self) -> &'static str {
        match self {
            Self::SquareMeters => "SquareMeter",
            Self::SquareCentimeters => "SquareCentimeter",
            Self::SquareMillimeters => "SquareMillimeter",
            Self::SquareFeet => "SquareFoot",
            Self::SquareInches => "SquareInch",
            Self::SquareMils => "SquareMil",
            Self::SquareMicrons => "SquareMicron",
        }
    }

    /// Matching Java length unit for this area unit.
    pub const fn length_unit(self) -> LengthUnit {
        match self {
            Self::SquareMeters => LengthUnit::Meters,
            Self::SquareCentimeters => LengthUnit::Centimeters,
            Self::SquareMillimeters => LengthUnit::Millimeters,
            Self::SquareFeet => LengthUnit::Feet,
            Self::SquareInches => LengthUnit::Inches,
            Self::SquareMils => LengthUnit::Mils,
            Self::SquareMicrons => LengthUnit::Microns,
        }
    }

    /// Area unit equivalent to the square of the given length unit.
    pub const fn from_length_unit(length: LengthUnit) -> Self {
        match length {
            LengthUnit::Meters => Self::SquareMeters,
            LengthUnit::Centimeters => Self::SquareCentimeters,
            LengthUnit::Millimeters => Self::SquareMillimeters,
            LengthUnit::Feet => Self::SquareFeet,
            LengthUnit::Inches => Self::SquareInches,
            LengthUnit::Mils => Self::SquareMils,
            LengthUnit::Microns => Self::SquareMicrons,
        }
    }

    /// Parse an XML enum name or short display symbol.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let from_name = match value {
            "SquareMeters" => Some(Self::SquareMeters),
            "SquareCentimeters" => Some(Self::SquareCentimeters),
            "SquareMillimeters" => Some(Self::SquareMillimeters),
            "SquareFeet" => Some(Self::SquareFeet),
            "SquareInches" => Some(Self::SquareInches),
            "SquareMils" => Some(Self::SquareMils),
            "SquareMicrons" => Some(Self::SquareMicrons),
            _ => None,
        };
        from_name.or_else(|| {
            let normalized = value.replace('2', "²").replace('u', "μ");
            match normalized.as_str() {
                "m²" => Some(Self::SquareMeters),
                "cm²" => Some(Self::SquareCentimeters),
                "mm²" => Some(Self::SquareMillimeters),
                "ft²" => Some(Self::SquareFeet),
                "in²" => Some(Self::SquareInches),
                "mil²" => Some(Self::SquareMils),
                "μm²" => Some(Self::SquareMicrons),
                _ => None,
            }
        })
    }

    fn square_millimeters_per_unit(self) -> f64 {
        let factor = self.length_unit().millimeters_per_unit();
        factor * factor
    }
}

/// An area value with optional units, mirroring Java's parse-without-units support.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    value: f64,
    units: Option<AreaUnit>,
}

impl Area {
    pub const fn new(value: f64, units: AreaUnit) -> Self {
        Self {
            value,
            units: Some(units),
        }
    }

    pub const fn from_optional_units(value: f64, units: Option<AreaUnit>) -> Self {
        Self { value, units }
    }

    pub const fn value(self) -> f64 {
        self.value
    }

    pub const fn units(self) -> Option<AreaUnit> {
        self.units
    }

    pub const fn change_units_if_unspecified(self, units: AreaUnit) -> Self {
        if self.units.is_none() {
            Self::new(self.value, units)
        } else {
            self
        }
    }

    /// Convert to `units`, using square millimeters as the base unit.
    pub fn convert_to_units(self, units: AreaUnit) -> anyhow::Result<Self> {
        let from = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        if from == units {
            return Ok(self);
        }
        Ok(Self::new(
            Self::convert_value(self.value, from, units),
            units,
        ))
    }

    /// Convert a bare value between two known area units.
    pub fn convert_value(value: f64, from: AreaUnit, to: AreaUnit) -> f64 {
        if from == to {
            value
        } else {
            value * from.square_millimeters_per_unit() / to.square_millimeters_per_unit()
        }
    }

    pub fn checked_add(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(self.value + other.value, units))
    }

    pub fn checked_subtract(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(self.value - other.value, units))
    }

    pub const fn add_value(self, value: f64) -> Self {
        Self {
            value: self.value + value,
            units: self.units,
        }
    }

    pub const fn subtract_value(self, value: f64) -> Self {
        Self {
            value: self.value - value,
            units: self.units,
        }
    }

    pub const fn multiply(self, factor: f64) -> Self {
        Self {
            value: self.value * factor,
            units: self.units,
        }
    }

    pub fn divide(self, divisor: f64) -> Self {
        Self {
            value: self.value / divisor,
            units: self.units,
        }
    }

    pub fn checked_divide_by(self, other: Self) -> anyhow::Result<f64> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(self.value / other.value)
    }

    pub fn checked_modulo(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(self.value % other.value, units))
    }

    /// Multiply by a length and return the equivalent area in the squared
    /// length unit. This is Java `Area.multiply(Length)` without the unused
    /// `Volume` return wrapper.
    pub fn multiply_by_length(self, length: Length) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let length = length.convert_to_units(units.length_unit())?;
        Ok(Self::new(
            self.value * length.value(),
            AreaUnit::from_length_unit(units.length_unit()),
        ))
    }

    /// Divide by a length and return a length in the matching length unit.
    pub fn divide_by_length(self, length: Length) -> anyhow::Result<Length> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("area has no units"))?;
        let length = length.convert_to_units(units.length_unit())?;
        Ok(Length::new(
            self.value / length.value(),
            units.length_unit(),
        ))
    }

    /// Parse a value optionally followed by an area unit symbol.
    pub fn parse(input: &str) -> Option<Self> {
        Self::parse_inner(input, false)
    }

    pub fn parse_with_required_units(input: &str) -> Option<Self> {
        Self::parse_inner(input, true)
    }

    fn parse_inner(input: &str, require_units: bool) -> Option<Self> {
        let input = input.trim();
        if input.is_empty() {
            return None;
        }
        let unit_start = input
            .char_indices()
            .find(|(_, ch)| *ch != '-' && *ch != '.' && !ch.is_ascii_digit())
            .map(|(index, _)| index);
        let (value_text, units) = match unit_start {
            Some(index) => (
                input[..index].trim(),
                Some(AreaUnit::parse(&input[index..])?),
            ),
            None => (input, None),
        };
        if require_units && units.is_none() {
            return None;
        }
        let value = value_text.parse::<f64>().ok()?;
        if !value.is_finite() {
            return None;
        }
        Some(Self { value, units })
    }
}

impl fmt::Display for Area {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.units {
            Some(units) => write!(formatter, "{:.3}{}", self.value, units.short_name()),
            None => write!(formatter, "{:.3}", self.value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, AreaUnit};
    use crate::model::{Length, LengthUnit};

    #[test]
    fn converts_square_units_and_parses_symbols() {
        let area = Area::new(1.0, AreaUnit::SquareInches);
        let converted = area.convert_to_units(AreaUnit::SquareMillimeters).unwrap();
        assert!((converted.value() - 645.16).abs() < 1e-9);
        assert_eq!(
            AreaUnit::from_length_unit(LengthUnit::Centimeters),
            AreaUnit::SquareCentimeters
        );
        assert_eq!(AreaUnit::SquareMils.length_unit(), LengthUnit::Mils);
        assert_eq!(Area::parse("2.5 in2").unwrap(), area.multiply(2.5));
        assert_eq!(
            Area::parse("10mm2").unwrap(),
            Area::new(10.0, AreaUnit::SquareMillimeters)
        );
        assert_eq!(
            AreaUnit::parse("SquareMicrons"),
            Some(AreaUnit::SquareMicrons)
        );
        assert_eq!(
            Area::parse("10um2").unwrap(),
            Area::new(10.0, AreaUnit::SquareMicrons)
        );
        let bare = Area::parse("5").unwrap();
        assert_eq!(bare.units(), None);
        assert_eq!(
            bare.change_units_if_unspecified(AreaUnit::SquareMillimeters),
            Area::new(5.0, AreaUnit::SquareMillimeters)
        );
        assert!(Area::parse_with_required_units("5").is_none());
        assert!(Area::parse("not-an-area").is_none());
        assert_eq!(
            Area::new(1.23456, AreaUnit::SquareMillimeters).to_string(),
            "1.235mm²"
        );
    }

    #[test]
    fn arithmetic_converts_and_handles_missing_units() {
        let square_meters = Area::new(1.0, AreaUnit::SquareMeters);
        let square_centimeters = Area::new(500.0, AreaUnit::SquareCentimeters);
        assert_eq!(
            square_meters.checked_add(square_centimeters).unwrap(),
            Area::new(1.05, AreaUnit::SquareMeters)
        );
        assert_eq!(
            square_meters.checked_subtract(square_centimeters).unwrap(),
            Area::new(0.95, AreaUnit::SquareMeters)
        );
        assert_eq!(
            square_meters.add_value(1.0),
            Area::new(2.0, AreaUnit::SquareMeters)
        );
        assert_eq!(
            square_meters.subtract_value(0.5),
            Area::new(0.5, AreaUnit::SquareMeters)
        );
        assert_eq!(
            square_meters.multiply(3.0),
            Area::new(3.0, AreaUnit::SquareMeters)
        );
        assert_eq!(
            square_meters.divide(2.0),
            Area::new(0.5, AreaUnit::SquareMeters)
        );
        assert!((square_meters.checked_divide_by(square_centimeters).unwrap() - 20.0).abs() < 1e-9);
        assert_eq!(
            Area::new(10.0, AreaUnit::SquareMillimeters)
                .checked_modulo(Area::new(6.0, AreaUnit::SquareMillimeters))
                .unwrap(),
            Area::new(4.0, AreaUnit::SquareMillimeters)
        );
        let area = Area::new(2.0, AreaUnit::SquareMillimeters);
        assert_eq!(
            area.multiply_by_length(Length::new(3.0, LengthUnit::Millimeters))
                .unwrap(),
            Area::new(6.0, AreaUnit::SquareMillimeters)
        );
        assert_eq!(
            area.divide_by_length(Length::new(4.0, LengthUnit::Millimeters))
                .unwrap(),
            Length::new(0.5, LengthUnit::Millimeters)
        );
        let bare = Area::parse("5").unwrap();
        assert!(bare.convert_to_units(AreaUnit::SquareMillimeters).is_err());
        assert!(bare.checked_add(area).is_err());
    }
}
