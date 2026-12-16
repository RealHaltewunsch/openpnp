//! Bottom-camera alignment in physical machine coordinates.

use anyhow::{Context, Result, ensure};

use crate::{
    camera::CameraFrame,
    geometry::Pose,
    vision::{Ambiguity, Detection, VisionTask},
};

/// Return the physical nozzle pose that places the measured part at its target.
/// Camera and nozzle poses must describe the same transformed exposure.
pub fn correct_bottom_place(
    frame: &CameraFrame,
    detection: &Detection,
    camera_pose: Pose,
    reported_nozzle_pose: Pose,
    desired_part_pose: Pose,
) -> Result<Pose> {
    ensure!(
        detection.task == VisionTask::BottomVision,
        "expected bottom-vision detection"
    );
    ensure!(
        detection.ambiguity == Some(Ambiguity::None),
        "ambiguous bottom-vision orientation"
    );
    let feature = frame
        .project_detection(detection)?
        .context("bottom vision did not detect the part")?;
    let angle = detection
        .angle_deg
        .context("bottom vision did not report an angle")?;
    let [sx, sy] = frame.scale_mm_per_px;
    let (sin, cos) = angle.to_radians().sin_cos();
    let part_angle = (-sin * sy).atan2(cos * sx).to_degrees();
    let [x, y] = feature.center_offset_mm;
    let measured_part = Pose {
        x_mm: camera_pose.x_mm + x,
        y_mm: camera_pose.y_mm + y,
        rotation_deg: part_angle,
        ..camera_pose
    };
    correct_pose(reported_nozzle_pose, measured_part, desired_part_pose)
}

fn correct_pose(nozzle: Pose, part: Pose, target: Pose) -> Result<Pose> {
    // When the nozzle rotates, the carried part center rotates around the
    // spindle by the same angle. Remove that displaced center from the target.
    let rotation_delta = normalize_angle(target.rotation_deg - part.rotation_deg);
    let (sin, cos) = rotation_delta.to_radians().sin_cos();
    let x = part.x_mm - nozzle.x_mm;
    let y = part.y_mm - nozzle.y_mm;
    let corrected = Pose {
        x_mm: target.x_mm - (x * cos - y * sin),
        y_mm: target.y_mm - (x * sin + y * cos),
        rotation_deg: normalize_angle(nozzle.rotation_deg + rotation_delta - target.rotation_deg)
            + target.rotation_deg,
        ..target
    };
    ensure!(
        [
            corrected.x_mm,
            corrected.y_mm,
            corrected.z_mm,
            corrected.rotation_deg
        ]
        .into_iter()
        .all(f64::is_finite),
        "non-finite bottom-vision correction"
    );
    Ok(corrected)
}

fn normalize_angle(angle: f64) -> f64 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_measured_center_about_reported_spindle_before_applying_target() {
        let nozzle = Pose {
            x_mm: 100.0,
            y_mm: 55.0,
            rotation_deg: 15.0,
            ..Pose::default()
        };
        let observed = Pose {
            x_mm: 102.0,
            y_mm: 56.0,
            rotation_deg: 20.0,
            ..Pose::default()
        };
        let target = Pose {
            x_mm: 300.0,
            y_mm: 120.0,
            z_mm: -5.0,
            rotation_deg: 110.0,
        };
        let actual = correct_pose(nozzle, observed, target).unwrap();
        assert_eq!(
            actual,
            Pose {
                x_mm: 301.0,
                y_mm: 118.0,
                z_mm: -5.0,
                rotation_deg: 105.0
            }
        );
    }

    #[test]
    fn wraps_orientation_across_the_angle_boundary_without_moving_center() {
        let nozzle = Pose {
            rotation_deg: -176.0,
            ..Pose::default()
        };
        let part = Pose {
            rotation_deg: -179.0,
            ..Pose::default()
        };
        let target = Pose {
            rotation_deg: 179.0,
            ..Pose::default()
        };
        assert_eq!(
            correct_pose(nozzle, part, target).unwrap().rotation_deg,
            182.0
        );
    }
}
