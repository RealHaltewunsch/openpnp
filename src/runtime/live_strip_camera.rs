use std::{path::Path, thread, time::Duration};

use anyhow::{Context, Result, ensure};

use crate::{
    camera::{CameraCalibration, length_mm},
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::{ConnectedController, ControllerQuery},
    gcode::GcodeConfiguration,
    geometry::Pose,
    model::{
        AxisKind, CameraLooking, CameraSettleMethod, ReferenceAxis, ReferenceCamera, ReferenceHead,
        ReferenceNozzle,
    },
    motion::Kinematics,
    xml,
};

use super::{
    actuator::CameraLight,
    strip_vision::{StripObservation, StripVision},
};

pub(super) struct LiveStripCamera {
    device: String,
    driver_id: String,
    offsets: Pose,
    settle: Duration,
    light: CameraLight,
    calibration: CameraCalibration,
    transform: CameraImageTransform,
    kinematics: Kinematics,
}

impl LiveStripCamera {
    pub(super) fn load(machine_xml: &Path, driver_id: &str, device: &str) -> Result<Self> {
        ensure!(
            !device.trim().is_empty(),
            "strip vision needs a camera device"
        );
        ControllerQuery::load(machine_xml, driver_id)?.validate_live_start()?;
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (offsets, settle, light, calibration, transform) = xml::read(
            machine_xml,
            "openpnp-machine",
            |root| {
                let machine = xml::child(root, "machine").context("missing machine")?;
                let head = xml::elements(machine, "heads")
                    .next()
                    .context("missing default head")?;
                let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
                let camera_node = xml::elements(head, "cameras")
                    .next()
                    .context("missing default head camera")?;
                let model = ReferenceCamera::parse(camera_node, Some(head_model.id.clone()))?;
                ensure!(
                    model.looking == CameraLooking::Down,
                    "strip vision requires a downward-looking head camera"
                );
                for (key, letter, axis_id) in [
                    ("axis-X-id", "X", model.axis_x_id.as_deref()),
                    ("axis-Y-id", "Y", model.axis_y_id.as_deref()),
                ] {
                    let id = axis_id.with_context(|| format!("<camera> requires {key}"))?;
                    let controller_axis = super::actuator::unique(machine, "axes", "id", id)?;
                    let axis = ReferenceAxis::parse(controller_axis)?;
                    ensure!(
                        axis.kind == AxisKind::Controller
                            && axis.driver_id.as_deref() == Some(driver_id)
                            && axis.letter.as_deref() == Some(letter)
                            && axis.soft_limit_low_enabled
                            && axis.soft_limit_high_enabled,
                        "strip camera requires direct {letter} with controller soft limits on {driver_id}"
                    );
                    for nozzle in xml::elements(head, "nozzles") {
                        let nozzle =
                            ReferenceNozzle::parse_for_head(nozzle, Some(head_model.id.clone()))?;
                        let shared = if letter == "X" {
                            nozzle.axis_x_id.as_deref()
                        } else {
                            nozzle.axis_y_id.as_deref()
                        };
                        ensure!(
                            shared == Some(id),
                            "strip camera and nozzles must share {letter}"
                        );
                    }
                }
                let mut offsets = crate::camera::saved_camera_offsets_from_model(&model)?;
                if let Some(id) = model.axis_z_id.as_deref() {
                    let axis_node = super::actuator::unique(machine, "axes", "id", id)?;
                    let axis = ReferenceAxis::parse(axis_node)?;
                    ensure!(
                        axis.kind == AxisKind::Virtual,
                        "strip camera requires fixed physical Z"
                    );
                    offsets.z_mm += length_mm(axis.home_coordinate)?;
                    ensure!(offsets.z_mm.is_finite(), "invalid fixed strip camera Z");
                }
                let fixed = u64::try_from(model.settle_time_ms)
                    .context("invalid strip camera settle time")?;
                let timeout = u64::try_from(model.settle_timeout_ms)
                    .context("invalid strip camera settle timeout")?;
                // Capture one fresh frame after the entire configured adaptive-settle window.
                let settle_ms = match model.settle_method {
                    None | Some(CameraSettleMethod::FixedTime) => fixed,
                    Some(_) => fixed.max(timeout),
                };
                let calibration = CameraCalibration::from_model(machine, &model)?;
                calibration.scale_mm_per_px(None, Some(offsets.z_mm))?;
                let transform = CameraImageTransform::from_model(&model)?;
                Ok((
                    offsets,
                    Duration::from_millis(settle_ms),
                    CameraLight::from_model(machine, &model, driver_id, &gcode)?,
                    calibration,
                    transform,
                ))
            },
        )?;
        Ok(Self {
            device: device.to_owned(),
            driver_id: driver_id.to_owned(),
            offsets,
            settle,
            light,
            calibration,
            transform,
            kinematics: Kinematics::load(machine_xml)?,
        })
    }

    pub(super) fn target_raw_xy(&self, observation: StripObservation) -> [f64; 2] {
        [
            observation.expected.x_mm - self.offsets.x_mm,
            observation.expected.y_mm - self.offsets.y_mm,
        ]
    }

    pub(super) fn verify_clearance(
        &self,
        controller: &mut ConnectedController,
        target: [f64; 2],
    ) -> Result<()> {
        let report = controller.read_position()?;
        self.kinematics
            .checked_xy_at_safe_z(&self.driver_id, &report, target[0], target[1])?;
        Ok(())
    }

    pub(super) fn capture_at(
        &self,
        controller: &mut ConnectedController,
        vision: &StripVision,
        observation: StripObservation,
        expected_raw_xy: [f64; 2],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Pose> {
        ensure!(
            !cancelled(),
            "cancelled before confirming strip camera pose"
        );
        let report = controller.read_position()?;
        let (_, target) = self.kinematics.checked_xy_at_safe_z(
            &self.driver_id,
            &report,
            expected_raw_xy[0],
            expected_raw_xy[1],
        )?;
        let mut pose = observation.expected;
        pose.z_mm = self.offsets.z_mm;
        for axis in target {
            let actual = report
                .axes
                .iter()
                .find(|value| value.axis_id == axis.id)
                .context("controller omitted a strip camera axis")?
                .coordinate;
            let residual = actual - axis.coordinate;
            ensure!(
                residual.abs() <= 0.02,
                "axis {} reported {}, expected {} at strip camera capture",
                axis.id,
                actual,
                axis.coordinate
            );
            match axis.letter.as_deref() {
                Some("X") => pose.x_mm += residual,
                Some("Y") => pose.y_mm += residual,
                _ => anyhow::bail!("unexpected strip camera axis"),
            }
        }
        ensure!(!cancelled(), "cancelled before strip camera illumination");
        let frame = self.light.capture(controller, || {
            let start = std::time::Instant::now();
            while let Some(remaining) = self.settle.checked_sub(start.elapsed()) {
                ensure!(!cancelled(), "cancelled while settling strip camera");
                thread::sleep(remaining.min(Duration::from_millis(25)));
            }
            ensure!(!cancelled(), "cancelled before strip image capture");
            capture_rgb(&self.device, &self.transform)
        })?;
        ensure!(!cancelled(), "cancelled during strip image capture");
        vision.measure_hole(observation, &frame, &self.calibration, pose)
    }
}
