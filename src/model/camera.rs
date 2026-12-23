//! Camera configuration model ported from
//! `org.openpnp.machine.reference.camera.ReferenceCamera`,
//! `org.openpnp.machine.reference.camera.AbstractSettlingCamera`,
//! `org.openpnp.spi.base.AbstractCamera` and the saved fields of the common
//! reference camera classes.
//!
//! The model covers saved configuration, head mounting, transforms, light
//! flags, settling, capture-device options and calibration metadata. Runtime
//! capture, OpenCV settling and lens-calibration execution remain in their own
//! modules.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Viewing direction saved as `looking="Down"` or `looking="Up"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraLooking {
    #[default]
    Down,
    Up,
}

impl CameraLooking {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Down" => Ok(Self::Down),
            "Up" => Ok(Self::Up),
            other => bail!("invalid camera looking {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Down => "Down",
            Self::Up => "Up",
        }
    }
}

/// Settling algorithm saved in `settle-method`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraSettleMethod {
    FixedTime,
    Maximum,
    Mean,
    Euclidean,
    Square,
    Motion,
}

impl CameraSettleMethod {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "FixedTime" => Ok(Self::FixedTime),
            "Maximum" => Ok(Self::Maximum),
            "Mean" => Ok(Self::Mean),
            "Euclidean" => Ok(Self::Euclidean),
            "Square" => Ok(Self::Square),
            "Motion" => Ok(Self::Motion),
            other => bail!("invalid settle-method {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FixedTime => "FixedTime",
            Self::Maximum => "Maximum",
            Self::Mean => "Mean",
            Self::Euclidean => "Euclidean",
            Self::Square => "Square",
            Self::Motion => "Motion",
        }
    }
}

/// Saved `focus-sensing-method`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusSensingMethod {
    #[default]
    None,
    AutoFocus,
}

impl FocusSensingMethod {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "AutoFocus" => Ok(Self::AutoFocus),
            other => bail!("invalid focus-sensing-method {other:?}"),
        }
    }
}

/// Background shade used by `SimulatedUpCamera`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraBackgroundScenario {
    Black,
    #[default]
    Dark,
    Green,
    Magenta,
    BlackAndDark,
    DarkAndGrey,
    DarkAndBlueTint,
}

impl CameraBackgroundScenario {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Black" => Ok(Self::Black),
            "Dark" => Ok(Self::Dark),
            "Green" => Ok(Self::Green),
            "Magenta" => Ok(Self::Magenta),
            "BlackAndDark" => Ok(Self::BlackAndDark),
            "DarkAndGrey" => Ok(Self::DarkAndGrey),
            "DarkAndBlueTint" => Ok(Self::DarkAndBlueTint),
            other => bail!("invalid background-scenario {other:?}"),
        }
    }
}

/// Saved `LensCalibrationParams` calibration metadata.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraLensCalibration {
    pub enabled: bool,
    pub camera_matrix: Vec<f64>,
    pub distortion_coefficients: Vec<f64>,
}

/// Saved `AdvancedCalibration` metadata. Unknown calibration pipeline details
/// stay readable through `crate::camera_image::AdvancedCalibration`.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraAdvancedCalibration {
    pub enabled: bool,
    pub overriding_old_transforms_and_distortion_correction_settings: bool,
    pub valid: bool,
    pub data_available: bool,
    pub alpha_percent: i32,
    pub raw_cropped_image_width: Option<u32>,
    pub raw_cropped_image_height: Option<u32>,
    pub camera_matrix: Vec<f64>,
    pub distortion_coefficients: Vec<f64>,
    pub rectification_matrix: Vec<f64>,
    pub calibrated_offsets: Option<Location>,
    pub principal_point_vector: Option<Vec<f64>>,
    pub camera_origin_vector: Option<Vec<f64>>,
    pub camera_z_unit_vector: Option<Vec<f64>>,
}

/// One saved `CapturePropertyHolder` from `OpenPnpCaptureCamera`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CameraCaptureProperty {
    pub property: Option<String>,
    pub value: Option<i32>,
    pub auto: Option<bool>,
}

