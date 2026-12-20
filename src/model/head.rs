//! Head configuration model ported from
//! `org.openpnp.machine.reference.ReferenceHead` and the saved fields of
//! `org.openpnp.spi.base.AbstractHead`.
//!
//! The model covers saved head configuration, homing and pump settings,
//! calibration fiducials, soft limits and child references. Runtime homing,
//! pump timing and motion planning stay in their own modules.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Saved `visual-homing-method` strategy.
///
/// Mirrors `org.openpnp.spi.base.AbstractHead.VisualHomingMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VisualHomingMethod {
    #[default]
    None,
    ResetToFiducialLocation,
    ResetToHomeLocation,
}

impl VisualHomingMethod {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "ResetToFiducialLocation" => Ok(Self::ResetToFiducialLocation),
            "ResetToHomeLocation" => Ok(Self::ResetToHomeLocation),
            other => bail!("invalid visual-homing-method {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ResetToFiducialLocation => "ResetToFiducialLocation",
            Self::ResetToHomeLocation => "ResetToHomeLocation",
        }
    }
}

/// Saved `vacuum-pump-control` mode.
///
/// Mirrors `org.openpnp.spi.base.AbstractHead.VacuumPumpControl`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VacuumPumpControl {
    None,
    #[default]
    PartOn,
    TaskDuration,
    KeepRunning,
}

impl VacuumPumpControl {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "PartOn" => Ok(Self::PartOn),
            "TaskDuration" => Ok(Self::TaskDuration),
            "KeepRunning" => Ok(Self::KeepRunning),
            other => bail!("invalid vacuum-pump-control {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::PartOn => "PartOn",
            Self::TaskDuration => "TaskDuration",
            Self::KeepRunning => "KeepRunning",
        }
    }
}

/// Saved `nozzle-solution` choice used by the Java solutions helper.
///
/// Mirrors `org.openpnp.machine.reference.ReferenceHead.NozzleSolution`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NozzleSolution {
    Standalone,
    DualNegated,
    DualCam,
}

impl NozzleSolution {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Standalone" => Ok(Self::Standalone),
            "DualNegated" => Ok(Self::DualNegated),
            "DualCam" => Ok(Self::DualCam),
            other => bail!("invalid nozzle-solution {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standalone => "Standalone",
            Self::DualNegated => "DualNegated",
            Self::DualCam => "DualCam",
        }
    }
}

/// Saved `<head>` entry from `machine.xml`.
///
/// Fields mirror `ReferenceHead` and `AbstractHead`; unknown elements remain
/// readable because parsing is tolerant of future or legacy XML additions.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceHead {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub visual_homing_method: VisualHomingMethod,
    pub vacuum_pump_control: VacuumPumpControl,
    pub pump_on_wait_milliseconds: i32,
    pub park_location: Location,
    pub soft_limits_enabled: bool,
    pub min_location: Option<Location>,
    pub max_location: Option<Location>,
    pub z_probe_actuator_name: Option<String>,
    pub pump_actuator_name: Option<String>,
    pub homing_fiducial_location: Location,
    pub calibration_primary_fiducial_location: Location,
    pub calibration_secondary_fiducial_location: Location,
    pub calibration_primary_fiducial_diameter: Option<Length>,
    pub calibration_secondary_fiducial_diameter: Option<Length>,
    pub calibration_test_object_diameter: Option<Length>,
    pub nozzle_solution: Option<NozzleSolution>,
    pub nozzle_solutions_multiplier: i32,
    pub nozzle_ids: Vec<String>,
    pub camera_ids: Vec<String>,
    pub actuator_ids: Vec<String>,
}

