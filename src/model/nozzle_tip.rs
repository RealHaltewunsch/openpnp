//! Nozzle-tip configuration model ported from
//! `org.openpnp.machine.reference.ReferenceNozzleTip` and
//! `ReferenceNozzleTipCalibration`.
//!
//! This model covers saved configuration, tool-changer geometry, part
//! detection levels and calibration metadata. Runtime calibration and vision
//! execution stay in the Java application until those features are ported.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Nozzle-tip changer vision calibration location.
///
/// Mirrors `ReferenceNozzleTip.VisionCalibration`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VisionCalibration {
    #[default]
    None,
    FirstLocation,
    SecondLocation,
    ThirdLocation,
    LastLocation,
    TouchLocation,
}

impl VisionCalibration {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "FirstLocation" => Ok(Self::FirstLocation),
            "SecondLocation" => Ok(Self::SecondLocation),
            "ThirdLocation" => Ok(Self::ThirdLocation),
            "LastLocation" => Ok(Self::LastLocation),
            "TouchLocation" => Ok(Self::TouchLocation),
            other => bail!("invalid vision-calibration {other:?}"),
        }
    }
}

/// Trigger for vision calibration of a nozzle tip.
///
/// Mirrors `ReferenceNozzleTip.VisionCalibrationTrigger`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VisionCalibrationTrigger {
    #[default]
    Manual,
    MachineHome,
    NozzleTipChange,
}

impl VisionCalibrationTrigger {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Manual" => Ok(Self::Manual),
            "MachineHome" => Ok(Self::MachineHome),
            "NozzleTipChange" => Ok(Self::NozzleTipChange),
            other => bail!("invalid vision-calibration-trigger {other:?}"),
        }
    }
}

/// Trigger for nozzle-tip Z calibration.
///
/// Mirrors `ReferenceNozzleTip.ZCalibrationTrigger`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZCalibrationTrigger {
    #[default]
    Manual,
    MachineHome,
    NozzleTipChange,
}

impl ZCalibrationTrigger {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Manual" => Ok(Self::Manual),
            "MachineHome" => Ok(Self::MachineHome),
            "NozzleTipChange" => Ok(Self::NozzleTipChange),
            other => bail!("invalid z-calibration-trigger {other:?}"),
        }
    }

    /// Java's `isPerNozzleTip()`.
    pub const fn is_per_nozzle_tip(self) -> bool {
        matches!(self, Self::NozzleTipChange)
    }
}

/// Vacuum part-detection method.
///
/// Mirrors `ReferenceNozzleTip.VacuumMeasurementMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VacuumMeasurementMethod {
    #[default]
    None,
    Absolute,
    Difference,
}

impl VacuumMeasurementMethod {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "Absolute" => Ok(Self::Absolute),
            "Difference" => Ok(Self::Difference),
            other => bail!("invalid vacuum measurement method {other:?}"),
        }
    }

    /// Java's `isDifferenceMethod()`.
    pub const fn is_difference_method(self) -> bool {
        matches!(self, Self::Difference)
    }
}

/// Runout compensation algorithm for a nozzle tip.
///
/// Mirrors `ReferenceNozzleTipCalibration.RunoutCompensationAlgorithm`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunoutCompensationAlgorithm {
    Model,
    ModelAffine,
    ModelNoOffset,
    ModelNoOffsetAffine,
    ModelCameraOffset,
    #[default]
    ModelCameraOffsetAffine,
    Table,
}

impl RunoutCompensationAlgorithm {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Model" => Ok(Self::Model),
            "ModelAffine" => Ok(Self::ModelAffine),
            "ModelNoOffset" => Ok(Self::ModelNoOffset),
            "ModelNoOffsetAffine" => Ok(Self::ModelNoOffsetAffine),
            "ModelCameraOffset" => Ok(Self::ModelCameraOffset),
            "ModelCameraOffsetAffine" => Ok(Self::ModelCameraOffsetAffine),
            "Table" => Ok(Self::Table),
            other => bail!("invalid runout-compensation-algorithm {other:?}"),
        }
    }

    /// Java's calibration `@Commit` upgrade from version 2.0 to 2.1.
    const fn affine_upgrade(self) -> Self {
        match self {
            Self::Model => Self::ModelAffine,
            Self::ModelNoOffset => Self::ModelNoOffsetAffine,
            Self::ModelCameraOffset => Self::ModelCameraOffsetAffine,
            other => other,
        }
    }
}

/// Recalibration trigger for nozzle-tip calibration data.
///
/// Mirrors `ReferenceNozzleTipCalibration.RecalibrationTrigger`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecalibrationTrigger {
    NozzleTipChange,
    #[default]
    NozzleTipChangeInJob,
    MachineHome,
    Manual,
}

impl RecalibrationTrigger {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "NozzleTipChange" => Ok(Self::NozzleTipChange),
            "NozzleTipChangeInJob" => Ok(Self::NozzleTipChangeInJob),
            "MachineHome" => Ok(Self::MachineHome),
            "Manual" => Ok(Self::Manual),
            other => bail!("invalid recalibration-trigger {other:?}"),
        }
    }
}

