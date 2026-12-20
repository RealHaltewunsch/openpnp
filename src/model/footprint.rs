//! Footprint and pad geometry ported from `org.openpnp.model.Footprint` and
//! `org.openpnp.model.Footprint.Pad`.

use anyhow::{Context, Result, ensure};

use super::units::{Length, LengthUnit};
use crate::xml::{self, Element};

/// A pad in a package footprint. Coordinates and sizes use the footprint units.
#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub roundness: f64,
    pub mark: bool,
}

impl Pad {
    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let name = xml::required(entry, "name")?.to_owned();
        let x = xml::number_attr(entry, "x", 0.0)?;
        let y = xml::number_attr(entry, "y", 0.0)?;
        let width = xml::number_attr(entry, "width", 0.0)?;
        let height = xml::number_attr(entry, "height", 0.0)?;
        let rotation = xml::number_attr(entry, "rotation", 0.0)?;
        let roundness = xml::number_attr(entry, "roundness", 0.0)?;
        let mark = xml::bool_attr(entry, "mark", false)?;
        ensure!(
            [x, y, width, height, rotation, roundness]
                .iter()
                .all(|value| value.is_finite()),
            "invalid pad geometry for pad {name:?}"
        );
        Ok(Self {
            name,
            x,
            y,
            width,
            height,
            rotation,
            roundness,
            mark,
        })
    }

    /// Convert linear pad coordinates and sizes to another unit.
    ///
    /// Rotation in degrees and roundness as a percentage stay unchanged,
    /// matching Java's `RoundRectangle.convertToUnits`.
    pub fn convert_to_units(&self, from: LengthUnit, to: LengthUnit) -> Self {
        let convert = |value: f64| Length::convert_value(value, from, to);
        Self {
            x: convert(self.x),
            y: convert(self.y),
            width: convert(self.width),
            height: convert(self.height),
            ..self.clone()
        }
    }
}

/// Package footprint geometry and pads.
#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub units: LengthUnit,
    pub pads: Vec<Pad>,
    pub body_width: f64,
    pub body_height: f64,
    pub outer_dimension: f64,
    pub inner_dimension: f64,
    pub pad_count: u32,
    pub pad_pitch: f64,
    pub pad_across: f64,
    pub pad_roundness: f64,
}

impl Default for Footprint {
    fn default() -> Self {
        Self {
            units: LengthUnit::Millimeters,
            pads: Vec::new(),
            body_width: 0.0,
            body_height: 0.0,
            outer_dimension: 0.0,
            inner_dimension: 0.0,
            pad_count: 0,
            pad_pitch: 0.0,
            pad_across: 0.0,
            pad_roundness: 0.0,
        }
    }
}

impl Footprint {
    pub(crate) fn parse(node: Element<'_, '_>) -> Result<Self> {
        let units = match node.attribute("units") {
            Some(raw) => LengthUnit::parse(raw)
                .with_context(|| format!("invalid footprint units {raw:?}"))?,
            None => LengthUnit::Millimeters,
        };
        let mut pads = Vec::new();
        for entry in node.children().filter(|child| child.has_tag_name("pad")) {
            pads.push(Pad::parse(entry).context("invalid pad in footprint")?);
        }
        let pad_count = match node.attribute("pad-count") {
            Some(raw) => raw
                .trim()
                .parse::<u32>()
                .with_context(|| format!("invalid pad-count {raw:?}"))?,
            None => 0,
        };
        let footprint = Self {
            units,
            pads,
            body_width: xml::number_attr(node, "body-width", 0.0)?,
            body_height: xml::number_attr(node, "body-height", 0.0)?,
            outer_dimension: xml::number_attr(node, "outer-dimension", 0.0)?,
            inner_dimension: xml::number_attr(node, "inner-dimension", 0.0)?,
            pad_count,
            pad_pitch: xml::number_attr(node, "pad-pitch", 0.0)?,
            pad_across: xml::number_attr(node, "pad-across", 0.0)?,
            pad_roundness: xml::number_attr(node, "pad-roundness", 0.0)?,
        };
        Ok(footprint)
    }

    /// Return a copy with linear dimensions converted to `units`.
    pub fn convert_to_units(&self, units: LengthUnit) -> Self {
        let convert = |value: f64| Length::convert_value(value, self.units, units);
        Self {
            units,
            pads: self
                .pads
                .iter()
                .map(|pad| pad.convert_to_units(self.units, units))
                .collect(),
            body_width: convert(self.body_width),
            body_height: convert(self.body_height),
            outer_dimension: convert(self.outer_dimension),
            inner_dimension: convert(self.inner_dimension),
            pad_pitch: convert(self.pad_pitch),
            pad_across: convert(self.pad_across),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Footprint, Pad};
    use crate::model::LengthUnit;
    use crate::xml;

    fn parse(source: &str) -> Footprint {
        xml::parse_source(
            Path::new("packages.xml"),
            source,
            "openpnp-packages",
            |root| {
                let footprint = root
                    .children()
                    .find(|node| node.has_tag_name("footprint"))
                    .unwrap();
                Footprint::parse(footprint)
            },
        )
        .unwrap()
    }

    #[test]
    fn parses_footprint_and_pads_with_defaults() {
        let footprint = parse(
            r#"<openpnp-packages>
                <footprint units="Inches" body-width="0.1" body-height="0.05"
                           pad-count="2" pad-pitch="0.05" pad-across="0.08" pad-roundness="25">
                    <pad name="1" x="-0.025" y="0" width="0.01" height="0.02"
                         rotation="90" roundness="10" mark="true"/>
                    <pad name="2" x="0.025" y="0" width="0.01" height="0.02"/>
                </footprint>
            </openpnp-packages>"#,
        );
        assert_eq!(footprint.units, LengthUnit::Inches);
        assert_eq!(footprint.body_width, 0.1);
        assert_eq!(footprint.body_height, 0.05);
        assert_eq!(footprint.pad_count, 2);
        assert_eq!(footprint.pad_pitch, 0.05);
        assert_eq!(footprint.pad_across, 0.08);
        assert_eq!(footprint.pad_roundness, 25.0);
        assert_eq!(footprint.pads.len(), 2);
        assert_eq!(
            footprint.pads[0],
            Pad {
                name: "1".to_owned(),
                x: -0.025,
                y: 0.0,
                width: 0.01,
                height: 0.02,
                rotation: 90.0,
                roundness: 10.0,
                mark: true,
            }
        );
        assert!(!footprint.pads[1].mark);
        assert_eq!(footprint.pads[1].rotation, 0.0);
        let mm = footprint.convert_to_units(LengthUnit::Millimeters);
        assert_eq!(mm.units, LengthUnit::Millimeters);
        assert!((mm.body_width - 2.54).abs() < 1e-12);
        assert!((mm.pads[0].x + 0.635).abs() < 1e-12);
        assert_eq!(mm.pads[0].rotation, 90.0);
        assert_eq!(mm.pads[0].roundness, 10.0);
        assert!((mm.pad_pitch - 1.27).abs() < 1e-12);
    }

    #[test]
    fn parses_empty_footprint_and_rejects_missing_pad_name() {
        let empty = parse("<openpnp-packages><footprint/></openpnp-packages>");
        assert_eq!(empty, Footprint::default());
        let error = xml::parse_source(
            Path::new("packages.xml"),
            r#"<openpnp-packages><footprint><pad x="1"/></footprint></openpnp-packages>"#,
            "openpnp-packages",
            |root| {
                Footprint::parse(
                    root.children()
                        .find(|node| node.has_tag_name("footprint"))
                        .unwrap(),
                )
            },
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("requires name"));
    }
}
