//! Part model ported from `org.openpnp.model.Part`.
//!
//! Parts are shared across boards and reference a package by ID. The saved
//! OpenPnP XML stores heights and through-board depths with explicit units.

use anyhow::{Context, Result, ensure};

use super::units::{Length, LengthUnit};
use super::{Identifiable, Named};
use crate::xml::{self, Element};

/// A pick-and-place part declaration from `parts.xml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub name: Option<String>,
    pub package_id: String,
    /// Height with its saved units. Missing heights default to zero millimeters.
    pub height: Length,
    /// Height converted to millimeters, or `None` when the height is not positive.
    pub height_mm: Option<f64>,
    pub through_board_depth: Length,
    pub speed: f64,
    pub pick_retry_count: u32,
}

impl Part {
    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(entry, "id")?.to_owned();
        let name = entry.attribute("name").map(str::to_owned);
        let package_id = entry.attribute("package-id").unwrap_or_default().to_owned();
        let height_units = parse_units(entry, "height-units", LengthUnit::Millimeters)?;
        let height_value = xml::number_attr(entry, "height", 0.0)?;
        let height = Length::new(height_value, height_units);
        let height_mm = height
            .convert_to_units(LengthUnit::Millimeters)
            .with_context(|| format!("invalid height for part {id:?}"))?
            .value();
        ensure!(height_mm.is_finite(), "non-finite height for part {id:?}");
        let depth_units = parse_units(entry, "through-board-depth-units", LengthUnit::Millimeters)?;
        let depth_value = xml::number_attr(entry, "through-board-depth", 0.0)?;
        let speed = xml::number_attr(entry, "speed", 1.0)?;
        let pick_retry_count = unsigned_attr(entry, "pick-retry-count")?;
        Ok(Self {
            id,
            name,
            package_id,
            height,
            height_mm: (height_mm > 0.0).then_some(height_mm),
            through_board_depth: Length::new(depth_value, depth_units),
            speed,
            pick_retry_count,
        })
    }

    /// Height that hangs below a nozzle, including through-board depth.
    pub fn height_for_safe_z(&self) -> Result<Length> {
        self.height.checked_add(self.through_board_depth)
    }

    /// Whether the configured height is zero or less, matching Java's check.
    pub const fn is_part_height_unknown(&self) -> bool {
        self.height_mm.is_none()
    }
}

impl Identifiable for Part {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for Part {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn parse_units(node: Element<'_, '_>, attribute: &str, default: LengthUnit) -> Result<LengthUnit> {
    match node.attribute(attribute) {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid {attribute} {raw:?}")),
        None => Ok(default),
    }
}

fn unsigned_attr(node: Element<'_, '_>, name: &str) -> Result<u32> {
    let Some(raw) = node.attribute(name) else {
        return Ok(0);
    };
    raw.trim()
        .parse::<u32>()
        .with_context(|| format!("invalid {name} {raw:?}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Part;
    use crate::model::{Identifiable, Length, LengthUnit, Named};
    use crate::xml;

    fn parse(source: &str) -> Vec<Part> {
        xml::parse_source(Path::new("parts.xml"), source, "openpnp-parts", |root| {
            root.children()
                .filter(|node| node.has_tag_name("part"))
                .map(Part::parse)
                .collect()
        })
        .unwrap()
    }

    #[test]
    fn parses_legacy_part_attributes_units_and_defaults() {
        let parts = parse(
            r#"<openpnp-parts>
                <part id="R-0805-10K" name="" height-units="Inches" height="0.0325" package-id="0805"/>
                <part id="with-depth" height="1.5" through-board-depth-units="Microns"
                      through-board-depth="250" package-id="B" speed="2.5" pick-retry-count="3"/>
                <part id="empty" package-id="none"/>
            </openpnp-parts>"#,
        );
        assert_eq!(parts.len(), 3);
        let inch = &parts[0];
        assert_eq!(inch.id(), "R-0805-10K");
        assert_eq!(inch.name(), "");
        assert_eq!(inch.package_id, "0805");
        assert_eq!(inch.height.units(), Some(LengthUnit::Inches));
        assert!((inch.height_mm.unwrap() - 0.8255).abs() < 1e-12);
        assert_eq!(inch.speed, 1.0);
        assert_eq!(inch.pick_retry_count, 0);
        assert!(!inch.is_part_height_unknown());

        let depth = &parts[1];
        assert_eq!(depth.name, None);
        assert_eq!(depth.height, Length::new(1.5, LengthUnit::Millimeters));
        assert_eq!(depth.speed, 2.5);
        assert_eq!(depth.pick_retry_count, 3);
        assert_eq!(
            depth.through_board_depth,
            Length::new(250.0, LengthUnit::Microns)
        );
        let safe_z = depth.height_for_safe_z().unwrap();
        assert_eq!(safe_z.units(), Some(LengthUnit::Millimeters));
        assert!((safe_z.value() - 1.75).abs() < 1e-12);

        let empty = &parts[2];
        assert_eq!(empty.height, Length::new(0.0, LengthUnit::Millimeters));
        assert_eq!(empty.height_mm, None);
        assert!(empty.is_part_height_unknown());
    }

    #[test]
    fn rejects_malformed_parts_and_duplicate_ids_are_caller_checked() {
        let error = xml::parse_source(
            Path::new("parts.xml"),
            r#"<openpnp-parts><part id="bad" height="abc"/></openpnp-parts>"#,
            "openpnp-parts",
            |root| {
                Part::parse(
                    root.children()
                        .find(|node| node.has_tag_name("part"))
                        .unwrap(),
                )
            },
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("invalid height"));

        let error = xml::parse_source(
            Path::new("parts.xml"),
            r#"<openpnp-parts><part height="1"/></openpnp-parts>"#,
            "openpnp-parts",
            |root| {
                Part::parse(
                    root.children()
                        .find(|node| node.has_tag_name("part"))
                        .unwrap(),
                )
            },
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("requires id"));
    }
}