/// Background calibration method for tip calibration images.
///
/// Mirrors `ReferenceNozzleTipCalibration.BackgroundCalibrationMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundCalibrationMethod {
    #[default]
    None,
    Brightness,
    BrightnessAndKeyColor,
}

impl BackgroundCalibrationMethod {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "Brightness" => Ok(Self::Brightness),
            "BrightnessAndKeyColor" => Ok(Self::BrightnessAndKeyColor),
            other => bail!("invalid background-calibration-method {other:?}"),
        }
    }
}

/// Lightweight metadata for one stage in a nozzle-tip calibration pipeline.
///
/// Full OpenCV stage execution is not ported yet. Only configuration identity
/// is kept so calibration XML stays readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrationPipelineStage {
    pub class_name: Option<String>,
    pub name: Option<String>,
    pub enabled: bool,
}

/// Saved calibration pipeline metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrationPipeline {
    pub stages: Vec<CalibrationPipelineStage>,
}

/// One saved runout-compensation entry keyed by nozzle ID or name.
#[derive(Clone, Debug, PartialEq)]
pub struct RunoutCompensationRecord {
    pub key: String,
    pub class_name: Option<String>,
    pub center_x: f64,
    pub center_y: f64,
    pub radius: f64,
    pub phase_shift: f64,
    pub peak_error: f64,
    pub rms_error: f64,
    pub units: LengthUnit,
}

/// Saved `ReferenceNozzleTipCalibration` settings and data.
#[derive(Clone, Debug, PartialEq)]
pub struct NozzleTipCalibration {
    pub pipeline: Option<CalibrationPipeline>,
    pub angle_subdivisions: i32,
    pub allow_misdetections: i32,
    pub angle_start: f64,
    pub angle_stop: f64,
    pub excenter_ratio: f64,
    pub enabled: bool,
    pub fail_homing: bool,
    pub bore_calibration: bool,
    pub bore_focus_start: Length,
    pub bore_focus_end: Length,
    pub runout_compensation_lookup: Vec<RunoutCompensationRecord>,
    pub runout_compensation_algorithm: RunoutCompensationAlgorithm,
    pub version: f64,
    pub recalibration_trigger: RecalibrationTrigger,
    pub background_calibration_method: BackgroundCalibrationMethod,
    pub minimum_detail_size: Length,
    pub background_min_hue: i32,
    pub background_max_hue: i32,
    pub background_tol_hue: i32,
    pub background_min_saturation: i32,
    pub background_max_saturation: i32,
    pub background_tol_saturation: i32,
    pub background_min_value: i32,
    pub background_max_value: i32,
    pub background_tol_value: i32,
    pub background_diagnostics: Option<String>,
    pub min_background_mask_value: i32,
    pub max_background_mask_value: i32,
    pub background_worst_saturation: i32,
    pub background_worst_hue_span: i32,
    pub background_worst_value: i32,
    pub angle_increment: Option<f64>,
    pub offset_threshold: Option<f64>,
    pub offset_threshold_length: Length,
    pub detection_threshold_margin: f64,
    pub calibration_z_offset: Length,
    pub calibration_tip_diameter: Length,
}

impl Default for NozzleTipCalibration {
    fn default() -> Self {
        Self {
            pipeline: None,
            angle_subdivisions: 6,
            allow_misdetections: 0,
            angle_start: -180.0,
            angle_stop: 180.0,
            excenter_ratio: 0.25,
            enabled: false,
            fail_homing: true,
            bore_calibration: false,
            bore_focus_start: Length::new(0.0, LengthUnit::Millimeters),
            bore_focus_end: Length::new(0.0, LengthUnit::Millimeters),
            runout_compensation_lookup: Vec::new(),
            runout_compensation_algorithm: RunoutCompensationAlgorithm::ModelCameraOffsetAffine,
            version: 2.1,
            recalibration_trigger: RecalibrationTrigger::NozzleTipChangeInJob,
            background_calibration_method: BackgroundCalibrationMethod::None,
            minimum_detail_size: Length::new(0.2, LengthUnit::Millimeters),
            background_min_hue: 0,
            background_max_hue: 0,
            background_tol_hue: 8,
            background_min_saturation: 0,
            background_max_saturation: 0,
            background_tol_saturation: 8,
            background_min_value: 0,
            background_max_value: 0,
            background_tol_value: 8,
            background_diagnostics: None,
            min_background_mask_value: 32,
            max_background_mask_value: 128,
            background_worst_saturation: 255 / 4,
            background_worst_hue_span: 255 / 6,
            background_worst_value: 255 / 2,
            angle_increment: None,
            offset_threshold: None,
            offset_threshold_length: Length::new(0.5, LengthUnit::Millimeters),
            detection_threshold_margin: 0.4,
            calibration_z_offset: Length::new(0.0, LengthUnit::Millimeters),
            calibration_tip_diameter: Length::new(0.0, LengthUnit::Millimeters),
        }
    }
}

