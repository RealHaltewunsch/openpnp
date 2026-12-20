use super::actuator::CameraLight;
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    camera::{CameraCalibration, CameraFrame},
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::ConnectedController,
    gcode::GcodeConfiguration,
    geometry::Pose,
    model::{CameraSettleMethod, ReferenceCamera},
    vision::{Detection, VisionClient, VisionHints, VisionTask},
    xml,
};

use super::actuator::unique;

const REFERENCE_BOTTOM_VISION: &str = "org.openpnp.machine.reference.vision.ReferenceBottomVision";

pub(super) struct LiveBottomCamera {
    device: String,
    pose: Pose,
    settle: Duration,
    light: CameraLight,
    calibration: CameraCalibration,
    transform: CameraImageTransform,
    client: VisionClient,
}

impl LiveBottomCamera {
    pub(super) fn enabled(machine_xml: &Path) -> Result<bool> {
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let mut active = false;
            for alignment in xml::elements(machine, "part-alignments") {
                if xml::bool_attr(alignment, "enabled", false)? {
                    ensure!(
                        alignment.attribute("class") == Some(REFERENCE_BOTTOM_VISION),
                        "unsupported enabled part alignment engine"
                    );
                    ensure!(!active, "multiple enabled bottom vision engines");
                    active = true;
                }
            }
            Ok(active)
        })
    }

    pub(super) fn load(
        machine_xml: &Path,
        driver_id: &str,
        device: &str,
        vision_port: u16,
    ) -> Result<Self> {
        ensure!(
            !device.trim().is_empty(),
            "bottom vision requires a camera device"
        );
        ensure!(
            Self::enabled(machine_xml)?,
            "bottom vision is disabled in machine.xml"
        );
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (pose, settle, light, calibration, transform) =
            xml::read(machine_xml, "openpnp-machine", |root| {
                let machine = xml::child(root, "machine").context("missing machine")?;
                let mut candidates = xml::elements(machine, "cameras")
                    .map(|camera| Ok((camera, ReferenceCamera::parse(camera, None)?)))
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .filter(|(_, model)| model.looks_up());
                let (camera_node, model) = candidates
                    .next()
                    .context("missing fixed upward-looking bottom camera")?;
                ensure!(
                    candidates.next().is_none(),
                    "multiple fixed upward-looking cameras"
                );
                let class = model
                    .class_name
                    .as_deref()
                    .context("<camera> requires class")?;
                ensure!(
                    !class
                        .rsplit('.')
                        .next()
                        .unwrap_or_default()
                        .starts_with("Simulated"),
                    "live bottom vision requires a physical upward-looking camera"
                );
                ensure!(
                    model.axis_x_id.is_none()
                        && model.axis_y_id.is_none()
                        && model.axis_z_id.is_none()
                        && model.axis_rotation_id.is_none(),
                    "bottom camera must have a fixed machine pose"
                );
                let offsets = xml::child(camera_node, "head-offsets")
                    .context("bottom camera needs saved head offsets")?;
                for axis in ["x", "y", "z"] {
                    xml::required(offsets, axis)?;
                }
                let pose = crate::camera::saved_camera_offsets_from_model(&model)?;
                let fixed = u64::try_from(model.settle_time_ms)
                    .context("invalid bottom camera settle time")?;
                let timeout = u64::try_from(model.settle_timeout_ms)
                    .context("invalid bottom camera settle timeout")?;
                let settle_ms = match model.settle_method {
                    None | Some(CameraSettleMethod::FixedTime) => fixed,
                    Some(_) => fixed.max(timeout),
                };
                let calibration = CameraCalibration::from_model(machine, &model)?;
                calibration.scale_mm_per_px(Some(pose.z_mm), Some(pose.z_mm))?;
                let transform = CameraImageTransform::from_model(&model)?;
                Ok((
                    pose,
                    Duration::from_millis(settle_ms),
                    CameraLight::load(machine, camera_node, driver_id, &gcode)?,
                    calibration,
                    transform,
                ))
            })?;
        Ok(Self {
            device: device.to_owned(),
            pose,
            settle,
            light,
            calibration,
            transform,
            client: VisionClient::new(vision_port, Duration::from_secs(10))?,
        })
    }

    pub(super) fn check_service(&self) -> Result<()> {
        let health = self
            .client
            .health()
            .context("checking bottom vision service before the live job")?;
        ensure!(
            health["manifest_error"].is_null()
                && health["encoder_session_id"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
                && health["heads"]["bottom-vision"]["status"] == "ok",
            "bottom vision service is not ready (encoder={}, bottom-vision={}, manifest error={})",
            health["encoder_session_id"],
            health["heads"]["bottom-vision"]["status"],
            health["manifest_error"]
        );
        Ok(())
    }

    pub(super) fn camera_pose(&self) -> Pose {
        self.pose
    }

    pub(super) fn nozzle_pose(&self, part_height_mm: f64, rotation_deg: f64) -> Result<Pose> {
        let z_mm = self.pose.z_mm + part_height_mm;
        ensure!(
            part_height_mm.is_finite()
                && part_height_mm > 0.0
                && z_mm.is_finite()
                && rotation_deg.is_finite(),
            "bottom vision requires calibrated positive part height and finite inspection pose"
        );
        Ok(Pose {
            z_mm,
            rotation_deg,
            ..self.pose
        })
    }

    /// The caller verifies the inspection pose and the controller motion barrier.
    /// Capture once and retry the vision inference up to `max_vision_retries`
    /// times, matching Java's `ReferencePnpJobProcessor.align()` retry loop.
    pub(super) fn capture_with_retries(
        &self,
        controller: &mut ConnectedController,
        part_height_mm: f64,
        cancelled: &impl Fn() -> bool,
        max_vision_retries: i32,
    ) -> Result<(CameraFrame, Detection)> {
        self.nozzle_pose(part_height_mm, 0.0)?;
        ensure!(!cancelled(), "cancelled before bottom camera illumination");
        let image = self.light.capture(controller, || {
            let start = Instant::now();
            while let Some(remaining) = self.settle.checked_sub(start.elapsed()) {
                ensure!(!cancelled(), "cancelled while settling bottom camera");
                thread::sleep(remaining.min(Duration::from_millis(20)));
            }
            ensure!(!cancelled(), "cancelled before capturing bottom camera");
            capture_rgb(&self.device, &self.transform)
        })?;
        let detection = infer_with_retries(max_vision_retries, cancelled, || {
            self.client
                .infer_rgb(VisionTask::BottomVision, &image, &VisionHints::default())
        })?;
        ensure!(!cancelled(), "cancelled during bottom vision inference");
        // The underside of the held part lies at the camera's calibrated focal Z.
        let frame = self.calibration.frame(
            [image.width(), image.height()],
            Some(self.pose.z_mm),
            Some(self.pose.z_mm),
        )?;
        Ok((frame, detection))
    }
}

