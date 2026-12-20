//! Panel model ported from `org.openpnp.model.Panel` and
//! `org.openpnp.model.PlacementsHolderLocation`.
//!
//! A panel holds panel-level placements/fiducials plus child board and panel
//! locations. Legacy array dimensions and child attributes stay readable.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::{parse_dimensions, parse_optional_location, parse_placement_lists};
use super::{Identifiable, Length, LengthUnit, Location, Named, Placement};
use crate::geometry::Side;
use crate::xml::{self, Element};

/// Kind of child placement holder referenced by a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HolderKind {
    Board,
    Panel,
}

/// A board or panel location inside a panel.
///
/// Mirrors the persisted fields of Java's `BoardLocation` and `PanelLocation`.
#[derive(Clone, Debug, PartialEq)]
pub struct HolderLocation {
    pub kind: HolderKind,
    pub id: String,
    pub file_name: String,
    pub panel_id: Option<String>,
    pub side: Side,
    pub location: Location,
    pub check_fiducials: bool,
    pub locally_enabled: bool,
    /// Legacy placed-status map, retained for reading older panel files.
    pub placed: HashMap<String, bool>,
}

impl HolderLocation {
    fn parse(element: Element<'_, '_>) -> Result<Self> {
        let tag = element.tag_name().name();
        let class = element.attribute("class").map(str::trim);
        let kind = match (tag, class) {
            ("board-location", _) => HolderKind::Board,
            ("panel-location", _) => HolderKind::Panel,
            ("object", Some("org.openpnp.model.BoardLocation")) => HolderKind::Board,
            ("object", Some("org.openpnp.model.PanelLocation")) => HolderKind::Panel,
            (_, class) => bail!("unsupported panel child <{tag}> with class {class:?}"),
        };
        let id = xml::required(element, "id")?.trim().to_owned();
        ensure!(!id.contains('\u{21d2}'), "ambiguous panel child ID {id:?}");
        let file_name = ["file-name", "board-file", "panel-file"]
            .into_iter()
            .find_map(|name| element.attribute(name))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .with_context(|| format!("panel child {id:?} requires a file name"))?
            .to_owned();
        let check_fiducials = xml::bool_attr(element, "check-fiducials", false)?;
        let locally_enabled = match element.attribute("enabled") {
            Some(legacy) => xml::boolean(legacy)?,
            None => xml::bool_attr(element, "locally-enabled", true)?,
        };
        Ok(Self {
            kind,
            id,
            file_name,
            panel_id: element.attribute("panel-id").map(str::to_owned),
            side: xml::side(element)?,
            location: parse_optional_location(element)
                .with_context(|| format!("invalid location for panel child {tag:?}"))?,
            check_fiducials,
            locally_enabled,
            placed: xml::bool_map(element, "placed")?,
        })
    }
}

/// A panel definition loaded from an `openpnp-panel` XML file.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub name: Option<String>,
    /// Legacy root `class` attribute, kept when present.
    pub class_name: Option<String>,
    pub version: Option<f64>,
    pub dimensions: Location,
    pub placements: Vec<Placement>,
    pub children: Vec<HolderLocation>,
    pub pseudo_placement_ids: Vec<String>,
    /// Deprecated panel ID element, retained for legacy files.
    pub legacy_id: Option<String>,
    /// Deprecated array column count.
    pub legacy_columns: Option<u32>,
    /// Deprecated array row count.
    pub legacy_rows: Option<u32>,
    /// Deprecated array X gap.
    pub x_gap: Option<Length>,
    /// Deprecated array Y gap.
    pub y_gap: Option<Length>,
    /// Deprecated legacy part ID for panel fiducials.
    pub legacy_part_id: Option<String>,
    /// Deprecated legacy check-fiducials flag.
    pub check_fids: Option<bool>,
}

