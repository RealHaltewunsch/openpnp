use std::{path::Path, thread, time::Duration};

use anyhow::{Context, Result, ensure};

use crate::{
    camera::CameraCalibration,
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::{ConnectedController, ControllerQuery},
    gcode::GcodeConfiguration,
    geometry::Pose,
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
        let (id, offsets, settle, light) = xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let head = xml::elements(machine, "heads")
                .next()
                .context("missing default head")?;
            let camera = xml::elements(head, "cameras")
                .next()
                .context("missing default head camera")?;
            ensure!(
                camera.attribute("looking").unwrap_or("Down") == "Down",
                "strip vision requires a downward-looking head camera"
            );
            for axis in ["axis-X-id", "axis-Y-id"] {
                let id = xml::required(camera, axis)?;
                let letter = if axis == "axis-X-id" { "X" } else { "Y" };
                let controller_axis = super::actuator::unique(machine, "axes", "id", id)?;
                ensure!(
                    controller_axis.attribute("class")
                        == Some("org.openpnp.machine.reference.axis.ReferenceControllerAxis")
                        && controller_axis.attribute("driver-id") == Some(driver_id)
                        && controller_axis.attribute("letter") == Some(letter)
                        && xml::bool_attr(controller_axis, "soft-limit-low-enabled", false)?
                        && xml::bool_attr(controller_axis, "soft-limit-high-enabled", false)?,
                    "strip camera requires direct {letter} with controller soft limits on {driver_id}"
                );
                for nozzle in xml::elements(head, "nozzles") {
                    ensure!(
                        nozzle.attribute(axis) == Some(id),
                        "strip camera and nozzles must share {letter}"
                    );
                }
            }
            let mut offsets = crate::camera::saved_camera_offsets(camera)?;
            if let Some(id) = camera.attribute("axis-Z-id").filter(|id| !id.is_empty()) {
                let axis = super::actuator::unique(machine, "axes", "id", id)?;
                ensure!(
                    axis.attribute("class")
                        == Some("org.openpnp.machine.reference.axis.ReferenceVirtualAxis"),
                    "strip camera requires fixed physical Z"
                );
                offsets.z_mm += xml::length_mm(axis, "home-coordinate")?;
                ensure!(offsets.z_mm.is_finite(), "invalid fixed strip camera Z");
            }
            let fixed_ms = camera
                .attribute("settle-time-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .context("invalid strip camera settle time")?;
            let settle_ms = if matches!(camera.attribute("settle-method"), None | Some("FixedTime"))
            {
                fixed_ms
            } else {
                // Capture one fresh frame after the entire configured adaptive-settle window.
                let timeout = camera
                    .attribute("settle-timeout-ms")
                    .unwrap_or("500")
                    .parse::<u64>()
                    .context("invalid strip camera settle timeout")?;
                fixed_ms.max(timeout)
            };
            Ok((
                xml::required(camera, "id")?.to_owned(),
                offsets,
                Duration::from_millis(settle_ms),
                CameraLight::load(machine, camera, driver_id, &gcode)?,
            ))
        })?;
        let calibration = CameraCalibration::load(machine_xml, &id)?;
        calibration.scale_mm_per_px(None, Some(offsets.z_mm))?;
        Ok(Self {
            device: device.to_owned(),
            driver_id: driver_id.to_owned(),
            offsets,
            settle,
            light,
            calibration,
            transform: CameraImageTransform::load(machine_xml, &id)?,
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