/// Repeat a vision inference attempt at most `max(1, max_vision_retries)`
/// times, returning the last inference error if every attempt fails.
fn infer_with_retries<T>(
    max_vision_retries: i32,
    cancelled: &impl Fn() -> bool,
    mut attempt: impl FnMut() -> Result<T>,
) -> Result<T> {
    let attempts = max_vision_retries.max(1) as usize;
    let mut last_error = None;
    for _ in 0..attempts {
        ensure!(!cancelled(), "cancelled before bottom vision inference");
        match attempt() {
            Ok(value) => return Ok(value),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.expect("at least one bottom vision attempt"))
}

#[cfg(test)]
pub(super) fn max_pick_tolerance(machine_xml: &Path, nozzle_id: &str) -> Result<f64> {
    xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let nozzle = unique(head, "nozzles", "id", nozzle_id)?;
        let tip_id = xml::required(nozzle, "current-nozzle-tip-id")?.to_owned();
        max_pick_tolerance_for_tip_inner(machine, nozzle_id, &tip_id)
    })
}

pub(super) fn max_pick_tolerance_for_tip(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
) -> Result<f64> {
    xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        max_pick_tolerance_for_tip_inner(machine, nozzle_id, tip_id)
    })
}

fn max_pick_tolerance_for_tip_inner(
    machine: xml::Element<'_, '_>,
    nozzle_id: &str,
    tip_id: &str,
) -> Result<f64> {
    let tip = unique(machine, "nozzle-tips", "id", tip_id)?;
    let tolerance = xml::length_mm_or(tip, "max-pick-tolerance", 1.0)?;
    ensure!(
        tolerance.is_finite() && tolerance >= 0.0,
        "invalid max-pick-tolerance for nozzle {nozzle_id} tip {tip_id}"
    );
    Ok(tolerance)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const SAVED_MACHINE: &str = include_str!("../test/resources/config/SampleJobTest/machine.xml");

    #[test]
    fn loads_fixed_camera_and_derives_held_part_focal_pose_offline() {
        let config = tempfile::tempdir().unwrap();
        let file = config.path().join("machine.xml");
        fs::write(
            &file,
            SAVED_MACHINE.replace("SimulatedUpCamera", "OpenPnpCaptureCamera").replace(
                "</driver>",
                r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="ACT16584ca976098384"><text>{True:M150 S0 P96 R255 U255 B255}{False:M150 S0 P0}</text></command></driver>"#,
            ),
        )
        .unwrap();
        assert!(LiveBottomCamera::enabled(&file).unwrap());
        assert!(LiveBottomCamera::load(&file, "D", "", 8765).is_err());
        let camera =
            LiveBottomCamera::load(&file, "DRV165852d288e966d4", "explicit-device", 8765).unwrap();
        assert_eq!(camera.settle, Duration::from_millis(500));
        assert_eq!(camera.camera_pose().x_mm, 118.799);
        assert_eq!(camera.nozzle_pose(2.0, -37.5).unwrap().z_mm, -8.0);
        assert_eq!(camera.nozzle_pose(2.0, -37.5).unwrap().rotation_deg, -37.5);
        assert!(camera.nozzle_pose(0.0, 0.0).is_err());
        assert_eq!(max_pick_tolerance(&file, "N1").unwrap(), 1.0);
    }

    #[test]
    fn refuses_simulated_or_unsupported_active_configuration() {
        let config = tempfile::tempdir().unwrap();
        let file = config.path().join("machine.xml");
        fs::write(&file, SAVED_MACHINE).unwrap();
        assert!(LiveBottomCamera::load(&file, "D", "explicit-device", 8765).is_err());
        fs::write(
            &file,
            SAVED_MACHINE.replace("ReferenceBottomVision", "OtherAlignmentEngine"),
        )
        .unwrap();
        assert!(LiveBottomCamera::enabled(&file).is_err());
        fs::write(
            &file,
            SAVED_MACHINE.replace(
                r#"enabled="true" pre-rotate"#,
                r#"enabled="false" pre-rotate"#,
            ),
        )
        .unwrap();
        assert!(!LiveBottomCamera::enabled(&file).unwrap());
    }

    #[test]
    fn retries_bottom_vision_inference_and_returns_the_last_error() {
        let mut calls = 0;
        let value = infer_with_retries(3, &|| false, || {
            calls += 1;
            if calls < 3 {
                anyhow::bail!("temporary inference failure {calls}");
            }
            Ok(7)
        })
        .unwrap();
        assert_eq!(value, 7);
        assert_eq!(calls, 3);

        let mut calls = 0;
        let error = infer_with_retries::<()>(2, &|| false, || {
            calls += 1;
            anyhow::bail!("inference failure {calls}")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "inference failure 2");
        assert_eq!(calls, 2);

        // Zero or negative retry settings still attempt once like Java's
        // Math.max(1, maxVisionRetries).
        for retries in [0, -3] {
            let mut calls = 0;
            let value = infer_with_retries(retries, &|| false, || {
                calls += 1;
                Ok(1)
            })
            .unwrap();
            assert_eq!(value, 1);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn stops_bottom_vision_retries_when_cancelled() {
        let cancelled = std::cell::Cell::new(false);
        let mut calls = 0;
        let error = infer_with_retries::<()>(3, &|| cancelled.get(), || {
            calls += 1;
            cancelled.set(true);
            anyhow::bail!("first attempt failed")
        })
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "cancelled before bottom vision inference"
        );
        assert_eq!(calls, 1);
    }
}