/// One saved `<camera>` entry from `machine.xml` or a head's `<cameras>`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceCamera {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub head_id: Option<String>,
    pub looking: CameraLooking,
    pub axis_x_id: Option<String>,
    pub axis_y_id: Option<String>,
    pub axis_z_id: Option<String>,
    pub axis_rotation_id: Option<String>,

    /// Mounting offset from the head or machine reference.
    pub head_offsets: Location,
    pub safe_z: Option<Length>,
    pub error_offsets: Location,

    /// Optical scale in the saved unit-aware shape.
    pub units_per_pixel: Location,
    pub units_per_pixel_secondary: Option<Location>,
    pub camera_primary_z: Option<Length>,
    pub camera_secondary_z: Option<Length>,
    pub default_z: Option<Length>,
    pub enable_units_per_pixel_3d: bool,
    pub auto_view_plane_z: bool,
    pub roaming_radius: Length,
    pub vision_provider_class: Option<String>,
    pub focus_provider_class: Option<String>,

    /// Frame geometry and preview settings.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: f64,
    pub suspend_preview_in_tasks: bool,
    pub auto_visible: bool,
    pub shown_in_multi_camera_view: bool,

    /// Light behavior around captures.
    pub before_capture_light_on: bool,
    pub user_action_light_on: bool,
    pub after_capture_light_off: bool,
    pub anti_glare_light_off: bool,
    pub light_actuator_id: Option<String>,
    pub allow_machine_actuators: bool,

    /// Saved image transforms.
    pub rotation: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    pub offset_x: i32,
    pub offset_y: i32,
    pub crop_width: i32,
    pub crop_height: i32,
    pub scale_width: i32,
    pub scale_height: i32,
    pub deinterlace: bool,

    /// White-balance and gamma settings.
    pub red_balance: f64,
    pub green_balance: f64,
    pub blue_balance: f64,
    pub red_gamma: f64,
    pub green_gamma: f64,
    pub blue_gamma: f64,
    pub white_balance_lead_fractile: f64,
    pub white_balance_clip_fractile: f64,
    pub white_balance_gamma_fractile: f64,
    pub red_color_map: Vec<f64>,
    pub green_color_map: Vec<f64>,
    pub blue_color_map: Vec<f64>,

    /// Capture retry and focus settings.
    pub capture_try_count: i32,
    pub capture_try_timeout_ms: i32,
    pub focus_sensing_method: FocusSensingMethod,

    /// `AbstractSettlingCamera` settings.
    pub max_relative_motion: f64,
    pub min_motion_template_match_score: f64,
    pub min_contrast_range: f64,
    pub settle_method: Option<CameraSettleMethod>,
    pub settle_time_ms: i64,
    pub settle_timeout_ms: i64,
    pub settle_threshold: f64,
    pub settle_debounce: i32,
    pub settle_full_color: bool,
    pub settle_gaussian_blur: i32,
    pub settle_gradients: bool,
    pub settle_mask_circle: f64,
    pub settle_contrast_enhance: f64,
    pub settle_diagnostics: bool,

    /// Lens and advanced calibration metadata.
    pub calibration: CameraLensCalibration,
    pub advanced_calibration: Option<CameraAdvancedCalibration>,

    /// Class-specific simulation and capture-device fields.
    pub source_uri: Option<String>,
    /// `MjpgCaptureCamera` stream URL and connection timeout.
    pub mjpg_url: Option<String>,
    pub mjpg_timeout_ms: i32,
    pub image_units_per_pixel: Option<Location>,
    pub image_offset: Location,
    pub simulated_rotation: f64,
    pub simulated_scale: f64,
    pub simulated_distortion: f64,
    pub simulated_y_rotation: f64,
    pub simulated_flipped: bool,
    pub simulated_focal_blur: bool,
    pub background_scenario: Option<CameraBackgroundScenario>,
    pub simulated_location: Option<Location>,
    pub simulated_units_per_pixel: Option<Location>,
    pub focal_length: Option<Length>,
    pub sensor_diagonal: Option<Length>,
    pub primary_fiducial: Location,
    pub secondary_fiducial: Location,
    pub pick_location_tolerance_mm: f64,
    pub pick_location_minimum_score: f64,
    pub place_location_tolerance_mm: f64,
    pub place_location_minimum_score: f64,
    pub filter_test_image_vision: bool,
    pub sub_pixel_rendering: bool,
    pub unique_id: Option<String>,
    pub format_id: Option<i32>,
    pub freeze_properties: bool,
    pub device_index: Option<i32>,
    pub preferred_width: Option<u32>,
    pub preferred_height: Option<u32>,
    pub capture_properties: HashMap<String, CameraCaptureProperty>,
}

