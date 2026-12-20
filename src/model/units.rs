//! Length units and unit-aware lengths.
//!
//! Ported from `org.openpnp.model.LengthUnit` and
//! `org.openpnp.model.Length`. Conversion uses millimeters as the base unit
//! exactly like Java OpenPnP.

use std::fmt;

/// Units supported by OpenPnP. The variant names match the Java enum and
/// the saved XML `units` attribute values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LengthUnit {
    Meters,
    Centimeters,
    Millimeters,
    Feet,
    Inches,
    Mils,
    Microns,
}

impl LengthUnit {
    /// Short unit symbol used by Java's `getShortName()`.
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Meters => "m",
            Self::Centimeters => "cm",
            Self::Millimeters => "mm",
            Self::Feet => "'",
            Self::Inches => "\"",
            Self::Mils => "mil",
            Self::Microns => "μm",
        }
    }

    /// Singular unit name used by Java's `getSingularName()`.
    pub const fn singular_name(self) -> &'static str {
        match self {
            Self::Meters => "Meter",
            Self::Centimeters => "Centimeter",
            Self::Millimeters => "Millimeter",
            Self::Feet => "Foot",
            Self::Inches => "Inch",
            Self::Mils => "Mil",
            Self::Microns => "Micron",
        }
    }

    /// Millimeters represented by one unit.
    pub const fn millimeters_per_unit(self) -> f64 {
        match self {
            Self::Meters => 1_000.0,
            Self::Centimeters => 10.0,
            Self::Millimeters => 1.0,
            Self::Feet => 304.8,
            Self::Inches => 25.4,
            Self::Mils => 0.0254,
            Self::Microns => 0.001,
        }
    }

    /// Parse a saved XML enum name or a short display symbol.
    ///
    /// XML files use names such as `Millimeters`. Short symbols such as
    /// `mm` or `um` are accepted for compatibility with user-facing input.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let normalized = value.replace('u', "μ");
        match normalized.as_str() {
            "Meters" | "m" => Some(Self::Meters),
            "Centimeters" | "cm" => Some(Self::Centimeters),
            "Millimeters" | "mm" => Some(Self::Millimeters),
            "Feet" | "'" => Some(Self::Feet),
            "Inches" | "\"" => Some(Self::Inches),
            "Mils" | "mil" => Some(Self::Mils),
            "Microns" | "μm" | "µm" | "micron" | "microns" => Some(Self::Microns),
            _ => None,
        }
    }

    fn from_short_name(value: &str) -> Option<Self> {
        let normalized = value.trim().replace('u', "μ");
        [
            Self::Meters,
            Self::Centimeters,
            Self::Millimeters,
            Self::Feet,
            Self::Inches,
            Self::Mils,
            Self::Microns,
        ]
        .into_iter()
        .find(|unit| unit.short_name().eq_ignore_ascii_case(&normalized))
    }
}

/// A length with a unit, or without unit after parsing a bare number.
///
/// Java's `Length` allows `units == null` for user input such as `"5"` and
/// lets callers apply a default later. [`Length::convert_to_units`] requires
/// known units and returns an error when they are unspecified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length {
    value: f64,
    units: Option<LengthUnit>,
}

impl Length {
    pub const fn new(value: f64, units: LengthUnit) -> Self {
        Self {
            value,
            units: Some(units),
        }
    }

    /// Construct a length whose unit may be missing, matching Java's bare-number value.
    pub const fn from_optional_units(value: f64, units: Option<LengthUnit>) -> Self {
        Self { value, units }
    }

    fn without_required_units(value: f64, units: Option<LengthUnit>) -> Self {
        Self { value, units }
    }

    pub const fn value(self) -> f64 {
        self.value
    }

    pub const fn units(self) -> Option<LengthUnit> {
        self.units
    }

    /// Fill in a default unit when the length was parsed without one.
    pub const fn change_units_if_unspecified(self, units: LengthUnit) -> Self {
        if self.units.is_none() {
            Self::new(self.value, units)
        } else {
            self
        }
    }

    /// Convert to `units`, using millimeters as the base unit.
    pub fn convert_to_units(self, units: LengthUnit) -> anyhow::Result<Self> {
        let from = self
            .units
            .ok_or_else(|| anyhow::anyhow!("length has no units"))?;
        if from == units {
            return Ok(self);
        }
        Ok(Self::new(
            Self::convert_value(self.value, from, units),
            units,
        ))
    }

    /// Convert a bare value between two known units.
    pub fn convert_value(value: f64, from: LengthUnit, to: LengthUnit) -> f64 {
        if from == to {
            value
        } else {
            value * from.millimeters_per_unit() / to.millimeters_per_unit()
        }
    }

    pub fn checked_add(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("length has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(self.value + other.value, units))
    }

    pub fn checked_subtract(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("length has no units"))?;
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

    pub fn divide_by(self, other: Self) -> anyhow::Result<f64> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("length has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(self.value / other.value)
    }

    pub fn modulo(self, other: Self) -> anyhow::Result<Self> {
        let units = self
            .units
            .ok_or_else(|| anyhow::anyhow!("length has no units"))?;
        let other = other.convert_to_units(units)?;
        Ok(Self::new(self.value % other.value, units))
    }

    /// Parse a value optionally followed by a short or long unit symbol.
    ///
    /// Mirrors `Length.parse(String)`. Invalid input returns `None`.
    pub fn parse(input: &str) -> Option<Self> {
        Self::parse_inner(input, false)
    }

    /// Parse like [`Length::parse`], requiring an explicit unit.
    pub fn parse_with_required_units(input: &str) -> Option<Self> {
        Self::parse_inner(input, true)
    }

    /// Parse and apply `default_units` when the input has no unit.
    pub fn parse_with_default_units(input: &str, default_units: LengthUnit) -> Option<Self> {
        Self::parse(input).map(|length| length.change_units_if_unspecified(default_units))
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
            Some(index) => {
                let unit_text = input[index..].trim();
                let value_text = input[..index].trim();
                let units = LengthUnit::from_short_name(unit_text)
                    .or_else(|| LengthUnit::parse(unit_text))?;
                (value_text, Some(units))
            }
            None => (input, None),
        };
        if require_units && units.is_none() {
            return None;
        }
        let value = value_text.parse::<f64>().ok()?;
        if !value.is_finite() {
            return None;
        }
        Some(Self::without_required_units(value, units))
    }
}

