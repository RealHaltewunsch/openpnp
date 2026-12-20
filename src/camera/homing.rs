//! Measure the configured visual homing fiducial in a calibrated camera frame.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{CameraCalibration, CameraFrame, length_mm};
use crate::{
    model::{CameraLooking, ReferenceCamera, ReferenceHead, VisualHomingMethod},
    vision::{Detection, DetectionStatus, VisionTask},
    xml,
};

pub struct VisualHome {
    head_id: String,
    camera_id: String,
    calibration: CameraCalibration,
    nominal_xy_mm: [f64; 2],
    object_z_mm: f64,
}

#[derive(Debug, Serialize)]
pub struct HomeMeasurement {
    pub head_id: String,
    pub camera_id: String,
    pub nominal_xy_mm: [f64; 2],
    pub measured_xy_mm: [f64; 2],
    /// Translation to apply to the existing machine XY coordinate frame.
    pub coordinate_shift_mm: [f64; 2],
}

impl VisualHome {
    pub fn load(machine_xml: &Path) -> Result<Self> {
        let (head_id, camera_id, nominal_xy_mm, object_z_mm, calibration) =
            xml::read(machine_xml, "openpnp-machine", |root| {
                let machine = xml::child(root, "machine").context("missing machine")?;
                let head_node = xml::elements(machine, "heads")
                    .next()
                    .context("missing default head")?;
                let head = ReferenceHead::parse_with_fallback_id(head_node, Some("head-0"))?;
                ensure!(
                    head.visual_homing_method == VisualHomingMethod::ResetToFiducialLocation,
                    "unsupported visual homing method {}",
                    head.visual_homing_method.as_str()
                );
                let camera_node = xml::elements(head_node, "cameras")
                    .next()
                    .context("missing default head camera")?;
                let camera = ReferenceCamera::parse(camera_node, Some(head.id.clone()))?;
                ensure!(
                    camera.looking == CameraLooking::Down,
                    "visual homing needs a downward-looking default camera"
                );
                let location = xml::child(head_node, "homing-fiducial-location")
                    .context("missing homing fiducial location")?;
                xml::required(location, "x")?;
                xml::required(location, "y")?;
                let nominal = head.homing_fiducial_location.to_pose()?;
                let object_z_mm = camera.default_z.map(length_mm).transpose()?.unwrap_or(0.0);
                let calibration = CameraCalibration::from_model(machine, &camera)?;
                Ok((
                    head.id,
                    camera.id.clone(),
                    [nominal.x_mm, nominal.y_mm],
                    object_z_mm,
                    calibration,
                ))
            })?;
        Ok(Self {
            head_id,
            camera_id,
            calibration,
            nominal_xy_mm,
            object_z_mm,
        })
    }

    pub fn camera_id(&self) -> &str {
        &self.camera_id
    }

    #[cfg(feature = "controller")]
    pub(crate) fn nominal_xy_mm(&self) -> [f64; 2] {
        self.nominal_xy_mm
    }

    /// The exposure must use this head's prepared camera profile. Supply the
    /// actual XY of its image center and, when required, its physical Z.
    pub fn measure(
        &self,
        detection: &Detection,
        camera_xy_mm: [f64; 2],
        physical_camera_z_mm: Option<f64>,
    ) -> Result<HomeMeasurement> {
        ensure!(
            detection.task == VisionTask::Homing && detection.status == DetectionStatus::Detected,
            "visual homing requires a detected homing fiducial"
        );
        let frame = self.calibration.frame(
            detection.image_size_px(),
            Some(self.object_z_mm),
            physical_camera_z_mm,
        )?;
        let center = detection
            .center_px
            .context("homing detection is missing its center")?;
        self.measure_center(frame, camera_xy_mm, center)
    }

    fn measure_center(
        &self,
        frame: CameraFrame,
        [camera_x, camera_y]: [f64; 2],
        center: [f64; 2],
    ) -> Result<HomeMeasurement> {
        ensure!(
            center
                .into_iter()
                .zip(frame.image_size_px)
                .all(|(pixel, size)| (0.0..f64::from(size)).contains(&pixel)),
            "homing detection is outside the image"
        );
        let [dx, dy] = frame.pixel_offset_mm(center);
        let measured_xy_mm = [camera_x + dx, camera_y + dy];
        let coordinate_shift_mm = [
            self.nominal_xy_mm[0] - measured_xy_mm[0],
            self.nominal_xy_mm[1] - measured_xy_mm[1],
        ];
        ensure!(
            measured_xy_mm
                .into_iter()
                .chain(coordinate_shift_mm)
                .all(f64::is_finite),
            "non-finite homing result"
        );
        Ok(HomeMeasurement {
            head_id: self.head_id.clone(),
            camera_id: self.camera_id.clone(),
            nominal_xy_mm: self.nominal_xy_mm,
            measured_xy_mm,
            coordinate_shift_mm,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_home_selects_default_down_camera_and_translates_in_machine_xy() {
        let home = VisualHome::load(Path::new(
            "src/test/resources/config/SampleJobTest/machine.xml",
        ))
        .unwrap();
        assert_eq!(home.camera_id(), "C1");
        let frame = CameraFrame::new([640, 480], [0.01, 0.02]).unwrap();
        let measurement = home
            .measure_center(frame, [5.0, 6.0], [330.0, 230.0])
            .unwrap();
        assert_eq!(measurement.nominal_xy_mm, [5.736, 6.112]);
        assert_eq!(measurement.measured_xy_mm, [5.1, 6.2]);
        assert!((measurement.coordinate_shift_mm[0] - 0.636).abs() < 1e-12);
        assert!((measurement.coordinate_shift_mm[1] + 0.088).abs() < 1e-12);
        assert!(
            home.measure_center(frame, [5.0, 6.0], [640.0, 0.0])
                .is_err()
        );
    }
}
