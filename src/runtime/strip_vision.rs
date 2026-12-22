//! Vision correction between strip feeder geometry and a calibrated, transformed camera frame.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use image::RgbImage;

use crate::{
    camera::{CameraCalibration, CameraFrame},
    feeder::{Feeder, Strip},
    geometry::Pose,
    tape_vision::{TapeSearch, detect_row},
    xml,
};

use super::actuator::unique;

const SPROCKET_PITCH_MM: f64 = 4.0;
const SPROCKET_DIAMETER_MM: f64 = 1.5;
const VISION_MATCH_MM: f64 = 1.7;

pub struct StripVision {
    nominal: Strip,
    extrapolation_mm: f64,
    parallax_half_mm: [f64; 2],
    pending_parallax: Option<(StripObservation, Pose)>,
    reference: Option<Pose>,
    last_observation: Option<Pose>,
    last_observed_pocket: Option<u64>,
}

/// A camera observation for the selected pocket or for the start of its strip.
#[derive(Clone, Copy, Debug)]
pub struct StripObservation {
    pocket: u64,
    is_reference: bool,
    pub expected: Pose,
    viewpoint_offset_mm: [f64; 2],
    viewpoint_second: bool,
}

impl StripObservation {
    /// Camera position required for this observation. Parallax measures the
    /// same hole from two viewpoints half a parallax diameter apart.
    pub fn viewpoint(&self) -> Pose {
        Pose {
            x_mm: self.expected.x_mm + self.viewpoint_offset_mm[0],
            y_mm: self.expected.y_mm + self.viewpoint_offset_mm[1],
            ..self.expected
        }
    }
}