impl fmt::Display for Length {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.units {
            Some(units) => write!(formatter, "{:.3}{}", self.value, units.short_name()),
            None => write!(formatter, "{:.3}", self.value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Length, LengthUnit};

    #[test]
    fn converts_all_java_length_units() {
        let mm = Length::new(25.4, LengthUnit::Millimeters);
        for (unit, expected) in [
            (LengthUnit::Meters, 0.0254),
            (LengthUnit::Centimeters, 2.54),
            (LengthUnit::Millimeters, 25.4),
            (LengthUnit::Feet, 25.4 / 304.8),
            (LengthUnit::Inches, 1.0),
            (LengthUnit::Mils, 1_000.0),
            (LengthUnit::Microns, 25_400.0),
        ] {
            let converted = mm.convert_to_units(unit).unwrap();
            assert_eq!(converted.units(), Some(unit));
            assert!(
                (converted.value() - expected).abs() < 1e-9,
                "{unit:?}: {} != {expected}",
                converted.value()
            );
        }
        let inch = Length::new(1.0, LengthUnit::Inches);
        assert!(
            (inch
                .convert_to_units(LengthUnit::Millimeters)
                .unwrap()
                .value()
                - 25.4)
                .abs()
                < 1e-9
        );
        assert!(
            (Length::convert_value(1.0, LengthUnit::Feet, LengthUnit::Inches) - 12.0).abs() < 1e-12
        );
    }

    #[test]
    fn parses_units_and_applies_defaults() {
        let parsed = Length::parse("12.5 mm").unwrap();
        assert_eq!(parsed, Length::new(12.5, LengthUnit::Millimeters));
        assert_eq!(
            Length::parse("2.5um").unwrap(),
            Length::new(2.5, LengthUnit::Microns)
        );
        assert_eq!(Length::parse("-3 \"x").ok_or(()), Err(()));
        assert_eq!(
            Length::parse("-3 \"").unwrap(),
            Length::new(-3.0, LengthUnit::Inches)
        );
        let bare = Length::parse("5").unwrap();
        assert_eq!(bare.value(), 5.0);
        assert_eq!(bare.units(), None);
        assert_eq!(
            bare.change_units_if_unspecified(LengthUnit::Millimeters),
            Length::new(5.0, LengthUnit::Millimeters)
        );
        assert_eq!(Length::parse_with_required_units("5"), None);
        assert_eq!(
            Length::parse_with_required_units("5 mm"),
            Some(Length::new(5.0, LengthUnit::Millimeters))
        );
        assert_eq!(
            Length::parse_with_default_units("0.5", LengthUnit::Inches),
            Some(Length::new(0.5, LengthUnit::Inches))
        );
        assert_eq!(Length::parse("not-a-length"), None);
        assert!(Length::parse("NaN").is_none());
    }

    #[test]
    fn arithmetic_uses_target_units_and_reports_missing_units() {
        let meters = Length::new(1.0, LengthUnit::Meters);
        let millimeters = Length::new(250.0, LengthUnit::Millimeters);
        assert_eq!(
            meters.checked_add(millimeters).unwrap(),
            Length::new(1.25, LengthUnit::Meters)
        );
        assert_eq!(
            meters.checked_subtract(millimeters).unwrap(),
            Length::new(0.75, LengthUnit::Meters)
        );
        assert!(
            (Length::new(100.0, LengthUnit::Millimeters)
                .divide_by(meters)
                .unwrap()
                - 0.1)
                .abs()
                < 1e-9
        );
        assert_eq!(
            Length::new(10.0, LengthUnit::Millimeters)
                .modulo(millimeters)
                .unwrap(),
            Length::new(10.0, LengthUnit::Millimeters)
        );
        let bare = Length::parse("5").unwrap();
        assert!(bare.convert_to_units(LengthUnit::Millimeters).is_err());
        assert!(bare.checked_add(millimeters).is_err());
    }

    #[test]
    fn formats_and_parses_java_unit_names_and_symbols() {
        assert_eq!(
            Length::new(1.23456, LengthUnit::Millimeters).to_string(),
            "1.235mm"
        );
        assert_eq!(Length::parse("5").unwrap().to_string(), "5.000");
        assert_eq!(
            LengthUnit::parse("Millimeters"),
            Some(LengthUnit::Millimeters)
        );
        assert_eq!(LengthUnit::parse("Millimeters").unwrap().short_name(), "mm");
        assert_eq!(LengthUnit::parse("μm"), Some(LengthUnit::Microns));
        assert_eq!(LengthUnit::parse("um"), Some(LengthUnit::Microns));
        assert_eq!(LengthUnit::parse("meters"), None);
        assert_eq!(LengthUnit::Meters.singular_name(), "Meter");
    }
}
