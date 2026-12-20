//! Map coordinates from already transformed OpenPnP camera frames into machine units.

pub mod fiducial_circle;
pub mod fiducials;
pub mod homing;

use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::{
    geometry::Pose,
    model::{AxisKind, CameraLooking, Length, LengthUnit, ReferenceAxis, ReferenceCamera},
    vision::{Detection, DetectionStatus},
    xml::{self, Element},
};

#[derive(Clone, Debug)]
pub struct CameraCalibration {
    primary: ScaleSample,
    depth: Option<DepthCalibration>,
    fixed_camera_z_mm: Option<f64>,
    advanced: Option<crate::camera_image::AdvancedCalibration>,
    default_z_mm: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct ScaleSample {
    scale_mm_per_px: [f64; 2],
    relative_z_mm: f64,
}

#[derive(Clone, Copy, Debug)]
struct DepthCalibration {
    secondary: ScaleSample,
    default_object_z_mm: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct CameraFrame {
    pub image_size_px: [u32; 2],
    pub scale_mm_per_px: [f64; 2],
}

#[derive(Clone, Debug, Serialize)]
pub struct MeasuredFeature {
    pub center_offset_mm: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub housing_size_mm: Option<[f64; 2]>,
}

impl CameraCalibration {
    pub fn load(machine_xml: impl AsRef<Path>, camera_id: &str) -> Result<Self> {
        read_camera(machine_xml.as_ref(), camera_id, |machine, camera| {
            let model = ReferenceCamera::parse(camera, None)?;
            Self::from_model(machine, &model)
        })
    }

    pub(crate) fn from_model(machine: Element<'_, '_>, model: &ReferenceCamera) -> Result<Self> {
        let primary = pose_from_location(model.units_per_pixel, "units-per-pixel")?;
        let virtual_z = model.axis_z_id.as_deref().is_some_and(|id| {
            xml::elements(machine, "axes").any(|axis| {
                ReferenceAxis::parse(axis)
                    .is_ok_and(|axis| axis.id == id && axis.kind == AxisKind::Virtual)
            })
        });
        let head_offsets = pose_from_location(model.head_offsets, "head-offsets")?;
        let fixed_camera_z_mm = if virtual_z || model.axis_z_id.is_none() {
            Some(head_offsets.z_mm)
        } else {
            None
        };
        let advanced = crate::camera_image::AdvancedCalibration::from_model(model)?;
        let default_z_mm = model.default_z.map(length_mm).transpose()?;
        let mut calibration = Self {
            primary: ScaleSample {
                scale_mm_per_px: [primary.x_mm, primary.y_mm],
                relative_z_mm: 0.0,
            },
            depth: None,
            fixed_camera_z_mm,
            advanced,
            default_z_mm,
        };
        if calibration.advanced.is_none()
            && model.enable_units_per_pixel_3d
            && model.units_per_pixel_secondary.is_some()
            && model.default_z.is_some()
            && model.camera_primary_z.is_some()
            && model.camera_secondary_z.is_some()
        {
            let secondary = pose_from_location(
                model
                    .units_per_pixel_secondary
                    .context("missing secondary scale")?,
                "units-per-pixel-secondary",
            )?;
            let relative_z1 =
                primary.z_mm - length_mm(model.camera_primary_z.context("missing primary Z")?)?;
            let relative_z2 = secondary.z_mm
                - length_mm(model.camera_secondary_z.context("missing secondary Z")?)?;
            if secondary.x_mm > 0.0 && secondary.y_mm > 0.0 && relative_z1 != relative_z2 {
                calibration.primary.relative_z_mm = relative_z1;
                calibration.depth = Some(DepthCalibration {
                    secondary: ScaleSample {
                        scale_mm_per_px: [secondary.x_mm, secondary.y_mm],
                        relative_z_mm: relative_z2,
                    },
                    default_object_z_mm: default_z_mm.context("missing default Z")?,
                });
            }
        }
        Ok(calibration)
    }