/// One saved `<nozzle-tip>` entry from `machine.xml`.
///
/// Common fields mirror `AbstractNozzleTip` and `ReferenceNozzleTip`. Legacy
/// XML class names and unknown elements remain readable.
#[derive(Clone, Debug, PartialEq)]
pub struct NozzleTip {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub pick_dwell_milliseconds: i32,
    pub place_dwell_milliseconds: i32,
    pub place_blow_off_level: f64,
    pub changer_start_location: Location,
    pub changer_start_to_mid_speed: f64,
    pub changer_mid_location: Location,
    pub changer_mid_to_mid2_speed: f64,
    pub changer_mid_location_2: Location,
    pub changer_mid2_to_end_speed: f64,
    pub changer_end_location: Location,
    pub touch_location: Location,
    pub vision_calibration_z_adjust: Length,
    pub vision_calibration: VisionCalibration,
    pub vision_calibration_trigger: VisionCalibrationTrigger,
    pub vision_template_dimension_x: Length,
    pub vision_template_dimension_y: Length,
    pub vision_match_minimum_score: f64,
    pub vision_template_tolerance: Length,
    pub vision_calibration_max_passes: i32,
    pub vision_calibration_tolerance: Length,
    pub vision_template_image_empty_hash: Option<String>,
    pub vision_template_image_occupied_hash: Option<String>,
    pub vision_calibration_offset: Option<Location>,
    pub z_calibration_trigger: ZCalibrationTrigger,
    pub z_calibration_fail_homing: bool,
    pub template_nozzle_tip: bool,
    pub template_locked: bool,
    pub min_part_diameter: Length,
    pub max_part_diameter: Length,
    pub max_part_height: Length,
    pub max_pick_tolerance: Length,
    pub calibration: NozzleTipCalibration,
    pub method_part_on: VacuumMeasurementMethod,
    pub part_on_check_after_pick: bool,
    pub part_on_check_align: bool,
    pub part_on_check_before_place: bool,
    pub establish_part_on_level: bool,
    pub vacuum_level_part_on_low: f64,
    pub vacuum_level_part_on_high: f64,
    pub vacuum_difference_part_on_low: f64,
    pub vacuum_difference_part_on_high: f64,
    pub method_part_off: VacuumMeasurementMethod,
    pub establish_part_off_level: bool,
    pub part_off_check_after_place: bool,
    pub part_off_check_before_pick: bool,
    pub vacuum_level_part_off_low: f64,
    pub vacuum_level_part_off_high: f64,
    pub(crate) vacuum_level_part_on_low_count: usize,
    pub(crate) vacuum_level_part_on_high_count: usize,
    pub(crate) vacuum_level_part_off_low_count: usize,
    pub(crate) vacuum_level_part_off_high_count: usize,
    pub vacuum_difference_part_off_low: f64,
    pub vacuum_difference_part_off_high: f64,
    pub part_off_probing_milliseconds: i32,
    pub part_off_dwell_milliseconds: i32,
    pub diameter_low: Length,
    pub push_and_drag_allowed: bool,
    pub changer_actuator_post_step_one: Option<String>,
    pub changer_actuator_post_step_two: Option<String>,
    pub changer_actuator_post_step_three: Option<String>,
}