impl ReferenceHead {
    /// Parse a standalone `<head>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("head.xml"), source, "head", Self::parse)
    }

    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        Self::parse_with_fallback_id(entry, None)
    }

    /// Parse a head from `machine.xml`. Legacy machine fixtures can omit the
    /// head ID; the caller supplies the same stable fallback that the SPI
    /// structure view uses (`head-0`, `head-1`, ...).
    pub(crate) fn parse_with_fallback_id(
        entry: Element<'_, '_>,
        fallback_id: Option<&str>,
    ) -> Result<Self> {
        let id = match entry
            .attribute("id")
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(id) => id.to_owned(),
            None => fallback_id.map(str::to_owned).context("head requires id")?,
        };
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);

        let visual_homing_method =
            match attr_any(entry, &["visual-homing-method", "visualHomingMethod"]) {
                Some(value) => VisualHomingMethod::parse(value)?,
                None => VisualHomingMethod::default(),
            };
        let vacuum_pump_control =
            match attr_any(entry, &["vacuum-pump-control", "vacuumPumpControl"]) {
                Some(value) => VacuumPumpControl::parse(value)?,
                None => VacuumPumpControl::default(),
            };
        let pump_on_wait_milliseconds = int_attr_any(
            entry,
            &["pump-on-wait-milliseconds", "pumpOnWaitMilliseconds"],
            0,
        )?;
        ensure!(
            pump_on_wait_milliseconds >= 0,
            "invalid pump-on-wait-milliseconds: must not be negative"
        );
        let nozzle_solutions_multiplier = int_attr_any(
            entry,
            &["nozzle-solutions-multiplier", "nozzleSolutionsMultiplier"],
            1,
        )?;
        ensure!(
            nozzle_solutions_multiplier >= 1,
            "nozzle-solutions-multiplier must be at least 1"
        );
        let nozzle_solution = attr_any(entry, &["nozzle-solution", "nozzleSolution"])
            .map(NozzleSolution::parse)
            .transpose()?;

        let park_location = child_location_any(
            entry,
            &["park-location", "parkLocation"],
            Location::origin(),
        )?;
        let soft_limits_enabled =
            bool_child_or_attr_any(entry, &["soft-limits-enabled", "softLimitsEnabled"], false)?;
        let min_location = child_optional_location_any(entry, &["min-location", "minLocation"])?;
        let max_location = child_optional_location_any(entry, &["max-location", "maxLocation"])?;
        let z_probe_actuator_name =
            child_string_any(entry, &["z-probe-actuator-name", "zProbeActuatorName"])?;
        ensure!(
            entry
                .children()
                .filter(|node| {
                    node.is_element()
                        && (node.has_tag_name("pump-actuator-name")
                            || node.has_tag_name("pumpActuatorName"))
                })
                .count()
                <= 1,
            "ambiguous pump-actuator-name"
        );
        let pump_actuator_name =
            child_string_any(entry, &["pump-actuator-name", "pumpActuatorName"])?;
        let homing_fiducial_location = child_location_any(
            entry,
            &["homing-fiducial-location", "homingFiducialLocation"],
            Location::origin(),
        )?;
        let calibration_primary_fiducial_location = child_location_any(
            entry,
            &[
                "calibration-primary-fiducial-location",
                "calibrationPrimaryFiducialLocation",
            ],
            Location::origin(),
        )?;
        let calibration_secondary_fiducial_location = child_location_any(
            entry,
            &[
                "calibration-secondary-fiducial-location",
                "calibrationSecondaryFiducialLocation",
            ],
            Location::origin(),
        )?;
        let calibration_primary_fiducial_diameter = child_length_any(
            entry,
            &[
                "calibration-primary-fiducial-diameter",
                "calibrationPrimaryFiducialDiameter",
            ],
        )?;
        let calibration_secondary_fiducial_diameter = child_length_any(
            entry,
            &[
                "calibration-secondary-fiducial-diameter",
                "calibrationSecondaryFiducialDiameter",
            ],
        )?;
        let calibration_test_object_diameter = child_length_any(
            entry,
            &[
                "calibration-test-object-diameter",
                "calibrationTestObjectDiameter",
            ],
        )?;

        let nozzle_ids = child_ids(entry, "nozzles", "nozzle")?;
        let camera_ids = child_ids(entry, "cameras", "camera")?;
        let actuator_ids = child_ids(entry, "actuators", "actuator")?;

        Ok(Self {
            id,
            name,
            class_name,
            visual_homing_method,
            vacuum_pump_control,
            pump_on_wait_milliseconds,
            park_location,
            soft_limits_enabled,
            min_location,
            max_location,
            z_probe_actuator_name,
            pump_actuator_name,
            homing_fiducial_location,
            calibration_primary_fiducial_location,
            calibration_secondary_fiducial_location,
            calibration_primary_fiducial_diameter,
            calibration_secondary_fiducial_diameter,
            calibration_test_object_diameter,
            nozzle_solution,
            nozzle_solutions_multiplier,
            nozzle_ids,
            camera_ids,
            actuator_ids,
        })
    }
}

impl Identifiable for ReferenceHead {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceHead {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn child_ids(parent: Element<'_, '_>, wrapper: &str, item: &str) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for group in parent
        .children()
        .filter(|node| node.is_element() && node.has_tag_name(wrapper))
    {
        for child in group
            .children()
            .filter(|node| node.is_element() && node.has_tag_name(item))
        {
            let Some(id) = child
                .attribute("id")
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            ensure!(
                !ids.iter().any(|existing| existing == id),
                "duplicate {item} ID {id:?} in head"
            );
            ids.push(id.to_owned());
        }
    }
    Ok(ids)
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

fn bool_child_or_attr_any(parent: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    if let Some(value) = child_value(parent, names)? {
        return xml::boolean(&value).with_context(|| format!("invalid {}", names[0]));
    }
    bool_attr_any(parent, names, fallback)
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

fn child_optional_location_any(
    parent: Element<'_, '_>,
    names: &[&str],
) -> Result<Option<Location>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    parse_location_node(node)
        .map(Some)
        .with_context(|| format!("invalid {}", names[0]))
}