impl ReferenceCamera {
    /// Parse a standalone `<camera>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("camera.xml"), source, "camera", |entry| {
            Self::parse(entry, None)
        })
    }

    pub(crate) fn parse(entry: Element<'_, '_>, head_id: Option<String>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "camera requires an ID");
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);
        let short_class = class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next());
        let is_image = short_class == Some("ImageCamera");
        let is_mjpg = short_class == Some("MjpgCaptureCamera");
        let is_simulated_up = short_class == Some("SimulatedUpCamera");
        let is_openpnp_capture = short_class == Some("OpenPnpCaptureCamera");

        let default_looking = if is_simulated_up {
            CameraLooking::Up
        } else {
            CameraLooking::Down
        };
        let looking = match attr_any(entry, &["looking"]) {
            Some(value) => CameraLooking::parse(value)?,
            None => default_looking,
        };

        let default_units_per_pixel = if is_image || is_mjpg {
            Location::new(LengthUnit::Millimeters, 0.04233, 0.04233, 0.0, 0.0)
        } else if is_simulated_up {
            Location::new(LengthUnit::Millimeters, 0.0234375, 0.0234375, 0.0, 0.0)
        } else {
            Location::origin()
        };
        let units_per_pixel = match child_node(entry, &["units-per-pixel", "unitsPerPixel"]) {
            Some(node) => parse_location_node(node).context("invalid units-per-pixel")?,
            None => default_units_per_pixel,
        };

        let fetch_locations = |names: &[&str], default: Location| -> Result<Location> {
            match child_node(entry, names) {
                Some(node) => {
                    parse_location_node(node).with_context(|| format!("invalid {}", names[0]))
                }
                None => Ok(default),
            }
        };

        let width = match attr_any(entry, &["width"]) {
            Some(raw) => Some(parse_u32(raw, "width")?),
            None if is_image || is_simulated_up => Some(640),
            None if is_openpnp_capture => None,
            None => None,
        };
        let height = match attr_any(entry, &["height"]) {
            Some(raw) => Some(parse_u32(raw, "height")?),
            None if is_image || is_simulated_up => Some(480),
            None if is_openpnp_capture => None,
            None => None,
        };

        let fps = number_attr_any(entry, &["fps"], 5.0)?;
        ensure!(fps > 0.0, "camera {id} fps must be positive");

        let rotation = number_attr_any(entry, &["rotation"], 0.0)?;
        let offset_x = int_attr_any(entry, &["offset-x", "offsetX"], 0)?;
        let offset_y = int_attr_any(entry, &["offset-y", "offsetY"], 0)?;
        let crop_width = int_attr_any(entry, &["crop-width", "cropWidth"], 0)?;
        let crop_height = int_attr_any(entry, &["crop-height", "cropHeight"], 0)?;
        let scale_width = int_attr_any(entry, &["scale-width", "scaleWidth"], 0)?;
        let scale_height = int_attr_any(entry, &["scale-height", "scaleHeight"], 0)?;
        for (name, value) in [
            ("crop-width", crop_width),
            ("crop-height", crop_height),
            ("scale-width", scale_width),
            ("scale-height", scale_height),
        ] {
            ensure!(
                value >= 0,
                "camera {id} {name} must not be negative, got {value}"
            );
        }
        let settle_time_ms = i64_attr_any(entry, &["settle-time-ms", "settleTimeMs"], 250)?;
        let settle_timeout_ms =
            i64_attr_any(entry, &["settle-timeout-ms", "settleTimeoutMs"], 500)?;
        let settle_debounce = int_attr_any(entry, &["settle-debounce", "settleDebounce"], 0)?;
        let settle_gaussian_blur =
            int_attr_any(entry, &["settle-gaussian-blur", "settleGaussianBlur"], 0)?;
        let capture_try_count = int_attr_any(entry, &["capture-try-count", "captureTryCount"], 4)?;
        let capture_try_timeout_ms = int_attr_any(
            entry,
            &["capture-try-timeout-ms", "captureTryTimeoutMs"],
            2000,
        )?;
        ensure!(
            capture_try_count >= 0,
            "camera {id} capture-try-count must not be negative"
        );
        ensure!(
            capture_try_timeout_ms >= 0,
            "camera {id} capture-try-timeout-ms must not be negative"
        );
        ensure!(
            settle_time_ms >= 0 && settle_timeout_ms >= 0,
            "camera {id} settle time values must not be negative"
        );
        ensure!(
            settle_debounce >= 0 && settle_gaussian_blur >= 0,
            "camera {id} settle debounce and blur must not be negative"
        );

        let settle_method = match attr_any(entry, &["settle-method", "settleMethod"]) {
            Some(value) => Some(CameraSettleMethod::parse(value)?),
            None => None,
        };
        let focus_sensing_method =
            match attr_any(entry, &["focus-sensing-method", "focusSensingMethod"]) {
                Some(value) => FocusSensingMethod::parse(value)?,
                None => FocusSensingMethod::default(),
            };

        let calibration = parse_lens_calibration(entry)?;
        let advanced_calibration =
            match child_node(entry, &["advanced-calibration", "advancedCalibration"]) {
                Some(node) => Some(parse_advanced_calibration(node)?),
                None => None,
            };

        let safe_z = child_length_any(entry, &["safe-z", "safeZ"])?;
        let camera_primary_z = child_length_any(entry, &["camera-primary-z", "cameraPrimaryZ"])?;
        let camera_secondary_z =
            child_length_any(entry, &["camera-secondary-z", "cameraSecondaryZ"])?;
        let default_z = child_length_any(entry, &["default-z", "defaultZ"])?;
        let units_per_pixel_secondary = optional_child_location(
            entry,
            &["units-per-pixel-secondary", "unitsPerPixelSecondary"],
        )?;
        let roaming_radius = child_length_any(entry, &["roaming-radius", "roamingRadius"])?
            .unwrap_or_else(|| Length::new(0.0, LengthUnit::Millimeters));

        let image_units_per_pixel =
            optional_child_location(entry, &["image-units-per-pixel", "imageUnitsPerPixel"])?;
        let image_offset = fetch_locations(&["image-offset", "imageOffset"], Location::origin())?;
        let simulated_location =
            optional_child_location(entry, &["simulated-location", "simulatedLocation"])?;
        let simulated_units_per_pixel = optional_child_location(
            entry,
            &["simulated-units-per-pixel", "simulatedUnitsPerPixel"],
        )?;
        let (default_focal, default_sensor) = if is_image || is_simulated_up {
            (
                Some(Length::new(6.0, LengthUnit::Millimeters)),
                Some(Length::new(4.4, LengthUnit::Millimeters)),
            )
        } else {
            (None, None)
        };
        let focal_length = match child_length_any(entry, &["focal-length", "focalLength"])? {
            Some(value) => Some(value),
            None => default_focal,
        };
        let sensor_diagonal = match child_length_any(entry, &["sensor-diagonal", "sensorDiagonal"])?
        {
            Some(value) => Some(value),
            None => default_sensor,
        };

        let source_uri = match child_string_any(entry, &["source-uri", "sourceUri"])? {
            Some(value) => Some(value),
            None if is_image => Some("classpath://samples/pnp-test/pnp-test.png".to_owned()),
            None => None,
        };
        let mjpg_url = optional_attr(entry, &["mjpgURL", "mjpg-url", "mjpg-u-r-l", "url", "URL"]);
        let mjpg_timeout_ms = int_attr_any(entry, &["timeout", "mjpg-timeout-ms"], 3000)?;
        ensure!(
            mjpg_timeout_ms >= 0,
            "camera {id} timeout must not be negative"
        );

        let background_scenario =
            match attr_any(entry, &["background-scenario", "backgroundScenario"]) {
                Some(value) => Some(CameraBackgroundScenario::parse(value)?),
                None if is_simulated_up => Some(CameraBackgroundScenario::Dark),
                None => None,
            };

        let camera = Self {
            id,
            name,
            class_name,
            head_id,
            looking,
            axis_x_id: optional_attr(entry, &["axis-X-id", "axis-x-id", "axisXId"]),
            axis_y_id: optional_attr(entry, &["axis-Y-id", "axis-y-id", "axisYId"]),
            axis_z_id: optional_attr(entry, &["axis-Z-id", "axis-z-id", "axisZId"]),
            axis_rotation_id: optional_attr(
                entry,
                &["axis-rotation-id", "axisRotationId", "axis-Rotation-id"],
            ),
            head_offsets: fetch_locations(&["head-offsets", "headOffsets"], Location::origin())?,
            safe_z,
            error_offsets: fetch_locations(&["error-offsets", "errorOffsets"], Location::origin())?,
            units_per_pixel,
            units_per_pixel_secondary,
            camera_primary_z,
            camera_secondary_z,
            default_z,
            enable_units_per_pixel_3d: bool_attr_any(
                entry,
                &["enable-units-per-pixel-3-d", "enableUnitsPerPixel3D"],
                false,
            )?,
            auto_view_plane_z: bool_attr_any(
                entry,
                &["auto-view-plane-z", "autoViewPlaneZ"],
                false,
            )?,
            roaming_radius,
            vision_provider_class: child_class_any(entry, &["vision-provider", "visionProvider"])?,
            focus_provider_class: child_class_any(entry, &["focus-provider", "focusProvider"])?,
            width,
            height,
            fps,
            suspend_preview_in_tasks: bool_attr_any(
                entry,
                &["suspend-preview-in-tasks", "suspendPreviewInTasks"],
                false,
            )?,
            auto_visible: bool_attr_any(entry, &["auto-visible", "autoVisible"], false)?,
            shown_in_multi_camera_view: bool_attr_any(
                entry,
                &["shown-in-multi-camera-view", "shownInMultiCameraView"],
                true,
            )?,
            before_capture_light_on: bool_attr_any(
                entry,
                &["before-capture-light-on", "beforeCaptureLightOn"],
                true,
            )?,
            user_action_light_on: bool_attr_any(
                entry,
                &["user-action-light-on", "userActionLightOn"],
                true,
            )?,
            after_capture_light_off: bool_attr_any(
                entry,
                &["after-capture-light-off", "afterCaptureLightOff"],
                false,
            )?,
            anti_glare_light_off: bool_attr_any(
                entry,
                &["anti-glare-light-off", "antiGlareLightOff"],
                false,
            )?,
            light_actuator_id: optional_attr(entry, &["light-actuator-id", "lightActuatorId"]),
            allow_machine_actuators: bool_attr_any(
                entry,
                &["allow-machine-actuators", "allowMachineActuators"],
                false,
            )?,
            rotation,
            flip_x: bool_attr_any(entry, &["flip-x", "flipX"], false)?,
            flip_y: bool_attr_any(entry, &["flip-y", "flipY"], false)?,
            offset_x,
            offset_y,
            crop_width,
            crop_height,
            scale_width,
            scale_height,
            deinterlace: bool_attr_any(entry, &["deinterlace"], false)?,
            red_balance: number_attr_any(entry, &["red-balance", "redBalance"], 1.0)?,
            green_balance: number_attr_any(entry, &["green-balance", "greenBalance"], 1.0)?,
            blue_balance: number_attr_any(entry, &["blue-balance", "blueBalance"], 1.0)?,
            red_gamma: number_attr_any(entry, &["red-gamma", "redGamma"], 1.0)?,
            green_gamma: number_attr_any(entry, &["green-gamma", "greenGamma"], 1.0)?,
            blue_gamma: number_attr_any(entry, &["blue-gamma", "blueGamma"], 1.0)?,
            white_balance_lead_fractile: number_attr_any(
                entry,
                &["white-balance-lead-fractile", "whiteBalanceLeadFractile"],
                0.8,
            )?,
            white_balance_clip_fractile: number_attr_any(
                entry,
                &["white-balance-clip-fractile", "whiteBalanceClipFractile"],
                0.99,
            )?,
            white_balance_gamma_fractile: number_attr_any(
                entry,
                &["white-balance-gamma-fractile", "whiteBalanceGammaFractile"],
                0.5,
            )?,
            red_color_map: child_float_array_any(entry, &["red-color-map", "redColorMap"])?,
            green_color_map: child_float_array_any(entry, &["green-color-map", "greenColorMap"])?,
            blue_color_map: child_float_array_any(entry, &["blue-color-map", "blueColorMap"])?,
            capture_try_count,
            capture_try_timeout_ms,
            focus_sensing_method,
            max_relative_motion: number_attr_any(
                entry,
                &["max-relative-motion", "maxRelativeMotion"],
                0.05,
            )?,
            min_motion_template_match_score: number_attr_any(
                entry,
                &[
                    "min-motion-template-match-score",
                    "minMotionTemplateMatchScore",
                ],
                0.9,
            )?,
            min_contrast_range: number_attr_any(
                entry,
                &["min-contrast-range", "minContrastRange"],
                16.0,
            )?,
            settle_method,
            settle_time_ms,
            settle_timeout_ms,
            settle_threshold: number_attr_any(
                entry,
                &["settle-threshold", "settleThreshold"],
                0.0,
            )?,
            settle_debounce,
            settle_full_color: bool_attr_any(
                entry,
                &["settle-full-color", "settleFullColor"],
                false,
            )?,
            settle_gaussian_blur,
            settle_gradients: bool_attr_any(
                entry,
                &["settle-gradients", "settleGradients"],
                false,
            )?,
            settle_mask_circle: number_attr_any(
                entry,
                &["settle-mask-circle", "settleMaskCircle"],
                0.0,
            )?,
            settle_contrast_enhance: number_attr_any(
                entry,
                &["settle-contrast-enhance", "settleContrastEnhance"],
                0.0,
            )?,
            settle_diagnostics: bool_attr_any(
                entry,
                &["settle-diagnostics", "settleDiagnostics"],
                false,
            )?,
            calibration,
            advanced_calibration,
            source_uri,
            mjpg_url,
            mjpg_timeout_ms,
            image_units_per_pixel,
            image_offset,
            simulated_rotation: number_attr_any(
                entry,
                &["simulated-rotation", "simulatedRotation"],
                0.0,
            )?,
            simulated_scale: number_attr_any(entry, &["simulated-scale", "simulatedScale"], 1.0)?,
            simulated_distortion: number_attr_any(
                entry,
                &["simulated-distortion", "simulatedDistortion"],
                0.0,
            )?,
            simulated_y_rotation: number_attr_any(
                entry,
                &["simulated-y-rotation", "simulatedYRotation"],
                0.0,
            )?,
            simulated_flipped: bool_attr_any(
                entry,
                &["simulated-flipped", "simulatedFlipped"],
                false,
            )?,
            simulated_focal_blur: bool_attr_any(
                entry,
                &["simulate-focal-blur", "simulateFocalBlur"],
                false,
            )?,
            background_scenario,
            simulated_location,
            simulated_units_per_pixel,
            focal_length,
            sensor_diagonal,
            primary_fiducial: fetch_locations(
                &["primary-fiducial", "primaryFiducial"],
                Location::origin(),
            )?,
            secondary_fiducial: fetch_locations(
                &["secondary-fiducial", "secondaryFiducial"],
                Location::origin(),
            )?,
            pick_location_tolerance_mm: number_attr_any(
                entry,
                &["pick-location-tolerance-mm", "pickLocationToleranceMm"],
                0.1,
            )?,
            pick_location_minimum_score: number_attr_any(
                entry,
                &["pick-location-minimum-score", "pickLocationMinimumScore"],
                0.87,
            )?,
            place_location_tolerance_mm: number_attr_any(
                entry,
                &["place-location-tolerance-mm", "placeLocationToleranceMm"],
                0.1,
            )?,
            place_location_minimum_score: number_attr_any(
                entry,
                &["place-location-minimum-score", "placeLocationMinimumScore"],
                0.58,
            )?,
            filter_test_image_vision: bool_attr_any(
                entry,
                &["filter-test-image-vision", "filterTestImageVision"],
                true,
            )?,
            sub_pixel_rendering: bool_attr_any(
                entry,
                &["sub-pixel-rendering", "subPixelRendering"],
                true,
            )?,
            unique_id: optional_attr(entry, &["unique-id", "uniqueId"]),
            format_id: optional_int_attr_any(entry, &["format-id", "formatId"])?,
            freeze_properties: bool_attr_any(
                entry,
                &["freeze-properties", "freezeProperties"],
                false,
            )?,
            device_index: optional_int_attr_any(entry, &["deviceIndex", "device-index"])?,
            preferred_width: optional_u32_attr_any(entry, &["preferredWidth", "preferred-width"])?,
            preferred_height: optional_u32_attr_any(
                entry,
                &["preferredHeight", "preferred-height"],
            )?,
            capture_properties: parse_capture_properties(entry)?,
        };

        camera.validate()?;
        Ok(camera)
    }

    fn validate(&self) -> Result<()> {
        ensure!(!self.id.trim().is_empty(), "camera requires an ID");
        ensure!(
            self.units_per_pixel.x().is_finite() && self.units_per_pixel.y().is_finite(),
            "camera {} has non-finite units per pixel",
            self.id
        );
        ensure!(
            self.rotation.is_finite(),
            "camera {} has non-finite rotation",
            self.id
        );
        ensure!(
            self.fps > 0.0 && self.fps.is_finite(),
            "camera {} fps must be finite and positive",
            self.id
        );
        for (name, value) in [
            ("max-relative-motion", self.max_relative_motion),
            (
                "min-motion-template-match-score",
                self.min_motion_template_match_score,
            ),
            ("min-contrast-range", self.min_contrast_range),
            ("settle-threshold", self.settle_threshold),
            ("settle-mask-circle", self.settle_mask_circle),
            ("settle-contrast-enhance", self.settle_contrast_enhance),
        ] {
            ensure!(
                value.is_finite(),
                "camera {} has non-finite {name}",
                self.id
            );
        }
        Ok(())
    }

    /// Short Java class name, if one was saved.
    pub fn short_class_name(&self) -> Option<&str> {
        self.class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next())
    }

    pub fn looks_up(&self) -> bool {
        self.looking == CameraLooking::Up
    }

    /// True when the saved advanced calibration replaces the old transforms
    /// and distortion correction.
    pub fn advanced_calibration_applied(&self) -> bool {
        self.advanced_calibration.as_ref().is_some_and(|advanced| {
            advanced.enabled
                && advanced.overriding_old_transforms_and_distortion_correction_settings
                && advanced.valid
        })
    }

    /// Effective camera settle wait. Fixed-time settling uses the saved time;
    /// adaptive methods wait at least their timeout so one fresh frame follows
    /// the whole settle window.
    pub fn settle_wait_ms(&self) -> i64 {
        match self.settle_method {
            None | Some(CameraSettleMethod::FixedTime) => self.settle_time_ms,
            Some(_) => self.settle_time_ms.max(self.settle_timeout_ms),
        }
    }

    /// Effective head offset including saved advanced calibration offset, when
    /// the advanced calibration is applied.
    pub fn calibrated_head_offsets(&self) -> Location {
        if !self.advanced_calibration_applied() {
            return self.head_offsets;
        }
        let Some(advanced) = &self.advanced_calibration else {
            return self.head_offsets;
        };
        let Some(offset) = advanced.calibrated_offsets else {
            return self.head_offsets;
        };
        match (self.head_offsets.units(), offset.units()) {
            (Some(units), Some(_)) => {
                let offset = offset.convert_to_units(units).unwrap_or(offset);
                Location::new(
                    units,
                    self.head_offsets.x() + offset.x(),
                    self.head_offsets.y() + offset.y(),
                    self.head_offsets.z() + offset.z(),
                    self.head_offsets.rotation() + offset.rotation(),
                )
            }
            _ => self.head_offsets,
        }
    }
}

