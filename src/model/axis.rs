//! Axis configuration model ported from
//! `org.openpnp.machine.reference.axis.*` and the saved fields of
//! `org.openpnp.spi.base.AbstractAxis`, `AbstractCoordinateAxis`,
//! `AbstractControllerAxis`, `AbstractSingleTransformedAxis` and the reference
//! axis classes.
//!
//! The model covers saved configuration, driver binding, motion limits,
//! backlash, soft limits, safe zones, linear transforms, mapped axes and cam
//! parameters. Runtime kinematics and controller execution stay in their own
//! modules.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::{Identifiable, Length, LengthUnit, Named};
use crate::xml::{self, Element};

/// Saved `type` attribute of an axis.
///
/// Mirrors `org.openpnp.spi.Axis.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisType {
    X,
    Y,
    Z,
    Rotation,
}

impl AxisType {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "X" => Ok(Self::X),
            "Y" => Ok(Self::Y),
            "Z" => Ok(Self::Z),
            "Rotation" => Ok(Self::Rotation),
            other => bail!("invalid axis type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Rotation => "Rotation",
        }
    }

    pub const fn default_letter(self) -> &'static str {
        match self {
            Self::Rotation => "C",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

/// Saved Java axis class, resolved from the XML `class` attribute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisKind {
    Controller,
    LinearTransform,
    Virtual,
    Mapped,
    CamClockwise,
    CamCounterClockwise,
    #[default]
    Other,
}

impl AxisKind {
    fn parse_class(class_name: Option<&str>) -> Self {
        match class_name.and_then(|name| name.rsplit('.').next()) {
            Some("ReferenceControllerAxis") => Self::Controller,
            Some("ReferenceLinearTransformAxis") => Self::LinearTransform,
            Some("ReferenceVirtualAxis") => Self::Virtual,
            Some("ReferenceMappedAxis") => Self::Mapped,
            Some("ReferenceCamClockwiseAxis") => Self::CamClockwise,
            Some("ReferenceCamCounterClockwiseAxis") => Self::CamCounterClockwise,
            _ => Self::Other,
        }
    }
}

/// Backlash compensation strategy saved as `backlash-compensation-method`.
///
/// Mirrors `ReferenceControllerAxis.BacklashCompensationMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BacklashCompensationMethod {
    #[default]
    None,
    OneSidedPositioning,
    OneSidedOptimizedPositioning,
    DirectionalCompensation,
    DirectionalSneakUp,
}

impl BacklashCompensationMethod {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "OneSidedPositioning" => Ok(Self::OneSidedPositioning),
            "OneSidedOptimizedPositioning" => Ok(Self::OneSidedOptimizedPositioning),
            "DirectionalCompensation" => Ok(Self::DirectionalCompensation),
            "DirectionalSneakUp" => Ok(Self::DirectionalSneakUp),
            other => bail!("invalid backlash-compensation-method {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::OneSidedPositioning => "OneSidedPositioning",
            Self::OneSidedOptimizedPositioning => "OneSidedOptimizedPositioning",
            Self::DirectionalCompensation => "DirectionalCompensation",
            Self::DirectionalSneakUp => "DirectionalSneakUp",
        }
    }

    pub const fn is_one_sided_positioning_method(self) -> bool {
        matches!(
            self,
            Self::OneSidedPositioning | Self::OneSidedOptimizedPositioning
        )
    }

    pub const fn is_directional_method(self) -> bool {
        matches!(
            self,
            Self::DirectionalCompensation | Self::DirectionalSneakUp
        )
    }

    pub const fn is_speed_controlled_method(self) -> bool {
        matches!(
            self,
            Self::OneSidedPositioning
                | Self::OneSidedOptimizedPositioning
                | Self::DirectionalSneakUp
        )
    }
}

/// Presence and syntax of one saved `<axis>` length child.
///
/// The parsed value already applies defaults and unit conversion. Strict
/// setup checks still need to know whether the saved XML supplied the child
/// and its explicit `value`/`units` attributes without falling back to raw
/// XML field reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LengthSyntax {
    pub present: bool,
    pub has_value: bool,
    pub has_units: bool,
}