impl StripVision {
    /// Set up a fresh vision state from a saved ReferenceStripFeeder.
    pub fn load(machine_xml: &Path, feeder_id: &str) -> Result<Self> {
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let feeder = unique(machine, "feeders", "id", feeder_id)?;
            let nominal = Feeder::parse(feeder, feeder_id)?
                .strip()
                .cloned()
                .ok_or_else(|| {
                    anyhow::anyhow!("feeder {feeder_id} is not a ReferenceStripFeeder")
                })?;
            ensure!(
                nominal.class_name.as_deref()
                    == Some("org.openpnp.machine.reference.feeder.ReferenceStripFeeder"),
                "feeder {feeder_id} is not a ReferenceStripFeeder"
            );
            ensure!(
                nominal.vision_enabled,
                "feeder {feeder_id} has vision disabled"
            );
            ensure!(
                nominal.parallax_diameter_mm.is_finite() && nominal.parallax_diameter_mm >= 0.0,
                "strip parallax diameter is invalid"
            );
            let radius = nominal.parallax_diameter_mm * 0.5;
            let angle = nominal.parallax_angle_deg.to_radians();
            let parallax_half_mm = [radius * angle.cos(), radius * angle.sin()];
            ensure!(
                nominal.has_reference_hole,
                "missing reference-hole-location"
            );
            ensure!(
                nominal.has_reference_hole_z,
                "strip vision needs the saved reference hole Z"
            );
            ensure!(
                nominal.extrapolation_mm >= 0.0,
                "strip extrapolation must be nonnegative"
            );
            let extrapolation_mm = nominal.extrapolation_mm;
            Ok(Self {
                nominal,
                extrapolation_mm,
                parallax_half_mm,
                pending_parallax: None,
                reference: None,
                last_observation: None,
                last_observed_pocket: None,
            })
        })
    }

    /// On a resumed strip, locate pocket one before locating the requested pocket.
    /// Call again after each recorded observation until the pocket is calibrated.
    pub fn next_observation(&self, pocket: u64) -> Result<Option<StripObservation>> {
        ensure!(pocket > 0, "strip pockets are numbered from one");
        if let Some((mut base, _)) = self.pending_parallax {
            ensure!(
                base.pocket == pocket,
                "strip parallax observation belongs to pocket {}",
                base.pocket
            );
            base.viewpoint_offset_mm = [-self.parallax_half_mm[0], -self.parallax_half_mm[1]];
            base.viewpoint_second = true;
            return Ok(Some(base));
        }
        let base = if self.reference.is_none() {
            StripObservation {
                pocket,
                is_reference: true,
                expected: self.nominal.reference,
                viewpoint_offset_mm: self.parallax_half_mm,
                viewpoint_second: false,
            }
        } else {
            if self.last_observed_pocket == Some(pocket) {
                return Ok(None);
            }
            let (reference, last) = self.ideal_holes();
            let delta = xy_delta(reference, last);
            let span = delta[0].hypot(delta[1]);
            let offset = if self.nominal.part_pitch < SPROCKET_PITCH_MM {
                SPROCKET_PITCH_MM * ((pocket - 1) / 2) as f64
            } else {
                self.nominal.part_pitch * (pocket - 1) as f64
            };
            let expected = Pose {
                x_mm: reference.x_mm + offset * delta[0] / span,
                y_mm: reference.y_mm + offset * delta[1] / span,
                ..reference
            };
            ensure!(
                expected.x_mm.is_finite() && expected.y_mm.is_finite(),
                "invalid strip search position"
            );
            let previous = self
                .last_observation
                .context("strip reference has no observation")?;
            let distance = xy_distance(previous, expected);
            let extrapolation = (self.extrapolation_mm * 1.01).min(span * 0.7);
            let needed = distance >= SPROCKET_PITCH_MM / 2.0 && distance >= extrapolation;
            if !needed {
                return Ok(None);
            }
            StripObservation {
                pocket,
                is_reference: false,
                expected,
                viewpoint_offset_mm: self.parallax_half_mm,
                viewpoint_second: false,
            }
        };
        Ok(Some(base))
    }

    /// Associate the closest correctly oriented sprocket hole with the expected hole.
    /// The frame is already corrected by the camera's saved image transform.
    pub fn measure_hole(
        &self,
        observation: StripObservation,
        image: &RgbImage,
        calibration: &CameraCalibration,
        camera_pose: Pose,
    ) -> Result<Pose> {
        let frame = calibration.frame(
            [image.width(), image.height()],
            Some(self.nominal.reference.z_mm),
            Some(camera_pose.z_mm),
        )?;
        let expected_px = frame.pixel_at_offset(xy_delta(camera_pose, observation.expected));
        let row = detect_row(
            image,
            TapeSearch {
                mm_per_pixel: frame.scale_mm_per_px,
                diameter_mm: SPROCKET_DIAMETER_MM,
                pitch_mm: SPROCKET_PITCH_MM,
                expected_px: Some(expected_px),
                lateral_distance_mm: 0.0,
                lateral_tolerance_mm: VISION_MATCH_MM,
                allow_center_on_row: true,
            },
        )?
        .context("no sprocket row near expected strip hole")?;
        let (reference, last) = self.ideal_holes();
        let [dx, dy] = xy_delta(reference, last);
        let [row_x, row_y_down] = row.step_mm;
        ensure!(
            (dx * row_x - dy * row_y_down).abs() >= 0.98 * dx.hypot(dy) * row.pitch_mm(),
            "sprocket row orientation does not match the saved strip"
        );
        Self::nearest_hole(&frame, camera_pose, observation.expected, row.holes_mm)
    }

    fn nearest_hole(
        frame: &CameraFrame,
        camera_pose: Pose,
        expected: Pose,
        holes_mm: Vec<[f64; 2]>,
    ) -> Result<Pose> {
        let [sx, sy] = frame.scale_mm_per_px;
        holes_mm
            .into_iter()
            .map(|[x, y]| {
                let [dx, dy] = frame.pixel_offset_mm([x / sx, y / sy]);
                Pose {
                    x_mm: camera_pose.x_mm + dx,
                    y_mm: camera_pose.y_mm + dy,
                    ..expected
                }
            })
            .filter_map(|hole| {
                let distance = xy_distance(hole, expected);
                (distance < VISION_MATCH_MM).then_some((hole, distance))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(hole, _)| hole)
            .context("no matching sprocket hole within 1.7 mm")
    }

    /// Apply a measured hole only to the current pending observation.
    pub fn record_hole(&mut self, observation: StripObservation, measured: Pose) -> Result<()> {
        let current = self
            .next_observation(observation.pocket)?
            .context("strip needs no further observation for this pocket")?;
        ensure!(
            observation.is_reference == current.is_reference
                && observation.expected == current.expected
                && observation.viewpoint_second == current.viewpoint_second,
            "stale strip observation"
        );
        ensure!(
            xy_distance(current.expected, measured)
                <= 2.0
                    + self.parallax_half_mm[0]
                        .hypot(self.parallax_half_mm[1])
                        .min(2.0),
            "measured sprocket hole is more than 2 mm from the expected hole"
        );
        let measured = Pose {
            x_mm: measured.x_mm,
            y_mm: measured.y_mm,
            ..current.expected
        };
        let final_measured = if observation.viewpoint_second {
            let (_, first) = self
                .pending_parallax
                .take()
                .context("strip parallax second viewpoint has no first measurement")?;
            Pose {
                x_mm: (first.x_mm + measured.x_mm) * 0.5,
                y_mm: (first.y_mm + measured.y_mm) * 0.5,
                ..current.expected
            }
        } else if self.parallax_half_mm[0] != 0.0 || self.parallax_half_mm[1] != 0.0 {
            self.pending_parallax = Some((current, measured));
            return Ok(());
        } else {
            measured
        };
        if current.is_reference {
            self.reference = Some(final_measured);
        } else {
            self.last_observed_pocket = Some(current.pocket);
        }
        self.last_observation = Some(final_measured);
        Ok(())
    }

    pub fn pick_pose(&self, pocket: u64) -> Result<Pose> {
        ensure!(
            self.next_observation(pocket)?.is_none(),
            "strip pocket needs another camera observation"
        );
        let (reference, last) = self.ideal_holes();
        Ok(self.nominal.with_holes(reference, last)?.pose(pocket))
    }

    fn ideal_holes(&self) -> (Pose, Pose) {
        let reference = self.reference.unwrap_or(self.nominal.reference);
        let [dx, dy] = xy_delta(self.nominal.reference, self.nominal.last);
        let translated_last = Pose {
            x_mm: reference.x_mm + dx,
            y_mm: reference.y_mm + dy,
            ..self.nominal.last
        };
        let last = self
            .last_observation
            .filter(|&hole| xy_distance(reference, hole) > dx.hypot(dy) * 0.9)
            .unwrap_or(translated_last);
        (reference, last)
    }
}