impl Identifiable for ReferenceCamera {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceCamera {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn parse_lens_calibration(entry: Element<'_, '_>) -> Result<CameraLensCalibration> {
    let Some(node) = child_node(entry, &["calibration"]) else {
        return Ok(CameraLensCalibration::default());
    };
    let enabled = bool_attr_any(node, &["enabled"], false)?;
    let camera_matrix =
        child_float_array_any(node, &["camera-matrix", "cameraMatrix", "cameraMatrixArr"])?;
    ensure!(
        camera_matrix.is_empty() || camera_matrix.len() == 9,
        "lens camera matrix requires 9 values, got {}",
        camera_matrix.len()
    );
    let distortion_coefficients = child_float_array_any(
        node,
        &[
            "distortion-coefficients",
            "distortionCoefficients",
            "distortionCoefficientsArr",
        ],
    )?;
    ensure!(
        distortion_coefficients.is_empty() || matches!(distortion_coefficients.len(), 4 | 5 | 8),
        "lens distortion coefficients require 5 values (4 or 8 also accepted), got {}",
        distortion_coefficients.len()
    );
    Ok(CameraLensCalibration {
        enabled,
        camera_matrix,
        distortion_coefficients,
    })
}

fn parse_advanced_calibration(node: Element<'_, '_>) -> Result<CameraAdvancedCalibration> {
    let camera_matrix = child_float_array_any(node, &["camera-matrix", "cameraMatrix"])?;
    ensure!(
        camera_matrix.is_empty() || camera_matrix.len() == 9,
        "advanced camera matrix requires 9 values, got {}",
        camera_matrix.len()
    );
    let distortion_coefficients =
        child_float_array_any(node, &["distortion-coefficients", "distortionCoefficients"])?;
    let rectification_matrix =
        child_float_array_any(node, &["rectification-matrix", "rectificationMatrix"])?;
    ensure!(
        rectification_matrix.is_empty() || rectification_matrix.len() == 9,
        "advanced rectification matrix requires 9 values, got {}",
        rectification_matrix.len()
    );
    let calibrated_offsets =
        optional_child_location(node, &["calibrated-offsets", "calibratedOffsets"])?;
    let principal_point_vector = optional_child_float_array_any(
        node,
        &[
            "vector-from-phy-cam-to-desired-principal-point-in-phy-cam-ref-frame",
            "vectorFromPhyCamToDesiredPrincipalPointInPhyCamRefFrame",
        ],
    )?;
    let camera_origin_vector = optional_child_float_array_any(
        node,
        &[
            "vector-from-mach-to-phy-cam-in-mach-ref-frame",
            "vectorFromMachToPhyCamInMachRefFrame",
        ],
    )?;
    let camera_z_unit_vector = optional_child_float_array_any(
        node,
        &[
            "unit-vector-phy-cam-Z-in-mach-ref-frame",
            "unitVectorPhyCamZInMachRefFrame",
        ],
    )?;
    Ok(CameraAdvancedCalibration {
        enabled: bool_attr_any(node, &["enabled"], false)?,
        overriding_old_transforms_and_distortion_correction_settings: bool_attr_any(
            node,
            &[
                "overriding-old-transforms-and-distortion-correction-settings",
                "overridingOldTransformsAndDistortionCorrectionSettings",
            ],
            false,
        )?,
        valid: bool_attr_any(node, &["valid"], false)?,
        data_available: bool_attr_any(node, &["data-available", "dataAvailable"], false)?,
        alpha_percent: int_attr_any(node, &["alpha-percent", "alphaPercent"], 100)?,
        raw_cropped_image_width: optional_u32_attr_any(
            node,
            &["raw-cropped-image-width", "rawCroppedImageWidth"],
        )?,
        raw_cropped_image_height: optional_u32_attr_any(
            node,
            &["raw-cropped-image-height", "rawCroppedImageHeight"],
        )?,
        camera_matrix,
        distortion_coefficients,
        rectification_matrix,
        calibrated_offsets,
        principal_point_vector,
        camera_origin_vector,
        camera_z_unit_vector,
    })
}

fn parse_capture_properties(
    entry: Element<'_, '_>,
) -> Result<HashMap<String, CameraCaptureProperty>> {
    const NAMES: [&str; 13] = [
        "back-light-compensation",
        "brightness",
        "contrast",
        "exposure",
        "focus",
        "gain",
        "gamma",
        "hue",
        "power-line-frequency",
        "saturation",
        "sharpness",
        "white-balance",
        "zoom",
    ];
    let camel = |name: &str| -> String {
        let mut out = String::new();
        let mut upper = false;
        for c in name.chars() {
            if c == '-' {
                upper = true;
            } else if upper {
                out.extend(c.to_uppercase());
                upper = false;
            } else {
                out.push(c);
            }
        }
        out
    };
    let mut properties = HashMap::new();
    for name in NAMES {
        let camel_name = camel(name);
        let Some(node) = entry.children().find(|node| {
            node.is_element() && (node.has_tag_name(name) || node.has_tag_name(camel_name.as_str()))
        }) else {
            continue;
        };
        let property = optional_attr(node, &["property"]);
        let value = optional_int_attr_any(node, &["value"])?;
        let auto = match attr_any(node, &["auto"]) {
            Some(raw) => Some(xml::boolean(raw).context("invalid camera property auto")?),
            None => None,
        };
        let parsed = CameraCaptureProperty {
            property,
            value,
            auto,
        };
        ensure!(
            parsed.property.is_some() || parsed.value.is_some() || parsed.auto.is_some(),
            "camera capture property {name:?} has no saved values"
        );
        properties.insert(name.to_owned(), parsed);
    }
    Ok(properties)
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

fn i64_attr_any(node: Element<'_, '_>, names: &[&str], fallback: i64) -> Result<i64> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn optional_int_attr_any(node: Element<'_, '_>, names: &[&str]) -> Result<Option<i32>> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(None);
    };
    raw.trim()
        .parse::<i32>()
        .map(Some)
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn parse_u32(raw: &str, name: &str) -> Result<u32> {
    raw.trim()
        .parse::<u32>()
        .with_context(|| format!("invalid {name} {raw:?}"))
}

fn optional_u32_attr_any(node: Element<'_, '_>, names: &[&str]) -> Result<Option<u32>> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(None);
    };
    let value = parse_u32(raw, names[0])?;
    Ok(Some(value))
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
    if let Some(value) = node
        .attribute("class")
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

fn child_string_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    Ok(child_value(parent, names)?.map(|value| value.trim().to_owned()))
}

