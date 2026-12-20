//! Package model ported from `org.openpnp.model.Package`.

use std::collections::HashSet;

use anyhow::{Context, Result};

use super::footprint::Footprint;
use super::{Identifiable, Length};
use crate::xml::{self, Element};

/// A package declaration from `packages.xml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: String,
    pub description: Option<String>,
    pub tape_specification: Option<String>,
    pub pick_vacuum_level: f64,
    pub place_blow_off_level: f64,
    pub footprint: Footprint,
    pub compatible_nozzle_tip_ids: Vec<String>,
}

impl Package {
    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(entry, "id")?.to_owned();
        let description = entry.attribute("description").map(str::to_owned);
        let tape_specification = entry.attribute("tape-specification").map(str::to_owned);
        let pick_vacuum_level = xml::number_attr(entry, "pick-vacuum-level", 0.0)?;
        let place_blow_off_level = xml::number_attr(entry, "place-blow-off-level", 0.0)?;
        let footprint = match xml::child(entry, "footprint") {
            Some(node) => Footprint::parse(node)
                .with_context(|| format!("invalid footprint for package {id:?}"))?,
            None => Footprint::default(),
        };
        let compatible_nozzle_tip_ids = compatible_tips(entry)?;
        Ok(Self {
            id,
            description,
            tape_specification,
            pick_vacuum_level,
            place_blow_off_level,
            footprint,
            compatible_nozzle_tip_ids,
        })
    }

    /// Compatible nozzle tip IDs as a set, matching Java's set-backed lookup.
    pub fn compatible_nozzle_tip_set(&self) -> HashSet<String> {
        self.compatible_nozzle_tip_ids.iter().cloned().collect()
    }

    pub fn body_width(&self) -> Length {
        Length::new(self.footprint.body_width, self.footprint.units)
    }

    pub fn body_height(&self) -> Length {
        Length::new(self.footprint.body_height, self.footprint.units)
    }
}

impl Identifiable for Package {
    fn id(&self) -> &str {
        &self.id
    }
}

fn compatible_tips(element: Element<'_, '_>) -> Result<Vec<String>> {
    xml::elements(element, "compatible-nozzle-tip-ids")
        .map(|tip| {
            tip.text()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .context("empty compatible nozzle tip ID")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Package;
    use crate::model::{Identifiable, Length, LengthUnit};
    use crate::xml;

    fn parse(source: &str) -> Package {
        xml::parse_source(
            Path::new("packages.xml"),
            source,
            "openpnp-packages",
            |root| {
                Package::parse(
                    root.children()
                        .find(|node| node.has_tag_name("package"))
                        .unwrap(),
                )
            },
        )
        .unwrap()
    }

    #[test]
    fn parses_package_attributes_footprint_and_compatible_tips() {
        let package = parse(
            r#"<openpnp-packages>
                <package id="R0805" description="R0805" tape-specification="8mm"
                         pick-vacuum-level="0.5" place-blow-off-level="0.25">
                    <outline units="Millimeters"/>
                    <footprint units="Millimeters" body-width="2.0" body-height="1.25">
                        <pad name="1" x="-0.825" y="0.0" width="0.35" height="1.25"
                             rotation="0.0" roundness="0.0"/>
                        <pad name="2" x="0.825" y="0.0" width="0.35" height="1.25"
                             rotation="0.0" roundness="0.0"/>
                    </footprint>
                    <compatible-nozzle-tip-ids class="java.util.ArrayList">
                        <string>NT3</string>
                        <string>NT1</string>
                    </compatible-nozzle-tip-ids>
                </package>
            </openpnp-packages>"#,
        );
        assert_eq!(package.id(), "R0805");
        assert_eq!(package.description.as_deref(), Some("R0805"));
        assert_eq!(package.tape_specification.as_deref(), Some("8mm"));
        assert_eq!(package.pick_vacuum_level, 0.5);
        assert_eq!(package.place_blow_off_level, 0.25);
        assert_eq!(package.footprint.pads.len(), 2);
        assert_eq!(
            package.body_width(),
            Length::new(2.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            package.body_height(),
            Length::new(1.25, LengthUnit::Millimeters)
        );
        let tips = package.compatible_nozzle_tip_set();
        assert!(tips.contains("NT3"));
        assert!(tips.contains("NT1"));
        assert_eq!(tips.len(), 2);
    }

    #[test]
    fn defaults_optional_package_fields() {
        let package = parse(
            r#"<openpnp-packages>
                <package id="empty"/>
            </openpnp-packages>"#,
        );
        assert_eq!(package.id, "empty");
        assert_eq!(package.description, None);
        assert_eq!(package.tape_specification, None);
        assert_eq!(package.pick_vacuum_level, 0.0);
        assert_eq!(package.place_blow_off_level, 0.0);
        assert_eq!(package.footprint.pads.len(), 0);
        assert!(package.compatible_nozzle_tip_ids.is_empty());
    }
}
