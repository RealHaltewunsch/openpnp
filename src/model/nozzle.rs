//! Nozzle configuration model ported from
//! `org.openpnp.machine.reference.ReferenceNozzle`,
//! `org.openpnp.spi.base.AbstractNozzle` and the saved head-mountable fields
//! from `org.openpnp.spi.base.AbstractHeadMountable`.
//!
//! The model covers saved configuration, head offsets, axis mapping, vacuum
//! and blow-off actuators, rotation modes and part-detection/changer switches.
//! Runtime pick/place calibration and changer motion stay in their own runtime
//! modules.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Rotation strategy for picks and placements.
///
/// Mirrors `org.openpnp.spi.Nozzle.RotationMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NozzleRotationMode {
    #[default]
    AbsolutePartAngle,
    PlacementAngle,
    MinimalRotation,
    LimitedArticulation,
}

impl NozzleRotationMode {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "AbsolutePartAngle" => Ok(Self::AbsolutePartAngle),
            "PlacementAngle" => Ok(Self::PlacementAngle),
            "MinimalRotation" => Ok(Self::MinimalRotation),
            "LimitedArticulation" => Ok(Self::LimitedArticulation),
            other => bail!("unsupported nozzle rotation mode {other:?}"),
        }
    }
}

/// Saved `<nozzle>` entry from `machine.xml`.
///
/// Common fields mirror `ReferenceNozzle`; unknown elements remain readable
/// because loading is tolerant of future or legacy XML additions.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceNozzle {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub head_id: Option<String>,
    pub axis_x_id: Option<String>,
    pub axis_y_id: Option<String>,
    pub axis_z_id: Option<String>,
    pub axis_rotation_id: Option<String>,
    pub head_offsets: Location,
    pub safe_z: Option<Length>,
    pub pick_dwell_milliseconds: i32,
    pub place_dwell_milliseconds: i32,
    pub current_nozzle_tip_id: Option<String>,
    pub changer_enabled: bool,
    pub nozzle_tip_changed_on_manual_feed: bool,
    pub manual_nozzle_tip_change_location: Location,
    pub enable_dynamic_safe_z: bool,
    pub vacuum_sense_actuator_name: Option<String>,
    pub vacuum_actuator_name: Option<String>,
    pub blow_off_actuator_name: Option<String>,
    pub blow_off_closing_valve: bool,
    pub version: i32,
    pub limit_rotation: bool,
    pub rotation_mode: NozzleRotationMode,
    pub aligning_rotation_mode: bool,
    pub max_pick_articulation_angle: f64,
    pub max_alignment_articulation_angle: f64,
    pub compatible_nozzle_tip_ids: Vec<String>,
    pub bottom_camera_offsets: HashMap<String, Location>,
}