fn xy_delta(from: Pose, to: Pose) -> [f64; 2] {
    [to.x_mm - from.x_mm, to.y_mm - from.y_mm]
}

fn xy_distance(from: Pose, to: Pose) -> f64 {
    let [x, y] = xy_delta(from, to);
    x.hypot(y)
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    const MACHINE: &str = r#"<openpnp-machine><machine>
      <heads><head><cameras><camera id="C">
        <units-per-pixel units="Millimeters" x="0.05" y="0.0625"/>
      </camera></cameras></head></heads>
      <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F" standard-eia-481="true">
        <reference-hole-location units="Millimeters" x="1" y="2" z="-5"/>
        <last-hole-location units="Millimeters" x="1" y="-6" z="-5"/>
        <part-pitch units="Millimeters" value="2"/>
      </feeder></feeders>
    </machine></openpnp-machine>"#;

    fn fixture() -> (tempfile::TempDir, StripVision) {
        let directory = tempfile::tempdir().unwrap();
        let machine = directory.path().join("machine.xml");
        std::fs::write(&machine, MACHINE).unwrap();
        let vision = StripVision::load(&machine, "F").unwrap();
        (directory, vision)
    }

    #[test]
    fn resumed_strip_uses_measured_reference_and_long_baseline() {
        let (_directory, mut vision) = fixture();
        let reference = vision.next_observation(7).unwrap().unwrap();
        assert_eq!(
            (reference.expected.x_mm, reference.expected.y_mm),
            (1.0, 2.0)
        );
        vision
            .record_hole(
                reference,
                Pose {
                    x_mm: 1.5,
                    ..reference.expected
                },
            )
            .unwrap();
        let target = vision.next_observation(7).unwrap().unwrap();
        assert_eq!((target.expected.x_mm, target.expected.y_mm), (1.5, -10.0));
        assert!(vision.record_hole(reference, reference.expected).is_err());
        vision
            .record_hole(
                target,
                Pose {
                    x_mm: 2.1,
                    ..target.expected
                },
            )
            .unwrap();
        let pick = vision.pick_pose(7).unwrap();
        assert_eq!(pick.z_mm, -5.0);
        assert!((pick.rotation_deg - vision.nominal.pose(7).rotation_deg).abs() > 2.0);
        assert!(vision.next_observation(8).unwrap().is_none());
    }

    fn load_with(machine: &str) -> Result<StripVision> {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        std::fs::write(&path, machine).unwrap();
        StripVision::load(&path, "F")
    }

    #[test]
    fn rejects_unsupported_strip_vision_model_fields() {
        let error = |machine: &str| match load_with(machine) {
            Ok(_) => panic!("unsupported strip vision configuration was accepted"),
            Err(error) => format!("{error:#}"),
        };
        let disabled = MACHINE.replace(
            "standard-eia-481=\"true\"",
            "standard-eia-481=\"true\" vision-enabled=\"false\"",
        );
        assert!(error(&disabled).contains("feeder F has vision disabled"));
        let bad_parallax = MACHINE.replace(
            "<last-hole-location",
            "<parallax-diameter units=\"Millimeters\" value=\"-1\"/>\n<last-hole-location",
        );
        assert!(error(&bad_parallax).contains("strip parallax diameter or angle is invalid"));
        let no_z = MACHINE.replace(" z=\"-5\"", "");
        assert!(error(&no_z).contains("strip vision needs the saved reference hole Z"));
        let no_reference = MACHINE.replace(
            "<reference-hole-location units=\"Millimeters\" x=\"1\" y=\"2\" z=\"-5\"/>",
            "",
        );
        assert!(error(&no_reference).contains("missing reference-hole-location"));
        let negative = MACHINE.replace(
            "<last-hole-location",
            "<extrapolation-distance units=\"Millimeters\" value=\"-1\"/>\n<last-hole-location",
        );
        assert!(error(&negative).contains("strip extrapolation must be nonnegative"));
        let wrong_class = MACHINE.replace("ReferenceStripFeeder", "ReferenceAutoFeeder");
        assert!(error(&wrong_class).contains("feeder F is not a ReferenceStripFeeder"));
    }

    #[test]
    fn parallax_observes_two_viewpoints_and_averages_measurements() {
        let machine = MACHINE.replace(
            "<last-hole-location",
            "<parallax-diameter units=\"Millimeters\" value=\"1.0\"/>\n<parallax-angle>90</parallax-angle>\n<last-hole-location",
        );
        let _directory = tempfile::tempdir().unwrap();
        let path = _directory.path().join("machine.xml");
        std::fs::write(&path, &machine).unwrap();
        let mut vision = StripVision::load(&path, "F").unwrap();
        let first = vision.next_observation(1).unwrap().unwrap();
        assert!(!first.viewpoint_second);
        assert!((first.viewpoint().x_mm - 1.0).abs() < 1e-9);
        assert!((first.viewpoint().y_mm - 2.5).abs() < 1e-9);
        vision
            .record_hole(
                first,
                Pose {
                    x_mm: 1.2,
                    y_mm: 2.1,
                    ..first.expected
                },
            )
            .unwrap();
        let second = vision.next_observation(1).unwrap().unwrap();
        assert!(second.viewpoint_second);
        assert_eq!(second.expected, first.expected);
        assert!((second.viewpoint().x_mm - 1.0).abs() < 1e-9);
        assert!((second.viewpoint().y_mm - 1.5).abs() < 1e-9);
        vision
            .record_hole(
                second,
                Pose {
                    x_mm: 0.6,
                    y_mm: 1.7,
                    ..second.expected
                },
            )
            .unwrap();
        let reference = vision.reference.unwrap();
        assert!((reference.x_mm - 0.9).abs() < 1e-9);
        assert!((reference.y_mm - 1.9).abs() < 1e-9);
        assert!(vision.next_observation(1).unwrap().is_none());
        let _ = &mut vision;
    }

    #[test]
    fn calibrated_frame_projects_nearest_hole_with_machine_y_up() {
        let (directory, vision) = fixture();
        let calibration =
            CameraCalibration::load(directory.path().join("machine.xml"), "C").unwrap();
        let observation = vision.next_observation(1).unwrap().unwrap();
        let image = RgbImage::from_fn(600, 450, |x, y| {
            let hole = (0..5).any(|index| {
                let dx = (f64::from(x) - 320.0) / 15.0;
                let dy = (f64::from(y) - (105.0 + f64::from(index) * 64.0)) / 12.0;
                dx * dx + dy * dy < 1.0
            });
            Rgb([if hole { 56 } else { 145 }; 3])
        });
        let measured = vision
            .measure_hole(observation, &image, &calibration, observation.expected)
            .unwrap();
        assert!((measured.x_mm - 2.0).abs() < 0.1);
        assert!((measured.y_mm - 1.5).abs() < 0.1);
        assert_eq!(measured.z_mm, -5.0);
    }
}