impl LengthSyntax {
    /// Validate the same explicit attributes that `xml::required` enforces.
    pub fn require_explicit(self, name: &str) -> Result<()> {
        ensure!(self.present, "missing axis {name}");
        ensure!(self.has_value, "<{name}> requires value");
        ensure!(self.has_units, "<{name}> requires units");
        Ok(())
    }
}

/// Saved `<axis>` entry from `machine.xml`.
///
/// Fields shared by controller, virtual, transformed and cam axes live in one
/// model; class-specific fields keep the Java defaults so existing and future
/// configuration files remain readable.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceAxis {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub kind: AxisKind,
    pub axis_type: Option<AxisType>,
    pub driver_id: Option<String>,
    pub letter: Option<String>,
    pub home_coordinate: Length,
    /// True when the saved XML contained a `<home-coordinate>` child.
    pub home_coordinate_defined: bool,
    /// Saved syntax of explicit length children used by strict checks.
    pub home_coordinate_syntax: LengthSyntax,
    pub acceptable_tolerance_syntax: LengthSyntax,
    pub soft_limit_low_syntax: LengthSyntax,
    pub soft_limit_high_syntax: LengthSyntax,
    pub safe_zone_low_syntax: LengthSyntax,
    pub safe_zone_high_syntax: LengthSyntax,

    // ReferenceControllerAxis fields.
    pub version: f64,
    /// Version before Java's controller-axis migration was applied.
    pub saved_version: f64,
    /// Soft-limit values before Java's controller-axis migration was applied.
    pub saved_soft_limit_low_enabled: bool,
    pub saved_soft_limit_high_enabled: bool,
    pub saved_soft_limit_low: Length,
    pub saved_soft_limit_high: Length,
    pub backlash_compensation_method: BacklashCompensationMethod,
    pub acceptable_tolerance: Length,
    pub backlash_offset: Length,
    pub sneak_up_offset: Length,
    pub backlash_speed_factor: f64,
    pub limit_rotation: bool,
    pub wrap_around_rotation: bool,
    pub invert_linear_rotational: bool,
    pub pre_move_command: Option<String>,
    pub soft_limit_low: Length,
    pub soft_limit_low_enabled: bool,
    pub soft_limit_high: Length,
    pub soft_limit_high_enabled: bool,
    pub safe_zone_low: Length,
    pub safe_zone_low_enabled: bool,
    pub safe_zone_high: Length,
    pub safe_zone_high_enabled: bool,
    pub feedrate_per_second: Length,
    pub acceleration_per_second_2: Length,
    pub jerk_per_second_3: Length,
    pub resolution: f64,

    // ReferenceLinearTransformAxis fields.
    pub input_axis_x_id: Option<String>,
    pub input_axis_y_id: Option<String>,
    pub input_axis_z_id: Option<String>,
    pub input_axis_rotation_id: Option<String>,
    pub factor_x: f64,
    pub factor_y: f64,
    pub factor_z: f64,
    pub factor_rotation: f64,
    pub offset: Length,
    pub compensation: bool,

    // AbstractSingleTransformedAxis / ReferenceMappedAxis fields.
    pub input_axis_id: Option<String>,
    pub map_input_0: Length,
    pub map_output_0: Length,
    pub map_input_1: Length,
    pub map_output_1: Length,

    // ReferenceCamCounterClockwiseAxis fields.
    pub cam_radius: Length,
    pub cam_arms_angle: f64,
    pub cam_wheel_radius: Length,
    pub cam_wheel_gap: Length,
}