impl Panel {
    /// Load an `openpnp-panel` XML file from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        xml::read(path, "openpnp-panel", |root| {
            Self::parse_root(root).with_context(|| format!("reading panel {}", path.display()))
        })
    }

    /// Parse an `openpnp-panel` XML document from a string.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("openpnp-panel.xml"),
            source,
            "openpnp-panel",
            Self::parse_root,
        )
    }

    pub(crate) fn parse_root(root: Element<'_, '_>) -> Result<Self> {
        let name = root
            .attribute("name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let class_name = root
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let version = parse_version_attr(root)?;
        let children = parse_children(root)?;
        Ok(Self {
            name,
            class_name,
            version,
            dimensions: parse_dimensions(root).context("invalid panel dimensions")?,
            placements: parse_placement_lists(root, &["placements", "fiducials"])
                .context("invalid panel placements")?,
            children,
            pseudo_placement_ids: parse_pseudo_ids(root)?,
            legacy_id: text_child(root, "id"),
            legacy_columns: parse_u32_child(root, "columns")?,
            legacy_rows: parse_u32_child(root, "rows")?,
            x_gap: parse_length_child(root, "x-gap")?,
            y_gap: parse_length_child(root, "y-gap")?,
            legacy_part_id: text_child(root, "part-id"),
            check_fids: parse_bool_child(root, "check-fids")?,
        })
    }

    pub fn fiducials(&self) -> impl Iterator<Item = &Placement> {
        self.placements
            .iter()
            .filter(|placement| placement.is_fiducial())
    }

    pub fn child(&self, id: &str) -> Option<&HolderLocation> {
        self.children.iter().find(|child| child.id == id)
    }
}

impl Named for Panel {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

impl Identifiable for HolderLocation {
    fn id(&self) -> &str {
        &self.id
    }
}

fn parse_version_attr(root: Element<'_, '_>) -> Result<Option<f64>> {
    let Some(raw) = root.attribute("version") else {
        return Ok(None);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid panel version {raw:?}"))?;
    ensure!(value.is_finite(), "non-finite panel version");
    Ok(Some(value))
}

fn parse_children(root: Element<'_, '_>) -> Result<Vec<HolderLocation>> {
    let mut children = Vec::new();
    let mut ids = HashSet::new();
    for list in root.children().filter(|node| node.has_tag_name("children")) {
        for entry in list.children().filter(|node| node.is_element()) {
            let child = HolderLocation::parse(entry)?;
            ensure!(
                ids.insert(child.id.clone()),
                "duplicate panel child ID {:?}",
                child.id
            );
            children.push(child);
        }
    }
    Ok(children)
}

fn parse_pseudo_ids(root: Element<'_, '_>) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for list in root
        .children()
        .filter(|node| node.has_tag_name("pseudo-placement-ids"))
    {
        let mut found_element = false;
        for entry in list.children().filter(|node| node.is_element()) {
            found_element = true;
            let id = entry
                .text()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .context("empty pseudo-placement ID")?
                .to_owned();
            ensure!(
                seen.insert(id.clone()),
                "duplicate pseudo-placement ID {id:?}"
            );
            ids.push(id);
        }
        if !found_element {
            if let Some(id) = list.text().map(str::trim).filter(|value| !value.is_empty()) {
                ensure!(
                    seen.insert(id.to_owned()),
                    "duplicate pseudo-placement ID {id:?}"
                );
                ids.push(id.to_owned());
            }
        }
    }
    Ok(ids)
}

fn text_child(root: Element<'_, '_>, name: &str) -> Option<String> {
    xml::child(root, name)
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn parse_u32_child(root: Element<'_, '_>, name: &str) -> Result<Option<u32>> {
    let Some(node) = xml::child(root, name) else {
        return Ok(None);
    };
    let Some(value) = node.text().map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(value.parse::<u32>().with_context(|| {
        format!("invalid panel {name} {value:?}")
    })?))
}

fn parse_bool_child(root: Element<'_, '_>, name: &str) -> Result<Option<bool>> {
    let Some(value) = xml::child(root, name)
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    Ok(Some(xml::boolean(value).with_context(|| {
        format!("invalid panel {name} {value:?}")
    })?))
}

fn parse_length_child(root: Element<'_, '_>, name: &str) -> Result<Option<Length>> {
    let Some(node) = xml::child(root, name) else {
        return Ok(None);
    };
    parse_length_node(node).map(Some)
}

fn parse_length_node(node: Element<'_, '_>) -> Result<Length> {
    let units = match node.attribute("units") {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?,
        None => LengthUnit::Millimeters,
    };
    let value = match node.attribute("value") {
        Some(raw) => raw
            .trim()
            .parse::<f64>()
            .with_context(|| format!("invalid length value {raw:?}"))?,
        None => 0.0,
    };
    ensure!(value.is_finite(), "non-finite length value");
    Ok(Length::new(value, units))
}