impl ReferenceNozzle {
    /// Parse a standalone `<nozzle>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("nozzle.xml"),
            source,
            "nozzle",
            Self::parse_for_head_without_parent,
        )
    }

    fn parse_for_head_without_parent(entry: Element<'_, '_>) -> Result<Self> {
        Self::parse_for_head(entry, None)
    }

    pub(crate) fn parse_for_head(entry: Element<'_, '_>, head_id: Option<String>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "nozzle requires an ID");
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);

        let head_offsets =
            child_location_any(entry, &["head-offsets", "headOffsets"], Location::origin())?;
        let manual_nozzle_tip_change_location = child_location_any(
            entry,
            &[
                "manual-nozzle-tip-change-location",
                "manualNozzleTipChangeLocation",
            ],
            Location::origin(),
        )?;
        let safe_z = child_length_any(entry, &["safe-z", "safeZ"])?;

        let pick_dwell_milliseconds = int_attr_any(
            entry,
            &["pick-dwell-milliseconds", "pickDwellMilliseconds"],
            0,
        )?;
        let place_dwell_milliseconds = int_attr_any(
            entry,
            &["place-dwell-milliseconds", "placeDwellMilliseconds"],
            0,
        )?;
        let version = int_attr_any(entry, &["version"], 0)?;
        ensure!(version >= 0, "nozzle version must not be negative");

        let current_nozzle_tip_id =
            optional_attr(entry, &["current-nozzle-tip-id", "currentNozzleTipId"]);
        let changer_enabled = bool_attr_any(entry, &["changer-enabled", "changerEnabled"], false)?;
        let nozzle_tip_changed_on_manual_feed = bool_attr_any(
            entry,
            &[
                "nozzle-tip-changed-on-manual-feed",
                "nozzleTipChangedOnManualFeed",
            ],
            false,
        )?;
        let enable_dynamic_safe_z = bool_attr_any(
            entry,
            &["enable-dynamic-safe-z", "enableDynamicSafeZ"],
            false,
        )?;
        let blow_off_closing_valve = bool_attr_any(
            entry,
            &["blow-off-closing-valve", "blowOffClosingValve"],
            true,
        )?;
        let limit_rotation = bool_attr_any(entry, &["limit-rotation", "limitRotation"], true)?;
        let aligning_rotation_mode = bool_attr_any(
            entry,
            &["aligning-rotation-mode", "aligningRotationMode"],
            false,
        )?;
        let rotation_mode = match attr_any(entry, &["rotation-mode", "rotationMode"]) {
            Some(value) => NozzleRotationMode::parse(value)?,
            None => NozzleRotationMode::default(),
        };
        let max_pick_articulation_angle = number_attr_any(
            entry,
            &["max-pick-articulation-angle", "maxPickArticulationAngle"],
            15.0,
        )?;
        let max_alignment_articulation_angle = number_attr_any(
            entry,
            &[
                "max-alignment-articulation-angle",
                "maxAlignmentArticulationAngle",
            ],
            30.0,
        )?;
        ensure!(
            max_pick_articulation_angle >= 0.0 && max_alignment_articulation_angle >= 0.0,
            "nozzle articulation angles must not be negative"
        );

        let vacuum_sense_actuator_name = unique_child_string_any(
            entry,
            &["vacuum-sense-actuator-name", "vacuumSenseActuatorName"],
            "duplicate vacuum-sense-actuator-name",
        )?;
        let vacuum_actuator_name = unique_child_string_any(
            entry,
            &["vacuum-actuator-name", "vacuumActuatorName"],
            "ambiguous vacuum-actuator-name",
        )?;
        let blow_off_actuator_name =
            child_string_any(entry, &["blow-off-actuator-name", "blowOffActuatorName"])?;

        let compatible_nozzle_tip_ids = parse_compatible_tips(entry)?;
        let bottom_camera_offsets = parse_bottom_camera_offsets(entry)?;

        Ok(Self {
            id,
            name,
            class_name,
            head_id,
            axis_x_id: optional_attr(entry, &["axis-X-id", "axis-x-id", "axisXId"]),
            axis_y_id: optional_attr(entry, &["axis-Y-id", "axis-y-id", "axisYId"]),
            axis_z_id: optional_attr(entry, &["axis-Z-id", "axis-z-id", "axisZId"]),
            axis_rotation_id: optional_attr(
                entry,
                &["axis-rotation-id", "axisRotationId", "axis-Rotation-id"],
            ),
            head_offsets,
            safe_z,
            pick_dwell_milliseconds,
            place_dwell_milliseconds,
            current_nozzle_tip_id,
            changer_enabled,
            nozzle_tip_changed_on_manual_feed,
            manual_nozzle_tip_change_location,
            enable_dynamic_safe_z,
            vacuum_sense_actuator_name,
            vacuum_actuator_name,
            blow_off_actuator_name,
            blow_off_closing_valve,
            version,
            limit_rotation,
            rotation_mode,
            aligning_rotation_mode,
            max_pick_articulation_angle,
            max_alignment_articulation_angle,
            compatible_nozzle_tip_ids,
            bottom_camera_offsets,
        })
    }

    /// Java's `isManualNozzleTipChangeLocationUndefined`: a zero millimeter
    /// location means no manual change location is configured.
    pub fn is_manual_nozzle_tip_change_location_undefined(&self) -> bool {
        self.manual_nozzle_tip_change_location == Location::origin()
    }

    pub fn bottom_camera_offset(&self, camera_id: &str) -> Option<&Location> {
        self.bottom_camera_offsets.get(camera_id)
    }

    /// The vacuum actuator used for valve operation. Java's pre-version-200
    /// migration falls back to the vacuum-sense actuator when the dedicated
    /// actuator is missing.
    pub fn effective_vacuum_actuator_name(&self) -> Option<&str> {
        self.vacuum_actuator_name
            .as_deref()
            .or(if self.version < 200 {
                self.vacuum_sense_actuator_name.as_deref()
            } else {
                None
            })
    }

    /// The vacuum-sense actuator. Java's pre-version-200 migration falls back
    /// to the vacuum actuator when the sense actuator is missing.
    pub fn effective_vacuum_sense_actuator_name(&self) -> Option<&str> {
        self.vacuum_sense_actuator_name
            .as_deref()
            .or(if self.version < 200 {
                self.vacuum_actuator_name.as_deref()
            } else {
                None
            })
    }
}

fn parse_compatible_tips(entry: Element<'_, '_>) -> Result<Vec<String>> {
    let mut tips = Vec::new();
    for wrapper in entry.children().filter(|node| {
        node.is_element()
            && (node.has_tag_name("compatible-nozzle-tip-ids")
                || node.has_tag_name("compatibleNozzleTipIds"))
    }) {
        for item in wrapper.children().filter(|node| node.is_element()) {
            let id = item
                .text()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .context("empty compatible nozzle tip ID")?;
            tips.push(id.to_owned());
        }
    }
    Ok(tips)
}