impl NozzleTip {
    /// Parse a standalone `<nozzle-tip>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("nozzle-tip.xml"),
            source,
            "nozzle-tip",
            Self::parse,
        )
    }

    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "nozzle tip requires an ID");
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);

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
        let place_blow_off_level =
            number_attr_any(entry, &["place-blow-off-level", "placeBlowOffLevel"], 0.0)?;

        let defaults = Self::defaults_for_parse();
        let changer_start_location = child_location_any(
            entry,
            &["changer-start-location", "changerStartLocation"],
            defaults.changer_start_location,
        )?;
        let changer_start_to_mid_speed = child_number_any(
            entry,
            &["changer-start-to-mid-speed", "changerStartToMidSpeed"],
            1.0,
        )?;
        let changer_mid_location = child_location_any(
            entry,
            &["changer-mid-location", "changerMidLocation"],
            defaults.changer_mid_location,
        )?;
        let changer_mid_to_mid2_speed = child_number_any(
            entry,
            &["changer-mid-to-mid-2-speed", "changerMidToMid2Speed"],
            1.0,
        )?;
        let changer_mid_location_2 = child_location_any(
            entry,
            &["changer-mid-location-2", "changerMidLocation2"],
            defaults.changer_mid_location_2,
        )?;
        let changer_mid2_to_end_speed = child_number_any(
            entry,
            &["changer-mid-2-to-end-speed", "changerMid2ToEndSpeed"],
            1.0,
        )?;
        let changer_end_location = child_location_any(
            entry,
            &["changer-end-location", "changerEndLocation"],
            defaults.changer_end_location,
        )?;
        let touch_location = child_location_any(
            entry,
            &["touch-location", "touchLocation"],
            defaults.touch_location,
        )?;
        let vision_calibration_z_adjust = child_length_any(
            entry,
            &[
                "vision-calibration-Z-adjust",
                "vision-calibration-z-adjust",
                "visionCalibrationZAdjust",
            ],
            defaults.vision_calibration_z_adjust,
        )?;

        let vision_calibration = match attr_any(entry, &["vision-calibration", "visionCalibration"])
        {
            Some(value) => VisionCalibration::parse(value)?,
            None => defaults.vision_calibration,
        };
        let vision_calibration_trigger = match attr_any(
            entry,
            &["vision-calibration-trigger", "visionCalibrationTrigger"],
        ) {
            Some(value) => VisionCalibrationTrigger::parse(value)?,
            None => defaults.vision_calibration_trigger,
        };
        let vision_template_dimension_x = child_length_any(
            entry,
            &["vision-template-dimension-x", "visionTemplateDimensionX"],
            defaults.vision_template_dimension_x,
        )?;
        let vision_template_dimension_y = child_length_any(
            entry,
            &["vision-template-dimension-y", "visionTemplateDimensionY"],
            defaults.vision_template_dimension_y,
        )?;
        let vision_match_minimum_score = number_attr_any(
            entry,
            &["vision-match-minimum-score", "visionMatchMinimumScore"],
            0.2,
        )?;
        let vision_template_tolerance = child_length_any(
            entry,
            &["vision-template-tolerance", "visionTemplateTolerance"],
            defaults.vision_template_tolerance,
        )?;
        let vision_calibration_max_passes = int_attr_any(
            entry,
            &[
                "vision-calibration-max-passes",
                "visionCalibrationMaxPasses",
            ],
            3,
        )?;
        let vision_calibration_tolerance = child_length_any(
            entry,
            &["vision-calibration-tolerance", "visionCalibrationTolerance"],
            defaults.vision_calibration_tolerance,
        )?;
        let vision_template_image_empty_hash = template_image_hash(
            entry,
            &["vision-template-image-empty", "visionTemplateImageEmpty"],
        )?;
        let vision_template_image_occupied_hash = template_image_hash(
            entry,
            &[
                "vision-template-image-occupied",
                "visionTemplateImageOccupied",
            ],
        )?;
        let vision_calibration_offset = match child_node(
            entry,
            &["vision-calibration-offset", "visionCalibrationOffset"],
        ) {
            Some(node) => {
                Some(parse_location_node(node).context("invalid vision-calibration-offset")?)
            }
            None => None,
        };

        let z_calibration_trigger =
            match attr_any(entry, &["z-calibration-trigger", "zCalibrationTrigger"]) {
                Some(value) => ZCalibrationTrigger::parse(value)?,
                None => defaults.z_calibration_trigger,
            };
        let z_calibration_fail_homing = bool_attr_any(
            entry,
            &["z-calibration-fail-homing", "zCalibrationFailHoming"],
            true,
        )?;
        let template_nozzle_tip =
            bool_attr_any(entry, &["template-nozzle-tip", "templateNozzleTip"], false)?;
        let template_locked = bool_attr_any(entry, &["template-locked", "templateLocked"], false)?;
        let min_part_diameter = child_length_any(
            entry,
            &["min-part-diameter", "minPartDiameter"],
            defaults.min_part_diameter,
        )?;
        let max_part_diameter = child_length_any(
            entry,
            &["max-part-diameter", "maxPartDiameter"],
            defaults.max_part_diameter,
        )?;
        let max_part_height = child_length_any(
            entry,
            &["max-part-height", "maxPartHeight"],
            defaults.max_part_height,
        )?;
        let max_pick_tolerance = child_length_any(
            entry,
            &["max-pick-tolerance", "maxPickTolerance"],
            defaults.max_pick_tolerance,
        )?;
        let calibration = match child_node(entry, &["calibration"]) {
            Some(node) => parse_calibration(node)?,
            None => NozzleTipCalibration::default(),
        };

        let method_part_on_node = child_value(entry, &["method-part-on", "methodPartOn"])?;
        let part_on_check_after_pick = child_bool_any(
            entry,
            &["part-on-check-after-pick", "partOnCheckAfterPick"],
            true,
        )?;
        let part_on_check_align =
            child_bool_any(entry, &["part-on-check-align", "partOnCheckAlign"], true)?;
        let part_on_check_before_place = child_bool_any(
            entry,
            &["part-on-check-before-place", "partOnCheckBeforePlace"],
            true,
        )?;
        let establish_part_on_level = bool_attr_any(
            entry,
            &["establish-part-on-level", "establishPartOnLevel"],
            false,
        )?;
        let count_children = |names: &[&str]| {
            entry
                .children()
                .filter(|node| {
                    node.is_element() && names.iter().any(|name| node.has_tag_name(*name))
                })
                .count()
        };
        let vacuum_level_part_on_low_count =
            count_children(&["vacuum-level-part-on-low", "vacuumLevelPartOnLow"]);
        let vacuum_level_part_on_high_count =
            count_children(&["vacuum-level-part-on-high", "vacuumLevelPartOnHigh"]);
        let vacuum_level_part_off_low_count =
            count_children(&["vacuum-level-part-off-low", "vacuumLevelPartOffLow"]);
        let vacuum_level_part_off_high_count =
            count_children(&["vacuum-level-part-off-high", "vacuumLevelPartOffHigh"]);
        let vacuum_level_part_on_low = child_number_any(
            entry,
            &["vacuum-level-part-on-low", "vacuumLevelPartOnLow"],
            0.0,
        )?;
        let vacuum_level_part_on_high = child_number_any(
            entry,
            &["vacuum-level-part-on-high", "vacuumLevelPartOnHigh"],
            0.0,
        )?;
        let vacuum_difference_part_on_low = child_number_any(
            entry,
            &["vacuum-difference-part-on-low", "vacuumDifferencePartOnLow"],
            0.0,
        )?;
        let vacuum_difference_part_on_high = child_number_any(
            entry,
            &[
                "vacuum-difference-part-on-high",
                "vacuumDifferencePartOnHigh",
            ],
            0.0,
        )?;

        let method_part_off_node = child_value(entry, &["method-part-off", "methodPartOff"])?;
        let establish_part_off_level = bool_attr_any(
            entry,
            &["establish-part-off-level", "establishPartOffLevel"],
            false,
        )?;
        let part_off_check_after_place = child_bool_any(
            entry,
            &["part-off-check-after-place", "partOffCheckAfterPlace"],
            true,
        )?;
        let part_off_check_before_pick = child_bool_any(
            entry,
            &["part-off-check-before-pick", "partOffCheckBeforePick"],
            true,
        )?;
        let vacuum_level_part_off_low = child_number_any(
            entry,
            &["vacuum-level-part-off-low", "vacuumLevelPartOffLow"],
            0.0,
        )?;
        let vacuum_level_part_off_high = child_number_any(
            entry,
            &["vacuum-level-part-off-high", "vacuumLevelPartOffHigh"],
            0.0,
        )?;
        let mut part_off_probing_milliseconds = int_attr_any(
            entry,
            &[
                "part-off-probing-milliseconds",
                "partOffProbingMilliseconds",
            ],
            0,
        )?;
        let part_off_dwell_milliseconds = int_attr_any(
            entry,
            &["part-off-dwell-milliseconds", "partOffDwellMilliseconds"],
            0,
        )?;
        let vacuum_difference_part_off_low = child_number_any(
            entry,
            &[
                "vacuum-difference-part-off-low",
                "vacuumDifferencePartOffLow",
            ],
            0.0,
        )?;
        let vacuum_difference_part_off_high = child_number_any(
            entry,
            &[
                "vacuum-difference-part-off-high",
                "vacuumDifferencePartOffHigh",
            ],
            0.0,
        )?;
        let diameter_low = child_length_any(
            entry,
            &["diameter-low", "diameterLow"],
            defaults.diameter_low,
        )?;
        let push_and_drag_allowed = bool_attr_any(
            entry,
            &["is-push-and-drag-allowed", "isPushAndDragAllowed"],
            false,
        )?;
        let changer_actuator_post_step_one = child_string_any(
            entry,
            &[
                "changer-actuator-post-step-one",
                "changerActuatorPostStepOne",
            ],
        )?;
        let changer_actuator_post_step_two = child_string_any(
            entry,
            &[
                "changer-actuator-post-step-two",
                "changerActuatorPostStepTwo",
            ],
        )?;
        let changer_actuator_post_step_three = child_string_any(
            entry,
            &[
                "changer-actuator-post-step-three",
                "changerActuatorPostStepThree",
            ],
        )?;

        // Java @Commit compatibility for pre-method part-detection settings.
        let (method_part_on, method_part_off) = match (method_part_on_node, method_part_off_node) {
            (Some(value), Some(off)) => (
                VacuumMeasurementMethod::parse(&value)?,
                VacuumMeasurementMethod::parse(&off)?,
            ),
            (Some(value), None) => {
                part_off_probing_milliseconds = pick_dwell_milliseconds;
                (
                    VacuumMeasurementMethod::parse(&value)?,
                    legacy_measurement_method(
                        vacuum_level_part_off_low,
                        vacuum_level_part_off_high,
                    ),
                )
            }
            (None, Some(off)) => (
                legacy_measurement_method(vacuum_level_part_on_low, vacuum_level_part_on_high),
                VacuumMeasurementMethod::parse(&off)?,
            ),
            (None, None) => {
                part_off_probing_milliseconds = pick_dwell_milliseconds;
                (
                    legacy_measurement_method(vacuum_level_part_on_low, vacuum_level_part_on_high),
                    legacy_measurement_method(
                        vacuum_level_part_off_low,
                        vacuum_level_part_off_high,
                    ),
                )
            }
        };

        Ok(Self {
            id,
            name,
            class_name,
            pick_dwell_milliseconds,
            place_dwell_milliseconds,
            place_blow_off_level,
            changer_start_location,
            changer_start_to_mid_speed,
            changer_mid_location,
            changer_mid_to_mid2_speed,
            changer_mid_location_2,
            changer_mid2_to_end_speed,
            changer_end_location,
            touch_location,
            vision_calibration_z_adjust,
            vision_calibration,
            vision_calibration_trigger,
            vision_template_dimension_x,
            vision_template_dimension_y,
            vision_match_minimum_score,
            vision_template_tolerance,
            vision_calibration_max_passes,
            vision_calibration_tolerance,
            vision_template_image_empty_hash,
            vision_template_image_occupied_hash,
            vision_calibration_offset,
            z_calibration_trigger,
            z_calibration_fail_homing,
            template_nozzle_tip,
            template_locked,
            min_part_diameter,
            max_part_diameter,
            max_part_height,
            max_pick_tolerance,
            calibration,
            method_part_on,
            part_on_check_after_pick,
            part_on_check_align,
            part_on_check_before_place,
            establish_part_on_level,
            vacuum_level_part_on_low,
            vacuum_level_part_on_high,
            vacuum_difference_part_on_low,
            vacuum_difference_part_on_high,
            method_part_off,
            establish_part_off_level,
            part_off_check_after_place,
            part_off_check_before_pick,
            vacuum_level_part_off_low,
            vacuum_level_part_off_high,
            vacuum_level_part_on_low_count,
            vacuum_level_part_on_high_count,
            vacuum_level_part_off_low_count,
            vacuum_level_part_off_high_count,
            vacuum_difference_part_off_low,
            vacuum_difference_part_off_high,
            part_off_probing_milliseconds,
            part_off_dwell_milliseconds,
            diameter_low,
            push_and_drag_allowed,
            changer_actuator_post_step_one,
            changer_actuator_post_step_two,
            changer_actuator_post_step_three,
        })
    }

    fn defaults_for_parse() -> Self {
        Self {
            id: String::new(),
            name: None,
            class_name: None,
            pick_dwell_milliseconds: 0,
            place_dwell_milliseconds: 0,
            place_blow_off_level: 0.0,
            changer_start_location: Location::origin(),
            changer_start_to_mid_speed: 1.0,
            changer_mid_location: Location::origin(),
            changer_mid_to_mid2_speed: 1.0,
            changer_mid_location_2: Location::origin(),
            changer_mid2_to_end_speed: 1.0,
            changer_end_location: Location::origin(),
            touch_location: Location::origin(),
            vision_calibration_z_adjust: Length::new(0.0, LengthUnit::Millimeters),
            vision_calibration: VisionCalibration::None,
            vision_calibration_trigger: VisionCalibrationTrigger::Manual,
            vision_template_dimension_x: Length::new(10.0, LengthUnit::Millimeters),
            vision_template_dimension_y: Length::new(10.0, LengthUnit::Millimeters),
            vision_match_minimum_score: 0.2,
            vision_template_tolerance: Length::new(4.0, LengthUnit::Millimeters),
            vision_calibration_max_passes: 3,
            vision_calibration_tolerance: Length::new(0.7, LengthUnit::Millimeters),
            vision_template_image_empty_hash: None,
            vision_template_image_occupied_hash: None,
            vision_calibration_offset: None,
            z_calibration_trigger: ZCalibrationTrigger::Manual,
            z_calibration_fail_homing: true,
            template_nozzle_tip: false,
            template_locked: false,
            min_part_diameter: Length::new(0.0, LengthUnit::Millimeters),
            max_part_diameter: Length::new(20.0, LengthUnit::Millimeters),
            max_part_height: Length::new(5.0, LengthUnit::Millimeters),
            max_pick_tolerance: Length::new(1.0, LengthUnit::Millimeters),
            calibration: NozzleTipCalibration::default(),
            method_part_on: VacuumMeasurementMethod::None,
            part_on_check_after_pick: true,
            part_on_check_align: true,
            part_on_check_before_place: true,
            establish_part_on_level: false,
            vacuum_level_part_on_low: 0.0,
            vacuum_level_part_on_high: 0.0,
            vacuum_difference_part_on_low: 0.0,
            vacuum_difference_part_on_high: 0.0,
            method_part_off: VacuumMeasurementMethod::None,
            establish_part_off_level: false,
            part_off_check_after_place: true,
            part_off_check_before_pick: true,
            vacuum_level_part_off_low: 0.0,
            vacuum_level_part_off_high: 0.0,
            vacuum_level_part_on_low_count: 0,
            vacuum_level_part_on_high_count: 0,
            vacuum_level_part_off_low_count: 0,
            vacuum_level_part_off_high_count: 0,
            vacuum_difference_part_off_low: 0.0,
            vacuum_difference_part_off_high: 0.0,
            part_off_probing_milliseconds: 0,
            part_off_dwell_milliseconds: 0,
            diameter_low: Length::new(0.0, LengthUnit::Millimeters),
            push_and_drag_allowed: false,
            changer_actuator_post_step_one: None,
            changer_actuator_post_step_two: None,
            changer_actuator_post_step_three: None,
        }
    }

    /// Resolve the configured vision-calibration slot location.
    pub fn vision_calibration_location(&self) -> Option<Location> {
        match self.vision_calibration {
            VisionCalibration::None => None,
            VisionCalibration::FirstLocation => Some(self.changer_start_location),
            VisionCalibration::SecondLocation => Some(self.changer_mid_location),
            VisionCalibration::ThirdLocation => Some(self.changer_mid_location_2),
            VisionCalibration::LastLocation => Some(self.changer_end_location),
            VisionCalibration::TouchLocation => Some(self.touch_location),
        }
    }
}

