//! Placement model ported from `org.openpnp.model.Placement`.
//!
//! Placements describe a part location on a board or panel, a panel fiducial,
//! or a legacy `Place`, `Ignore` or `Fiducial` entry. The XML parser accepts
//! these legacy type values and normalizes them like Java's `@Commit` method.

use anyhow::{Context, Result, bail, ensure};

use super::{Fiducial, Identifiable, LengthUnit, Location};
use crate::geometry::Side;
use crate::xml::{self, Element};

/// Pick-and-place entry type, matching Java's `Placement.Type`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacementType {
    #[default]
    Placement,
    Fiducial,
    /// Deprecated Java alias for [`Self::Placement`].
    Place,
    /// Deprecated Java alias for a disabled placement.
    Ignore,
}

/// Per-placement error handling override, matching Java's `ErrorHandling`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ErrorHandling {
    #[default]
    Default,
    Alert,
    Defer,
}

/// A part, fiducial or ignored location on a board or panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub id: String,
    pub part_id: Option<String>,
    pub placement_type: PlacementType,
    pub comments: Option<String>,
    pub error_handling: ErrorHandling,
    pub enabled: bool,
    pub rank: i32,
    pub side: Side,
    pub location: Location,
}

impl Placement {
    /// Parse one `<placement>` or legacy `<fiducial>` element.
    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        Self::parse_with_default_type(entry, PlacementType::Placement)
    }

    /// Parse an entry and apply Java's `@Commit` normalization.
    pub(crate) fn parse_with_default_type(
        entry: Element<'_, '_>,
        default_type: PlacementType,
    ) -> Result<Self> {
        let id = xml::required(entry, "id")?.to_owned();
        let side = xml::side(entry)?;
        let mut enabled = xml::bool_attr(entry, "enabled", true)?;
        let raw_type = match entry.attribute("type") {
            Some("Placement") => PlacementType::Placement,
            Some("Fiducial") => PlacementType::Fiducial,
            Some("Place") => PlacementType::Place,
            Some("Ignore") => PlacementType::Ignore,
            Some(other) => bail!("unsupported placement type {other:?} for {id:?}"),
            None => default_type,
        };
        // Java @Commit converts Place to Placement and Ignore to a disabled
        // Placement. Storing the normalized type keeps callers simple.
        let placement_type = match raw_type {
            PlacementType::Place | PlacementType::Ignore => PlacementType::Placement,
            other => other,
        };
        if raw_type == PlacementType::Ignore {
            enabled = false;
        }
        let rank = match entry.attribute("rank") {
            Some(raw) => raw
                .trim()
                .parse::<i32>()
                .with_context(|| format!("invalid rank {raw:?} for placement {id:?}"))?,
            None => 0,
        };
        let comments = xml::child(entry, "comments")
            .and_then(|node| node.text())
            .map(str::to_owned);
        let error_handling = match xml::child(entry, "error-handling").and_then(|node| node.text())
        {
            None => ErrorHandling::Default,
            Some(value) => match value.trim() {
                "Default" => ErrorHandling::Default,
                "Alert" => ErrorHandling::Alert,
                "Defer" => ErrorHandling::Defer,
                other => bail!("invalid error-handling {other:?} for placement {id:?}"),
            },
        };
        let location = match xml::child(entry, "location") {
            Some(node) => parse_location_node(node)
                .with_context(|| format!("invalid location for placement {id:?}"))?,
            None => Location::origin(),
        };
        Ok(Self {
            id,
            part_id: entry
                .attribute("part-id")
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            placement_type,
            comments,
            error_handling,
            enabled,
            rank,
            side,
            location,
        })
    }

    pub fn is_fiducial(&self) -> bool {
        self.placement_type == PlacementType::Fiducial
    }
}

impl Identifiable for Placement {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Fiducial for Placement {
    fn location(&self) -> Location {
        self.location
    }
}

/// Parse a `<location>`-shaped element into the unit-aware model.
pub(super) fn parse_location_node(node: Element<'_, '_>) -> Result<Location> {
    let units = match node.attribute("units") {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?,
        None => LengthUnit::Millimeters,
    };
    let confirm_finite = |name: &str, value: f64| -> Result<f64> {
        ensure!(value.is_finite(), "non-finite {name}");
        Ok(value)
    };
    Ok(Location::new(
        units,
        confirm_finite("x", xml::number_attr(node, "x", 0.0)?)?,
        confirm_finite("y", xml::number_attr(node, "y", 0.0)?)?,
        confirm_finite("z", xml::number_attr(node, "z", 0.0)?)?,
        confirm_finite("rotation", xml::number_attr(node, "rotation", 0.0)?)?,
    ))
}

/// Parse an optional child location, defaulting to the millimeter origin.
pub(super) fn parse_optional_location(parent: Element<'_, '_>) -> Result<Location> {
    match xml::child(parent, "location") {
        Some(node) => parse_location_node(node),
        None => Ok(Location::origin()),
    }
}

/// Parse an optional dimensions element, defaulting to zero millimeters.
pub(super) fn parse_dimensions(parent: Element<'_, '_>) -> Result<Location> {
    match xml::child(parent, "dimensions") {
        Some(node) => parse_location_node(node),
        None => Ok(Location::origin()),
    }
}

/// Parse placement lists (`<placements>` and legacy `<fiducials>`) with
/// duplicate ID and side checks. Fiducial lists accept `<placement>` and
/// legacy `<fiducial>` entries.
pub(super) fn parse_placement_lists(
    root: Element<'_, '_>,
    lists: &[&str],
) -> Result<Vec<Placement>> {
    let mut placements = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for list in root
        .children()
        .filter(|node| node.is_element() && lists.iter().any(|name| node.has_tag_name(*name)))
    {
        let is_fiducials = list.has_tag_name("fiducials");
        for entry in list.children().filter(|node| node.is_element()) {
            let placement = if is_fiducials && entry.has_tag_name("fiducial") {
                Placement::parse_with_default_type(entry, PlacementType::Fiducial)?
            } else {
                ensure!(
                    entry.has_tag_name("placement"),
                    "expected <placement> in <{}>, found <{}>",
                    list.tag_name().name(),
                    entry.tag_name().name()
                );
                if is_fiducials && entry.attribute("type").is_none() {
                    Placement::parse_with_default_type(entry, PlacementType::Fiducial)?
                } else {
                    Placement::parse(entry)?
                }
            };
            ensure!(
                seen.insert((placement.id.clone(), placement.side)),
                "ambiguous placement ID {:?} on {:?}",
                placement.id,
                placement.side
            );
            placements.push(placement);
        }
    }
    Ok(placements)
}