fn parse_bottom_camera_offsets(entry: Element<'_, '_>) -> Result<HashMap<String, Location>> {
    let mut offsets = HashMap::new();
    for wrapper in entry.children().filter(|node| {
        node.is_element()
            && (node.has_tag_name("bottom-camera-offsets")
                || node.has_tag_name("bottomCameraOffsets"))
    }) {
        for map_entry in wrapper.children().filter(|node| node.is_element()) {
            let (key, location_node) = parse_map_entry(map_entry)?;
            ensure!(
                offsets.insert(key.clone(), location_node).is_none(),
                "duplicate bottom camera offset for {key:?}"
            );
        }
    }
    Ok(offsets)
}

fn parse_map_entry(entry: Element<'_, '_>) -> Result<(String, Location)> {
    if !entry.has_tag_name("entry") {
        if let Some(key) = entry
            .attribute("key")
            .or_else(|| entry.attribute("camera-id"))
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let location = xml::child(entry, "location")
                .map(parse_location_node)
                .transpose()
                .context("invalid bottom camera offset location")?
                .context("bottom camera offset entry missing location")?;
            return Ok((key.to_owned(), location));
        }
        // A direct map entry may be keyed by a child location and text.
        let key = entry
            .text()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .context("bottom camera offset entry missing key")?;
        let location = xml::child(entry, "location")
            .map(parse_location_node)
            .transpose()
            .context("invalid bottom camera offset location")?
            .context("bottom camera offset entry missing location")?;
        return Ok((key.to_owned(), location));
    }

    let mut key: Option<String> = entry
        .attribute("key")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let mut location_node = None;
    for child in entry.children().filter(|node| node.is_element()) {
        if child.has_tag_name("string") || child.has_tag_name("key") {
            if key.is_none() {
                key = child
                    .text()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
            }
        } else if child.has_tag_name("location") {
            location_node = Some(child);
        }
    }
    let key = key.context("bottom camera offset entry missing key")?;
    let location_node = location_node.context("bottom camera offset entry missing location")?;
    let location =
        parse_location_node(location_node).context("invalid bottom camera offset location")?;
    Ok((key, location))
}

impl Identifiable for ReferenceNozzle {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceNozzle {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn attr_any<'a>(node: Element<'a, '_>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| node.attribute(*name))
}

fn optional_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    attr_any(node, names)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn bool_attr_any(node: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    match attr_any(node, names) {
        Some(value) => xml::boolean(value).with_context(|| format!("invalid {}", names[0])),
        None => Ok(fallback),
    }
}

fn int_attr_any(node: Element<'_, '_>, names: &[&str], fallback: i32) -> Result<i32> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i32>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn number_attr_any(node: Element<'_, '_>, names: &[&str], fallback: f64) -> Result<f64> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(value)
}

fn child_node<'a, 'input>(
    parent: Element<'a, 'input>,
    names: &[&str],
) -> Option<Element<'a, 'input>> {
    parent
        .children()
        .find(|node| node.is_element() && names.iter().any(|name| node.has_tag_name(*name)))
}

fn child_value(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    let text = node.text().map(str::trim).unwrap_or("");
    if !text.is_empty() {
        return Ok(Some(text.to_owned()));
    }
    if let Some(value) = node
        .attribute("value")
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

fn child_string_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    match child_value(parent, names)? {
        Some(value) => Ok(Some(value.trim().to_owned())),
        None => Ok(None),
    }
}

fn unique_child_string_any(
    parent: Element<'_, '_>,
    names: &[&str],
    duplicate_error: &str,
) -> Result<Option<String>> {
    let mut nodes = parent
        .children()
        .filter(|node| node.is_element() && names.iter().any(|name| node.has_tag_name(*name)));
    let Some(node) = nodes.next() else {
        return Ok(None);
    };
    ensure!(nodes.next().is_none(), "{duplicate_error}");
    let text = node.text().map(str::trim).unwrap_or("");
    if !text.is_empty() {
        return Ok(Some(text.to_owned()));
    }
    if let Some(value) = node
        .attribute("value")
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

fn parse_length_node(node: Element<'_, '_>) -> Result<Length> {
    let units = match node.attribute("units") {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?,
        None => LengthUnit::Millimeters,
    };
    let raw = match node.attribute("value") {
        Some(raw) => raw,
        None => node.text().map(str::trim).unwrap_or("0"),
    };
    let value = if raw.trim().is_empty() {
        0.0
    } else {
        raw.trim()
            .parse::<f64>()
            .with_context(|| format!("invalid length value {raw:?}"))?
    };
    ensure!(value.is_finite(), "non-finite length value");
    Ok(Length::new(value, units))
}

fn child_length_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<Length>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    parse_length_node(node)
        .map(Some)
        .with_context(|| format!("invalid {}", names[0]))
}

fn child_location_any(
    parent: Element<'_, '_>,
    names: &[&str],
    fallback: Location,
) -> Result<Location> {
    let Some(node) = child_node(parent, names) else {
        return Ok(fallback);
    };
    parse_location_node(node).with_context(|| format!("invalid {}", names[0]))
}