    pub fn frame(
        &self,
        image_size_px: [u32; 2],
        object_z_mm: Option<f64>,
        physical_camera_z_mm: Option<f64>,
    ) -> Result<CameraFrame> {
        CameraFrame::new(
            image_size_px,
            self.scale_mm_per_px(object_z_mm, physical_camera_z_mm)?,
        )
    }

    /// Resolve the depth-dependent scale independently of the image dimensions.
    pub fn scale_mm_per_px(
        &self,
        object_z_mm: Option<f64>,
        physical_camera_z_mm: Option<f64>,
    ) -> Result<[f64; 2]> {
        if let Some(advanced) = &self.advanced {
            return advanced.scale_mm_per_px(object_z_mm, self.default_z_mm);
        }
        let mut scale = self.primary.scale_mm_per_px;
        if let Some(depth) = self.depth {
            let camera_z = physical_camera_z_mm
                .or(self.fixed_camera_z_mm)
                .context("provide the physical camera Z for depth calibration")?;
            let relative = object_z_mm.unwrap_or(depth.default_object_z_mm) - camera_z;
            let secondary = depth.secondary;
            let k = (relative - secondary.relative_z_mm)
                / (self.primary.relative_z_mm - secondary.relative_z_mm);
            for (value, secondary_scale) in scale.iter_mut().zip(secondary.scale_mm_per_px) {
                *value = k * (*value - secondary_scale) + secondary_scale;
            }
        }
        validate_scale(scale)?;
        Ok(scale)
    }
}

fn validate_scale(scale_mm_per_px: [f64; 2]) -> Result<()> {
    ensure!(
        scale_mm_per_px.iter().all(|n| n.is_finite() && *n > 0.0),
        "camera must have positive units per pixel on both axes"
    );
    Ok(())
}

impl CameraFrame {
    pub fn new(image_size_px: [u32; 2], scale_mm_per_px: [f64; 2]) -> Result<Self> {
        ensure!(
            image_size_px.iter().all(|n| *n > 0),
            "camera image dimensions must be positive"
        );
        validate_scale(scale_mm_per_px)?;
        Ok(Self {
            image_size_px,
            scale_mm_per_px,
        })
    }

    pub fn pixel_offset_mm(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [width, height] = self.image_size_px.map(f64::from);
        let [scale_x, scale_y] = self.scale_mm_per_px;
        [(x - width / 2.0) * scale_x, (height / 2.0 - y) * scale_y]
    }

    pub fn pixel_at_offset(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [width, height] = self.image_size_px.map(f64::from);
        let [scale_x, scale_y] = self.scale_mm_per_px;
        [width / 2.0 + x / scale_x, height / 2.0 - y / scale_y]
    }

    pub fn project_detection(&self, detection: &Detection) -> Result<Option<MeasuredFeature>> {
        ensure!(
            detection.image_size_px() == self.image_size_px,
            "camera frame size differs from the inference input"
        );
        if detection.status != DetectionStatus::Detected {
            return Ok(None);
        }
        let center_px = detection
            .center_px
            .context("detected feature has no center")?;
        let size_mm = detection
            .size_px
            .zip(detection.angle_deg)
            .map(|([w, h], angle)| {
                let (sin, cos) = angle.to_radians().sin_cos();
                let [sx, sy] = self.scale_mm_per_px;
                [
                    w * (cos * sx).hypot(sin * sy),
                    h * (sin * sx).hypot(cos * sy),
                ]
            });
        Ok(Some(MeasuredFeature {
            center_offset_mm: self.pixel_offset_mm(center_px),
            rotation_deg: detection.angle_deg.map(|angle| -angle),
            housing_size_mm: size_mm,
        }))
    }
}

/// A snapshot of one profile. An invalid scale still allows pixel-only work.
pub struct CameraProfile {
    pub id: String,
    pub name: String,
    pub looking_down: bool,
    pub transform: Result<crate::camera_image::CameraImageTransform>,
    pub calibration: Result<CameraCalibration>,
}

/// List both machine-mounted and head-mounted camera profiles.
pub fn camera_profiles(machine_xml: impl AsRef<Path>) -> Result<Vec<CameraProfile>> {
    xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let mut ids = std::collections::HashSet::new();
        cameras(machine)
            .map(|camera| {
                let model = ReferenceCamera::parse(camera, None)?;
                ensure!(
                    ids.insert(model.id.clone()),
                    "multiple cameras named {:?}",
                    model.id
                );
                Ok(CameraProfile {
                    id: model.id.clone(),
                    name: model.name.clone().unwrap_or_else(|| model.id.clone()),
                    looking_down: model.looking == CameraLooking::Down,
                    transform: crate::camera_image::CameraImageTransform::from_model(&model),
                    calibration: CameraCalibration::from_model(machine, &model),
                })
            })
            .collect()
    })
}