impl ReferenceAxis {
    /// Parse a standalone `<axis>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("axis.xml"), source, "axis", Self::parse)
    }

    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "axis requires an ID");
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);
        let kind = AxisKind::parse_class(class_name.as_deref());
        let axis_type = match attr_any(entry, &["type"]) {
            Some(value) => Some(AxisType::parse(value)?),
            None => None,
        };
        let driver_id = optional_attr(entry, &["driver-id", "driverId"]);
        let letter = optional_attr(entry, &["letter"]);
        let (home_coordinate, home_coordinate_syntax) =
            child_length_with_syntax(entry, &["home-coordinate", "homeCoordinate"])?;
        let home_coordinate_defined = home_coordinate_syntax.present;
        let home_coordinate =
            home_coordinate.unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));

        let version = number_attr_any(entry, &["version"], 0.0)?;
        ensure!(version >= 0.0, "axis version must not be negative");
        let backlash_compensation_method = match attr_any(
            entry,
            &["backlash-compensation-method", "backlashCompensationMethod"],
        ) {
            Some(value) => BacklashCompensationMethod::parse(value)?,
            None => BacklashCompensationMethod::default(),
        };
        let (acceptable_tolerance, acceptable_tolerance_syntax) =
            child_length_with_syntax(entry, &["acceptable-tolerance", "acceptableTolerance"])?;
        let acceptable_tolerance =
            acceptable_tolerance.unwrap_or_else(|| Length::new(0.025, LengthUnit::Millimeters));
        let backlash_offset = child_length_any(entry, &["backlash-offset", "backlashOffset"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let sneak_up_offset = child_length_any(entry, &["sneak-up-offset", "sneakUpOffset"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let backlash_speed_factor = number_attr_any(
            entry,
            &["backlash-speed-factor", "backlashSpeedFactor"],
            0.25,
        )?;
        ensure!(
            backlash_speed_factor >= 0.0,
            "axis backlash-speed-factor must not be negative"
        );
        let limit_rotation = bool_attr_any(entry, &["limit-rotation", "limitRotation"], false)?;
        let wrap_around_rotation = bool_attr_any(
            entry,
            &["wrap-around-rotation", "wrapAroundRotation"],
            false,
        )?;
        let invert_linear_rotational = bool_attr_any(
            entry,
            &["invert-linear-rotational", "invertLinearRotational"],
            false,
        )?;
        let pre_move_command =
            match child_string_any(entry, &["pre-move-command", "preMoveCommand"])? {
                Some(command) => Some(command),
                None => optional_attr(entry, &["pre-move-command", "preMoveCommand"]),
            };
        let (soft_limit_low, soft_limit_low_syntax) =
            child_length_with_syntax(entry, &["soft-limit-low", "softLimitLow"])?;
        let mut soft_limit_low =
            soft_limit_low.unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let mut soft_limit_low_enabled = bool_attr_any(
            entry,
            &["soft-limit-low-enabled", "softLimitLowEnabled"],
            false,
        )?;
        let (soft_limit_high, soft_limit_high_syntax) =
            child_length_with_syntax(entry, &["soft-limit-high", "softLimitHigh"])?;
        let mut soft_limit_high =
            soft_limit_high.unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let mut soft_limit_high_enabled = bool_attr_any(
            entry,
            &["soft-limit-high-enabled", "softLimitHighEnabled"],
            false,
        )?;
        let (safe_zone_low, safe_zone_low_syntax) =
            child_length_with_syntax(entry, &["safe-zone-low", "safeZoneLow"])?;
        let safe_zone_low =
            safe_zone_low.unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let safe_zone_low_enabled = bool_attr_any(
            entry,
            &["safe-zone-low-enabled", "safeZoneLowEnabled"],
            false,
        )?;
        let (safe_zone_high, safe_zone_high_syntax) =
            child_length_with_syntax(entry, &["safe-zone-high", "safeZoneHigh"])?;
        let safe_zone_high =
            safe_zone_high.unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let safe_zone_high_enabled = bool_attr_any(
            entry,
            &["safe-zone-high-enabled", "safeZoneHighEnabled"],
            false,
        )?;
        let feedrate_per_second =
            child_length_any(entry, &["feedrate-per-second", "feedratePerSecond"])?
                .unwrap_or_else(|| Length::new(250.0, LengthUnit::Millimeters));
        let acceleration_per_second_2 = child_length_any(
            entry,
            &[
                "acceleration-per-second-2",
                "acceleration-per-second2",
                "accelerationPerSecond2",
            ],
        )?
        .unwrap_or_else(|| Length::new(500.0, LengthUnit::Millimeters));
        let jerk_per_second_3 = child_length_any(
            entry,
            &["jerk-per-second-3", "jerk-per-second3", "jerkPerSecond3"],
        )?
        .unwrap_or_else(|| Length::new(2000.0, LengthUnit::Millimeters));
        let resolution = child_number_any(entry, &["resolution"], 0.0001)?;
        ensure!(resolution.is_finite(), "axis resolution must be finite");
        // Java's getResolution()/setResolution() clamp non-positive values.
        let resolution = if resolution <= 0.0 {
            0.0001
        } else {
            resolution
        };

        // Java's @Commit migration for ReferenceControllerAxis.
        let saved_version = version;
        let saved_soft_limit_low_enabled = soft_limit_low_enabled;
        let saved_soft_limit_high_enabled = soft_limit_high_enabled;
        let saved_soft_limit_low = soft_limit_low;
        let saved_soft_limit_high = soft_limit_high;
        let mut version = version;
        if kind == AxisKind::Controller && version < 2.0 {
            version = 2.0;
            if axis_type == Some(AxisType::Rotation) {
                soft_limit_low_enabled = false;
                soft_limit_high_enabled = false;
                soft_limit_low = Length::new(-180.0, LengthUnit::Millimeters);
                soft_limit_high = Length::new(180.0, LengthUnit::Millimeters);
            }
        }

        let input_axis_x_id = optional_attr(
            entry,
            &["input-axis-X-id", "input-axis-x-id", "inputAxisXId"],
        );
        let input_axis_y_id = optional_attr(
            entry,
            &["input-axis-Y-id", "input-axis-y-id", "inputAxisYId"],
        );
        let input_axis_z_id = optional_attr(
            entry,
            &["input-axis-Z-id", "input-axis-z-id", "inputAxisZId"],
        );
        let input_axis_rotation_id = optional_attr(
            entry,
            &[
                "input-axis-rotation-id",
                "input-axis-Rotation-id",
                "inputAxisRotationId",
            ],
        );
        let factor_x = number_attr_any(entry, &["factor-x", "factorX"], 0.0)?;
        let factor_y = number_attr_any(entry, &["factor-y", "factorY"], 0.0)?;
        let factor_z = number_attr_any(entry, &["factor-z", "factorZ"], 0.0)?;
        let factor_rotation = number_attr_any(entry, &["factor-rotation", "factorRotation"], 0.0)?;
        let offset = child_length_any(entry, &["offset"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let compensation = bool_attr_any(entry, &["compensation"], false)?;

        let input_axis_id = optional_attr(entry, &["input-axis-id", "inputAxisId"]);
        let map_input_0 = child_length_any(entry, &["map-input-0", "mapInput0"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let map_output_0 = child_length_any(entry, &["map-output-0", "mapOutput0"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let map_input_1 = child_length_any(entry, &["map-input-1", "mapInput1"])?
            .unwrap_or_else(|| Length::new(1.0, LengthUnit::Millimeters));
        let map_output_1 = child_length_any(entry, &["map-output-1", "mapOutput1"])?
            .unwrap_or_else(|| Length::new(1.0, LengthUnit::Millimeters));

        let cam_radius = child_length_any(entry, &["cam-radius", "camRadius"])?
            .unwrap_or_else(|| Length::new(24.0, LengthUnit::Millimeters));
        let cam_arms_angle = child_number_any(entry, &["cam-arms-angle", "camArmsAngle"], 180.0)?;
        let cam_wheel_radius = child_length_any(entry, &["cam-wheel-radius", "camWheelRadius"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));
        let cam_wheel_gap = child_length_any(entry, &["cam-wheel-gap", "camWheelGap"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));

        for (name, value) in [
            ("backlash-speed-factor", backlash_speed_factor),
            ("factor-x", factor_x),
            ("factor-y", factor_y),
            ("factor-z", factor_z),
            ("factor-rotation", factor_rotation),
            ("cam-arms-angle", cam_arms_angle),
        ] {
            ensure!(value.is_finite(), "axis {name} must be finite");
        }

        Ok(Self {
            id,
            name,
            class_name,
            kind,
            axis_type,
            driver_id,
            letter,
            home_coordinate,
            home_coordinate_defined,
            home_coordinate_syntax,
            acceptable_tolerance_syntax,
            soft_limit_low_syntax,
            soft_limit_high_syntax,
            safe_zone_low_syntax,
            safe_zone_high_syntax,
            version,
            saved_version,
            saved_soft_limit_low_enabled,
            saved_soft_limit_high_enabled,
            saved_soft_limit_low,
            saved_soft_limit_high,
            backlash_compensation_method,
            acceptable_tolerance,
            backlash_offset,
            sneak_up_offset,
            backlash_speed_factor,
            limit_rotation,
            wrap_around_rotation,
            invert_linear_rotational,
            pre_move_command,
            soft_limit_low,
            soft_limit_low_enabled,
            soft_limit_high,
            soft_limit_high_enabled,
            safe_zone_low,
            safe_zone_low_enabled,
            safe_zone_high,
            safe_zone_high_enabled,
            feedrate_per_second,
            acceleration_per_second_2,
            jerk_per_second_3,
            resolution,
            input_axis_x_id,
            input_axis_y_id,
            input_axis_z_id,
            input_axis_rotation_id,
            factor_x,
            factor_y,
            factor_z,
            factor_rotation,
            offset,
            compensation,
            input_axis_id,
            map_input_0,
            map_output_0,
            map_input_1,
            map_output_1,
            cam_radius,
            cam_arms_angle,
            cam_wheel_radius,
            cam_wheel_gap,
        })
    }

    pub fn short_class_name(&self) -> Option<&str> {
        self.class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next())
    }

    pub fn is_controller_axis(&self) -> bool {
        self.kind == AxisKind::Controller
            || matches!(
                self.kind,
                AxisKind::CamClockwise | AxisKind::CamCounterClockwise
            )
    }

    pub fn is_linear_transform_axis(&self) -> bool {
        self.kind == AxisKind::LinearTransform
    }

    /// Effective controller letter, matching Java's empty-string fallback.
    pub fn effective_letter(&self) -> &str {
        self.letter.as_deref().unwrap_or("")
    }

    /// Primary input axis of a linear transform axis, selected by its own type.
    pub fn primary_input_axis_id(&self) -> Option<&str> {
        match self.axis_type {
            Some(AxisType::X) => self.input_axis_x_id.as_deref(),
            Some(AxisType::Y) => self.input_axis_y_id.as_deref(),
            Some(AxisType::Z) => self.input_axis_z_id.as_deref(),
            Some(AxisType::Rotation) => self.input_axis_rotation_id.as_deref(),
            None => None,
        }
    }

    /// Mirrors `ReferenceLinearTransformAxis.getLinearTransform()`.
    pub fn linear_transform_coefficients(&self) -> Result<[f64; 5]> {
        for (factor, axis, label) in [
            (self.factor_x, &self.input_axis_x_id, "X"),
            (self.factor_y, &self.input_axis_y_id, "Y"),
            (self.factor_z, &self.input_axis_z_id, "Z"),
            (
                self.factor_rotation,
                &self.input_axis_rotation_id,
                "Rotation",
            ),
        ] {
            ensure!(
                factor == 0.0 || axis.is_some(),
                "{} has {label} factor but no input axis",
                self.name.as_deref().unwrap_or(&self.id)
            );
        }
        let offset = length_in_mm(self.offset)?;
        Ok([
            if self.input_axis_x_id.is_some() {
                self.factor_x
            } else {
                0.0
            },
            if self.input_axis_y_id.is_some() {
                self.factor_y
            } else {
                0.0
            },
            if self.input_axis_z_id.is_some() {
                self.factor_z
            } else {
                0.0
            },
            if self.input_axis_rotation_id.is_some() {
                self.factor_rotation
            } else {
                0.0
            },
            offset,
        ])
    }

    /// Mirrors `ReferenceMappedAxis.getScale()`.
    pub fn mapped_scale(&self) -> f64 {
        let input0 = length_in_mm(self.map_input_0).unwrap_or(0.0);
        let output0 = length_in_mm(self.map_output_0).unwrap_or(0.0);
        let input1 = length_in_mm(self.map_input_1).unwrap_or(1.0);
        let output1 = length_in_mm(self.map_output_1).unwrap_or(1.0);
        let dividend = output1 - output0;
        let divisor = input1 - input0;
        if divisor == 0.0 || dividend == 0.0 {
            1.0
        } else {
            dividend / divisor
        }
    }
}

fn length_in_mm(length: Length) -> Result<f64> {
    match length.units() {
        Some(_) => Ok(length.convert_to_units(LengthUnit::Millimeters)?.value()),
        None => Ok(length.value()),
    }
}

impl Identifiable for ReferenceAxis {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceAxis {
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

fn child_length_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<Length>> {
    Ok(child_length_with_syntax(parent, names)?.0)
}

fn child_length_with_syntax(
    parent: Element<'_, '_>,
    names: &[&str],
) -> Result<(Option<Length>, LengthSyntax)> {
    let Some(node) = child_node(parent, names) else {
        return Ok((None, LengthSyntax::default()));
    };
    let syntax = LengthSyntax {
        present: true,
        has_value: node
            .attribute("value")
            .is_some_and(|value| !value.trim().is_empty()),
        has_units: node
            .attribute("units")
            .is_some_and(|value| !value.trim().is_empty()),
    };
    let value = parse_length_node(node).with_context(|| format!("invalid {}", names[0]))?;
    Ok((Some(value), syntax))
}

fn child_number_any(parent: Element<'_, '_>, names: &[&str], fallback: f64) -> Result<f64> {
    let Some(node) = child_node(parent, names) else {
        return Ok(fallback);
    };
    let raw = node
        .attribute("value")
        .or_else(|| node.text())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(raw) = raw else {
        return Ok(fallback);
    };
    let value = raw
        .parse::<f64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(value)
}

fn child_string_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    Ok(node
        .text()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_explicit_length_syntax_for_strict_checks() {
        let axis = ReferenceAxis::from_xml(
            r#"<axis id="x">
                <home-coordinate units="Millimeters" value="1"/>
                <acceptable-tolerance value="0.05" units="Millimeters"/>
                <soft-limit-low value="-5" units="Millimeters"/>
                <safe-zone-low units="Millimeters"/>
            </axis>"#,
        )
        .unwrap();
        assert!(axis.home_coordinate_syntax.present);
        assert!(axis.home_coordinate_syntax.has_value);
        assert!(axis.home_coordinate_syntax.has_units);
        assert!(axis.acceptable_tolerance_syntax.has_value);
        assert!(axis.soft_limit_low_syntax.present);
        assert!(!axis.soft_limit_high_syntax.present);
        assert!(axis.safe_zone_low_syntax.present);
        assert!(!axis.safe_zone_low_syntax.has_value);
        assert!(axis.safe_zone_low_syntax.has_units);

        let error = axis
            .safe_zone_low_syntax
            .require_explicit("safe-zone-low")
            .unwrap_err();
        assert!(error.to_string().contains("<safe-zone-low> requires value"));
        let error = axis
            .soft_limit_high_syntax
            .require_explicit("soft-limit-high")
            .unwrap_err();
        assert!(error.to_string().contains("missing axis soft-limit-high"));
    }

    #[test]
    fn recognizes_legacy_camel_case_length_syntax() {
        let axis = ReferenceAxis::from_xml(
            r#"<axis id="x"><homeCoordinate value="2" units="Millimeters"/></axis>"#,
        )
        .unwrap();
        assert!(axis.home_coordinate_syntax.present);
        assert!(axis.home_coordinate_syntax.has_value);
        assert!(axis.home_coordinate_syntax.has_units);
        assert_eq!(axis.home_coordinate.value(), 2.0);
    }
}