impl Identifiable for NozzleTip {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for NozzleTip {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn legacy_measurement_method(low: f64, high: f64) -> VacuumMeasurementMethod {
    if low < high {
        VacuumMeasurementMethod::Absolute
    } else {
        VacuumMeasurementMethod::None
    }
}

fn parse_calibration(node: Element<'_, '_>) -> Result<NozzleTipCalibration> {
    let defaults = NozzleTipCalibration::default();
    let mut version = number_attr_any(node, &["version"], 1.0)?;
    let mut algorithm = match attr_any(
        node,
        &[
            "runout-compensation-algorithm",
            "runoutCompensationAlgorithm",
        ],
    ) {
        Some(value) => RunoutCompensationAlgorithm::parse(value)?,
        None => defaults.runout_compensation_algorithm,
    };
    let pipeline = match child_node(node, &["pipeline", "cv-pipeline", "cvPipeline"]) {
        Some(node) => Some(parse_pipeline(node)?),
        None => None,
    };
    let recalibration_trigger =
        match attr_any(node, &["recalibration-trigger", "recalibrationTrigger"]) {
            Some(value) => RecalibrationTrigger::parse(value)?,
            None => defaults.recalibration_trigger,
        };
    let background_calibration_method = match attr_any(
        node,
        &[
            "background-calibration-method",
            "backgroundCalibrationMethod",
        ],
    ) {
        Some(value) => BackgroundCalibrationMethod::parse(value)?,
        None => defaults.background_calibration_method,
    };

    if version < 2.0 {
        version = 2.0;
        algorithm = RunoutCompensationAlgorithm::ModelCameraOffset;
    }
    if version < 2.1 {
        version = 2.1;
        algorithm = algorithm.affine_upgrade();
    }

    Ok(NozzleTipCalibration {
        pipeline,
        angle_subdivisions: int_attr_any(
            node,
            &["angle-subdivisions", "angleSubdivisions"],
            defaults.angle_subdivisions,
        )?,
        allow_misdetections: int_attr_any(
            node,
            &["allow-misdetections", "allowMisdetections"],
            defaults.allow_misdetections,
        )?,
        angle_start: number_attr_any(node, &["angle-start", "angleStart"], defaults.angle_start)?,
        angle_stop: number_attr_any(node, &["angle-stop", "angleStop"], defaults.angle_stop)?,
        excenter_ratio: number_attr_any(
            node,
            &["excenter-ratio", "excenterRatio"],
            defaults.excenter_ratio,
        )?,
        enabled: bool_attr_any(node, &["enabled"], defaults.enabled)?,
        fail_homing: bool_attr_any(node, &["fail-homing", "failHoming"], defaults.fail_homing)?,
        bore_calibration: bool_attr_any(
            node,
            &["bore-calibration", "boreCalibration"],
            defaults.bore_calibration,
        )?,
        bore_focus_start: child_length_any(
            node,
            &["bore-focus-start", "boreFocusStart"],
            defaults.bore_focus_start,
        )?,
        bore_focus_end: child_length_any(
            node,
            &["bore-focus-end", "boreFocusEnd"],
            defaults.bore_focus_end,
        )?,
        runout_compensation_lookup: parse_runout_lookup(node)?,
        runout_compensation_algorithm: algorithm,
        version,
        recalibration_trigger,
        background_calibration_method,
        minimum_detail_size: child_length_any(
            node,
            &["minimum-detail-size", "minimumDetailSize"],
            defaults.minimum_detail_size,
        )?,
        background_min_hue: int_attr_any(
            node,
            &["background-min-hue", "backgroundMinHue"],
            defaults.background_min_hue,
        )?,
        background_max_hue: int_attr_any(
            node,
            &["background-max-hue", "backgroundMaxHue"],
            defaults.background_max_hue,
        )?,
        background_tol_hue: int_attr_any(
            node,
            &["background-tol-hue", "backgroundTolHue"],
            defaults.background_tol_hue,
        )?,
        background_min_saturation: int_attr_any(
            node,
            &["background-min-saturation", "backgroundMinSaturation"],
            defaults.background_min_saturation,
        )?,
        background_max_saturation: int_attr_any(
            node,
            &["background-max-saturation", "backgroundMaxSaturation"],
            defaults.background_max_saturation,
        )?,
        background_tol_saturation: int_attr_any(
            node,
            &["background-tol-saturation", "backgroundTolSaturation"],
            defaults.background_tol_saturation,
        )?,
        background_min_value: int_attr_any(
            node,
            &["background-min-value", "backgroundMinValue"],
            defaults.background_min_value,
        )?,
        background_max_value: int_attr_any(
            node,
            &["background-max-value", "backgroundMaxValue"],
            defaults.background_max_value,
        )?,
        background_tol_value: int_attr_any(
            node,
            &["background-tol-value", "backgroundTolValue"],
            defaults.background_tol_value,
        )?,
        background_diagnostics: optional_attr(
            node,
            &["background-diagnostics", "backgroundDiagnostics"],
        ),
        min_background_mask_value: int_attr_any(
            node,
            &["min-background-mask-value", "minBackgroundMaskValue"],
            defaults.min_background_mask_value,
        )?,
        max_background_mask_value: int_attr_any(
            node,
            &["max-background-mask-value", "maxBackgroundMaskValue"],
            defaults.max_background_mask_value,
        )?,
        background_worst_saturation: int_attr_any(
            node,
            &["background-worst-saturation", "backgroundWorstSaturation"],
            defaults.background_worst_saturation,
        )?,
        background_worst_hue_span: int_attr_any(
            node,
            &["background-worst-hue-span", "backgroundWorstHueSpan"],
            defaults.background_worst_hue_span,
        )?,
        background_worst_value: int_attr_any(
            node,
            &["background-worst-value", "backgroundWorstValue"],
            defaults.background_worst_value,
        )?,
        angle_increment: optional_number_attr_any(node, &["angle-increment", "angleIncrement"])?,
        offset_threshold: optional_number_attr_any(node, &["offset-threshold", "offsetThreshold"])?,
        offset_threshold_length: child_length_any(
            node,
            &["offset-threshold-length", "offsetThresholdLength"],
            defaults.offset_threshold_length,
        )?,
        detection_threshold_margin: number_attr_any(
            node,
            &["detection-threshold-margin", "detectionThresholdMargin"],
            defaults.detection_threshold_margin,
        )?,
        calibration_z_offset: child_length_any(
            node,
            &[
                "calibration-Z-offset",
                "calibration-z-offset",
                "calibrationZOffset",
            ],
            defaults.calibration_z_offset,
        )?,
        calibration_tip_diameter: child_length_any(
            node,
            &["calibration-tip-diameter", "calibrationTipDiameter"],
            defaults.calibration_tip_diameter,
        )?,
    })
}

fn parse_pipeline(node: Element<'_, '_>) -> Result<CalibrationPipeline> {
    let mut stages = Vec::new();
    for list in node.children().filter(|child| {
        child.is_element() && (child.has_tag_name("stages") || child.has_tag_name("stage"))
    }) {
        let entries = if list.has_tag_name("stages") {
            list.children()
                .filter(|child| child.is_element())
                .collect::<Vec<_>>()
        } else {
            vec![list]
        };
        for entry in entries {
            stages.push(CalibrationPipelineStage {
                class_name: optional_attr(entry, &["class"]),
                name: optional_attr(entry, &["name"]),
                enabled: xml::bool_attr(entry, "enabled", true)?,
            });
        }
    }
    Ok(CalibrationPipeline { stages })
}

fn parse_runout_lookup(node: Element<'_, '_>) -> Result<Vec<RunoutCompensationRecord>> {
    let Some(list) = child_node(
        node,
        &["runout-compensation-lookup", "runoutCompensationLookup"],
    ) else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    let mut keys = std::collections::HashSet::new();
    for entry in list.children().filter(|node| node.is_element()) {
        let mut children = entry.children().filter(|node| node.is_element());
        let (key, record_node) = if entry.has_tag_name("entry") {
            let key_node = children.next().context("runout lookup entry missing key")?;
            let key = key_node
                .text()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .with_context(|| {
                    format!(
                        "empty runout lookup key in <{}>",
                        key_node.tag_name().name()
                    )
                })?;
            let record_node = children
                .next()
                .context("runout lookup entry missing record")?;
            (key.to_owned(), record_node)
        } else {
            let key = entry
                .attribute("key")
                .or_else(|| entry.text())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .context("runout lookup entry missing key")?
                .to_owned();
            (key, entry)
        };
        ensure!(
            keys.insert(key.clone()),
            "duplicate runout compensation entry for {key:?}"
        );
        let units = match record_node.attribute("units") {
            Some(raw) => {
                LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?
            }
            None => LengthUnit::Millimeters,
        };
        let number = |names: &[&str], fallback: f64| number_attr_any(record_node, names, fallback);
        records.push(RunoutCompensationRecord {
            key,
            class_name: optional_attr(record_node, &["class"]),
            center_x: number(&["center-x", "centerX"], 0.0)?,
            center_y: number(&["center-y", "centerY"], 0.0)?,
            radius: number(&["radius"], 0.0)?,
            phase_shift: number(&["phase-shift", "phaseShift"], 0.0)?,
            peak_error: number(&["peak-error", "peakError"], 0.0)?,
            rms_error: number(&["rms-error", "rmsError"], 0.0)?,
            units,
        });
    }
    Ok(records)
}

fn template_image_hash(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    if let Some(hash) = optional_attr(node, &["hash"]) {
        return Ok(Some(hash));
    }
    if let Some(text) = node.text().map(str::trim).filter(|value| !value.is_empty()) {
        return Ok(Some(text.to_owned()));
    }
    Ok(None)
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
    match optional_number_attr_any(node, names)? {
        Some(value) => Ok(value),
        None => Ok(fallback),
    }
}

fn optional_number_attr_any(node: Element<'_, '_>, names: &[&str]) -> Result<Option<f64>> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(None);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(Some(value))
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
        .filter(|v| !v.is_empty())
    {
        return Ok(Some(value.to_owned()));
    }
    bail!("empty <{}>", names[0])
}

fn child_string_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    match child_value(parent, names)? {
        Some(value) => Ok(Some(value.trim().to_owned())),
        None => Ok(None),
    }
}

fn child_bool_any(parent: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    let Some(value) = child_value(parent, names)? else {
        return Ok(fallback);
    };
    xml::boolean(&value).with_context(|| format!("invalid {} {value:?}", names[0]))
}

fn child_number_any(parent: Element<'_, '_>, names: &[&str], fallback: f64) -> Result<f64> {
    let Some(value) = child_value(parent, names)? else {
        return Ok(fallback);
    };
    let value = value
        .parse::<f64>()
        .with_context(|| format!("invalid {} {value:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(value)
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

fn child_length_any(parent: Element<'_, '_>, names: &[&str], fallback: Length) -> Result<Length> {
    let Some(node) = child_node(parent, names) else {
        return Ok(fallback);
    };
    parse_length_node(node).with_context(|| format!("invalid {}", names[0]))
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