/// Extract a nested `<vision-provider class="..."/>` or `<focus-provider>`.
fn child_class_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    Ok(node
        .attribute("class")
        .or_else(|| node.attribute("value"))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned))
}

fn optional_child_location(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<Location>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    parse_location_node(node)
        .map(Some)
        .with_context(|| format!("invalid {}", names[0]))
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

fn parse_float_array_node(node: Element<'_, '_>) -> Result<Vec<f64>> {
    let text = node.text().map(str::trim).unwrap_or("");
    let values = if text.is_empty() {
        Vec::new()
    } else {
        text.split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .map(|part| {
                let value = part
                    .parse::<f64>()
                    .with_context(|| format!("invalid float array value {part:?}"))?;
                ensure!(value.is_finite(), "non-finite float array value {part:?}");
                Ok(value)
            })
            .collect::<Result<Vec<_>>>()?
    };
    if let Some(raw_len) = node.attribute("length") {
        let declared = raw_len
            .trim()
            .parse::<usize>()
            .with_context(|| format!("invalid array length {raw_len:?}"))?;
        ensure!(
            declared == values.len(),
            "array length {declared} does not match {} values",
            values.len()
        );
    }
    Ok(values)
}

fn child_float_array_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Vec<f64>> {
    Ok(optional_child_float_array_any(parent, names)?.unwrap_or_default())
}

fn optional_child_float_array_any(
    parent: Element<'_, '_>,
    names: &[&str],
) -> Result<Option<Vec<f64>>> {
    match child_node(parent, names) {
        Some(node) => parse_float_array_node(node)
            .map(Some)
            .with_context(|| format!("invalid {}", names[0])),
        None => Ok(None),
    }
}