fn cameras<'a, 'input>(machine: Element<'a, 'input>) -> impl Iterator<Item = Element<'a, 'input>> {
    let head_cameras =
        xml::elements(machine, "heads").flat_map(|head| xml::elements(head, "cameras"));
    xml::elements(machine, "cameras").chain(head_cameras)
}

/// Camera pose including calibration offsets saved by advanced lens calibration.
pub(crate) fn saved_camera_offsets(camera: Element<'_, '_>) -> Result<Pose> {
    let model = ReferenceCamera::parse(camera, None)?;
    saved_camera_offsets_from_model(&model)
}

pub(crate) fn saved_camera_offsets_from_model(model: &ReferenceCamera) -> Result<Pose> {
    let mut pose = pose_from_location(model.head_offsets, "head-offsets")?;
    if model.advanced_calibration_applied() {
        if let Some(calibrated) = model
            .advanced_calibration
            .as_ref()
            .and_then(|advanced| advanced.calibrated_offsets)
        {
            let offset = pose_from_location(calibrated, "calibrated-offsets")?;
            pose.x_mm += offset.x_mm;
            pose.y_mm += offset.y_mm;
            pose.z_mm += offset.z_mm;
            pose.rotation_deg += offset.rotation_deg;
        }
    }
    Ok(pose)
}

pub(crate) fn pose_from_location(location: crate::model::Location, name: &str) -> Result<Pose> {
    let mm = location
        .convert_to_units(LengthUnit::Millimeters)
        .with_context(|| format!("invalid {name}"))?;
    Ok(Pose {
        x_mm: mm.x(),
        y_mm: mm.y(),
        z_mm: mm.z(),
        rotation_deg: location.rotation(),
    })
}

pub(crate) fn length_mm(length: Length) -> Result<f64> {
    length
        .convert_to_units(LengthUnit::Millimeters)
        .map(Length::value)
        .context("invalid length units")
}

pub(crate) fn read_camera<T>(
    machine_xml: &Path,
    camera_id: &str,
    parse: impl FnOnce(Element<'_, '_>, Element<'_, '_>) -> Result<T>,
) -> Result<T> {
    xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let mut matching =
            cameras(machine).filter(|camera| camera.attribute("id") == Some(camera_id));
        let camera = matching
            .next()
            .with_context(|| format!("unknown camera {camera_id:?}"))?;
        ensure!(
            matching.next().is_none(),
            "multiple cameras named {camera_id:?}"
        );
        parse(machine, camera)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_advanced_calibrated_offsets_to_saved_camera_pose() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/advanced-camera.xml");
        let (top, bottom) = xml::read(&fixture, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let camera = |id: &str| {
                cameras(machine)
                    .find(|camera| camera.attribute("id") == Some(id))
                    .with_context(|| format!("missing camera {id}"))
            };
            Ok((
                saved_camera_offsets(camera("ADV_TOP")?)?,
                saved_camera_offsets(camera("ADV_BOTTOM")?)?,
            ))
        })
        .unwrap();
        assert!((top.x_mm - 0.20619568506610086).abs() < 1e-12);
        assert!((top.y_mm + 0.788088272974758).abs() < 1e-12);
        assert_eq!(top.z_mm, 0.0);
        assert!((bottom.x_mm - 167.61969593673106).abs() < 1e-9);
        assert!((bottom.y_mm - 106.40042350782377).abs() < 1e-9);
        assert!((bottom.z_mm - 4.826666666666666).abs() < 1e-12);
    }
}
