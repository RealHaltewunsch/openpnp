//! Apply configured OpenPnP camera image transforms to a raw saved frame.

use std::{io::Write, path::Path};

use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, Rgb, RgbImage, codecs::png::PngEncoder, imageops};

use crate::{
    camera::read_camera,
    image_tools::load_rgb,
    model::{CameraLensCalibration, ReferenceCamera},
};

/// Read PNG or JPEG under the same dimension limits as captured frames.
/// Supply transforms only for a raw input, never for a prepared frame.
pub fn read_frame(
    path: impl AsRef<Path>,
    transform: Option<&CameraImageTransform>,
) -> Result<RgbImage> {
    let frame = load_rgb(path.as_ref())?;
    match transform {
        Some(transform) => transform.transform(frame),
        None => Ok(frame),
    }
}

pub(crate) fn write_png(frame: &RgbImage, writer: impl Write) -> Result<()> {
    PngEncoder::new(writer)
        .write_image(
            frame.as_raw(),
            frame.width(),
            frame.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("writing transformed camera PNG")
}

pub struct CameraImageTransform {
    deinterlace: bool,
    flip: [bool; 2],
    crop: [u32; 2],
    scale: [u32; 2],
    rotation_deg: f64,
    offset: [i64; 2],
    color_lut: Option<[[u8; 3]; 256]>,
    lens: Option<LensDistortion>,
    advanced: Option<AdvancedCalibration>,
}

#[derive(Clone, Debug)]
pub(crate) struct AdvancedCalibration {
    camera_matrix: [f64; 9],
    coefficients: [f64; 8],
    virtual_matrix: [f64; 9],
    virtual_size: [u32; 2],
    inverse_virtual_rectification: [f64; 9],
    camera_origin_mm: Option<[f64; 3]>,
    camera_z_unit: Option<[f64; 3]>,
}

struct LensDistortion {
    fx: f64,
    fy: f64,
    cx: f64,
    cy: f64,
    coefficients: [f64; 8],
}

impl CameraImageTransform {
    pub fn load(machine_xml: impl AsRef<Path>, camera_id: &str) -> Result<Self> {
        read_camera(machine_xml.as_ref(), camera_id, |_, camera| {
            let model = ReferenceCamera::parse(camera, None)?;
            Self::from_model(&model)
        })
    }

    pub(crate) fn from_model(model: &ReferenceCamera) -> Result<Self> {
        let advanced = AdvancedCalibration::from_model(model)?;
        let gain = [model.red_balance, model.green_balance, model.blue_balance];
        let gamma = [model.red_gamma, model.green_gamma, model.blue_gamma];
        ensure!(
            gain.iter().all(|n| *n >= 0.0) && gamma.iter().all(|n| *n > 0.0),
            "invalid camera white balance"
        );
        let maps = [
            &model.red_color_map,
            &model.green_color_map,
            &model.blue_color_map,
        ];
        let color_lut = if maps.iter().all(|map| !map.is_empty()) {
            let [red, green, blue] = [
                model.red_color_map.clone(),
                model.green_color_map.clone(),
                model.blue_color_map.clone(),
            ];
            Some(color_map([red, green, blue])?)
        } else {
            (gain != [1.0; 3] || gamma != [1.0; 3]).then(|| {
                std::array::from_fn(|value| {
                    std::array::from_fn(|channel| {
                        let scaled =
                            (value as f64 / 255.0 * gain[channel]).powf(1.0 / gamma[channel]);
                        (scaled * 255.0).clamp(0.0, 255.0) as u8
                    })
                })
            })
        };
        let crop = [
            unsigned(model.crop_width, "crop-width")?,
            unsigned(model.crop_height, "crop-height")?,
        ];
        let scale = [
            unsigned(model.scale_width, "scale-width")?,
            unsigned(model.scale_height, "scale-height")?,
        ];
        ensure!(
            (scale[0] == 0) == (scale[1] == 0),
            "camera resize needs both target dimensions"
        );
        ensure!(
            scale.iter().all(|n| *n <= 8192),
            "camera resize dimensions exceed 8192 pixels"
        );
        let lens = if advanced.is_none() && model.calibration.enabled {
            Some(LensDistortion::from_model(&model.calibration)?)
        } else {
            None
        };
        Ok(Self {
            deinterlace: model.deinterlace,
            flip: [model.flip_x, model.flip_y],
            crop,
            scale,
            rotation_deg: model.rotation,
            offset: [i64::from(model.offset_x), i64::from(model.offset_y)],
            color_lut,
            lens,
            advanced,
        })
    }

    pub fn transform_file(&self, image: impl AsRef<Path>, writer: impl Write) -> Result<()> {
        let frame = read_frame(image, Some(self))?;
        write_png(&frame, writer)
    }

    pub fn transform(&self, mut frame: RgbImage) -> Result<RgbImage> {
        ensure!(
            frame.width() > 0 && frame.height() > 0,
            "camera frame is empty"
        );
        if self.deinterlace {
            let half = frame.height() / 2;
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                let source = if y >= half * 2 {
                    y
                } else {
                    y / 2 + half * (y % 2)
                };
                *frame.get_pixel(x, source)
            });
        }
        let [w, h] = self.crop;
        let w = if w == 0 {
            frame.width()
        } else {
            w.min(frame.width())
        };
        let h = if h == 0 {
            frame.height()
        } else {
            h.min(frame.height())
        };
        if (w, h) != frame.dimensions() {
            frame = imageops::crop_imm(
                &frame,
                frame.width() / 2 - w / 2,
                frame.height() / 2 - h / 2,
                w,
                h,
            )
            .to_image();
        }
        if let Some(lut) = &self.color_lut {
            for pixel in frame.pixels_mut() {
                let [r, g, b] = pixel.0.map(usize::from);
                *pixel = Rgb([lut[r][0], lut[g][1], lut[b][2]]);
            }
        }
        if let Some(advanced) = &self.advanced {
            return Ok(advanced.remap(&frame));
        }
        if let Some(lens) = &self.lens {
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                let [x, y] = lens.source(f64::from(x), f64::from(y));
                bilinear(&frame, x, y)
            });
        }
        if self.scale != [0; 2] {
            let [w, h] = self.scale;
            frame = resize(&frame, w, h);
        }
        if self.rotation_deg != 0.0 {
            frame = rotate(&frame, self.rotation_deg)?;
        }
        if self.offset != [0; 2] {
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                pixel(
                    &frame,
                    i64::from(x).saturating_sub(self.offset[0]),
                    i64::from(y).saturating_sub(self.offset[1]),
                )
            });
        }
        // OpenPnP flips about the named axis: X is vertical, Y is horizontal.
        if self.flip[0] {
            imageops::flip_vertical_in_place(&mut frame);
        }
        if self.flip[1] {
            imageops::flip_horizontal_in_place(&mut frame);
        }
        Ok(frame)
    }
}

impl AdvancedCalibration {
    pub(crate) fn from_model(model: &ReferenceCamera) -> Result<Option<Self>> {
        let Some(advanced) = &model.advanced_calibration else {
            return Ok(None);
        };
        if !model.advanced_calibration_applied() {
            return Ok(None);
        }
        let camera_matrix = matrix3(&advanced.camera_matrix, "camera-matrix")?;
        ensure!(
            camera_matrix[0] > 0.0 && camera_matrix[4] > 0.0,
            "invalid advanced camera matrix"
        );
        ensure!(
            !advanced.distortion_coefficients.is_empty(),
            "missing distortion-coefficients"
        );
        ensure!(
            matches!(advanced.distortion_coefficients.len(), 4 | 5 | 8),
            "unsupported advanced distortion model"
        );
        let mut coefficients = [0.0; 8];
        coefficients[..advanced.distortion_coefficients.len()]
            .copy_from_slice(&advanced.distortion_coefficients);
        let rectification = matrix3(&advanced.rectification_matrix, "rectification-matrix")?;
        let raw_size = [
            advanced.raw_cropped_image_width.unwrap_or(0),
            advanced.raw_cropped_image_height.unwrap_or(0),
        ];
        ensure!(
            raw_size.iter().all(|n| *n > 0 && *n <= 8192),
            "invalid advanced raw image size"
        );
        let alpha = f64::from(advanced.alpha_percent) / 100.0;
        ensure!(
            (0.0..=1.0).contains(&alpha),
            "invalid advanced alpha percent"
        );
        let principal_point = vector3(
            &advanced.principal_point_vector,
            "vector-from-phy-cam-to-desired-principal-point-in-phy-cam-ref-frame",
        )?;
        let (virtual_matrix, virtual_size) = compute_virtual_camera_matrix(
            camera_matrix,
            coefficients,
            rectification,
            raw_size.map(f64::from),
            alpha,
            principal_point,
        )?;
        let virtual_size = [round_size(virtual_size[0]), round_size(virtual_size[1])];
        ensure!(
            virtual_size.iter().all(|n| *n > 0 && *n <= 8192),
            "advanced virtual image size is invalid"
        );
        let inverse_virtual_rectification = inverse3x3(mul3x3(virtual_matrix, rectification))?;
        let camera_origin_mm = vector3(
            &advanced.camera_origin_vector,
            "vector-from-mach-to-phy-cam-in-mach-ref-frame",
        )?;
        let camera_z_unit = vector3(
            &advanced.camera_z_unit_vector,
            "unit-vector-phy-cam-Z-in-mach-ref-frame",
        )?;
        Ok(Some(Self {
            camera_matrix,
            coefficients,
            virtual_matrix,
            virtual_size,
            inverse_virtual_rectification,
            camera_origin_mm,
            camera_z_unit,
        }))
    }

    pub(crate) fn scale_mm_per_px(
        &self,
        object_z_mm: Option<f64>,
        default_z_mm: Option<f64>,
    ) -> Result<[f64; 2]> {
        let origin = self.camera_origin_mm.with_context(
            || "advanced camera calibration needs vector-from-mach-to-phy-cam-in-mach-ref-frame",
        )?;
        let unit = self.camera_z_unit.with_context(
            || "advanced camera calibration needs unit-vector-phy-cam-Z-in-mach-ref-frame",
        )?;
        ensure!(
            unit[2].abs() > 1e-12,
            "advanced camera calibration has no valid camera Z axis"
        );
        let z = object_z_mm
            .or(default_z_mm)
            .context("provide the viewing plane Z for advanced camera calibration")?;
        ensure!(
            z.is_finite(),
            "invalid viewing plane Z for advanced camera calibration"
        );
        let factor = (z - origin[2]) / unit[2];
        let distance = unit
            .iter()
            .map(|value| {
                let component = value * factor;
                component * component
            })
            .sum::<f64>()
            .sqrt();
        let focal = self.virtual_matrix[0];
        ensure!(
            focal.is_finite() && focal > 0.0,
            "advanced virtual camera focal length is invalid"
        );
        let scale = distance / focal;
        ensure!(
            scale.is_finite() && scale > 0.0,
            "camera must have positive units per pixel on both axes"
        );
        Ok([scale, scale])
    }

    fn source(&self, image_x: f64, image_y: f64) -> [f64; 2] {
        let i = &self.inverse_virtual_rectification;
        let w = i[6] * image_x + i[7] * image_y + i[8];
        let x = (i[0] * image_x + i[1] * image_y + i[2]) / w;
        let y = (i[3] * image_x + i[4] * image_y + i[5]) / w;
        let r2 = x * x + y * y;
        let [k1, k2, p1, p2, k3, k4, k5, k6] = self.coefficients;
        let radial =
            (1.0 + r2 * (k1 + r2 * (k2 + r2 * k3))) / (1.0 + r2 * (k4 + r2 * (k5 + r2 * k6)));
        let distorted_x = x * radial + 2.0 * p1 * x * y + p2 * (r2 + 2.0 * x * x);
        let distorted_y = y * radial + 2.0 * p2 * x * y + p1 * (r2 + 2.0 * y * y);
        let k = &self.camera_matrix;
        [k[2] + k[0] * distorted_x, k[5] + k[4] * distorted_y]
    }

    fn remap(&self, frame: &RgbImage) -> RgbImage {
        let [width, height] = self.virtual_size;
        RgbImage::from_fn(width, height, |x, y| {
            let [x, y] = self.source(f64::from(x), f64::from(y));
            bilinear(frame, x, y)
        })
    }
}

/// Smallest radial slope accepted before a lens map counts as folded.
const MIN_LENS_SLOPE: f64 = 0.05;

/// Check that a fitted Bottom lens map is invertible over the sensor and its
/// rectified preview, like Java `BottomCalibrationGeometry.verify`.
///
/// This check runs after fitting a lens model and before saving it. Loading a
/// saved calibration never calls it, so legacy calibrations with a recorded
/// fold stay readable and applicable.
pub fn verify_lens_map(
    physical: &[f64; 9],
    distortion: &[f64; 5],
    rectification: &[f64; 9],
    image_size: [u32; 2],
    principal_point: [f64; 3],
) -> Result<()> {
    let fx = physical[0];
    let fy = physical[4];
    let cx = physical[2];
    let cy = physical[5];
    let width = f64::from(image_size[0]);
    let height = f64::from(image_size[1]);
    ensure!(
        fx > 0.0 && fy > 0.0 && cx >= 0.0 && cx < width && cy >= 0.0 && cy < height,
        "invalid physical camera intrinsics"
    );
    let sensor_radius =
        ((cx.max(width - 1.0 - cx) / fx).powi(2) + (cy.max(height - 1.0 - cy) / fy).powi(2)).sqrt();
    let d = *distortion;
    let tangent = d[2].hypot(d[3]);

    // Find an invertible disk whose distorted boundary encloses every sensor
    // pixel. The tangential displacement and Jacobian have norms bounded by
    // 3*p*r^2 and 6*p*r.
    let mut low = 0.0;
    let mut high = 1.0_f64.max(2.0 * sensor_radius);
    if !lens_map_well_conditioned(high, &d, tangent) {
        for _ in 0..32 {
            let mid = (low + high) / 2.0;
            if lens_map_well_conditioned(mid, &d, tangent) {
                low = mid;
            } else {
                high = mid;
            }
        }
        high = low;
    }
    let t = high * high;
    let enclosed = high * lens_map_polynomial(t, d[0], d[1], d[4]) - 3.0 * tangent * t;
    ensure!(
        enclosed >= sensor_radius,
        "lens correction folds or becomes singular before covering the sensor corners"
    );

    // Check the largest preview area, including rays beyond the measured
    // sensor rectangle.
    let mut coefficients = [0.0; 8];
    coefficients[..5].copy_from_slice(&d);
    let (virtual_matrix, output) = compute_virtual_camera_matrix(
        *physical,
        coefficients,
        *rectification,
        [width, height],
        1.0,
        Some(principal_point),
    )?;
    let vfx = virtual_matrix[0];
    let vfy = virtual_matrix[4];
    let vcx = virtual_matrix[2];
    let vcy = virtual_matrix[5];
    ensure!(
        vfx > 0.0 && vfy > 0.0 && output[0] > 0.0 && output[1] > 0.0,
        "invalid rectified preview intrinsics"
    );
    let r = *rectification;
    let mut radius: f64 = 0.0;
    for pixel_x in [0.0, output[0] - 1.0] {
        for pixel_y in [0.0, output[1] - 1.0] {
            let x = (pixel_x - vcx) / vfx;
            let y = (pixel_y - vcy) / vfy;
            // Inverse of the orthogonal rectification (including a possible mirror).
            let z = r[2] * x + r[5] * y + r[8];
            ensure!(z > 0.0, "the rectified preview crosses the camera horizon");
            radius = radius.max((r[0] * x + r[3] * y + r[6]).hypot(r[1] * x + r[4] * y + r[7]) / z);
        }
    }
    ensure!(
        lens_map_well_conditioned(radius, &d, tangent),
        "lens correction folds or becomes singular in the rectified preview"
    );
    Ok(())
}

fn lens_map_well_conditioned(radius: f64, d: &[f64; 5], tangent: f64) -> bool {
    let t = radius * radius;
    // The radial Jacobian eigenvalues are scale(r) and d(r * scale(r))/dr.
    let min = lens_map_minimum(t, d[0], d[1], d[4]).min(lens_map_minimum(
        t,
        3.0 * d[0],
        5.0 * d[1],
        7.0 * d[4],
    ));
    min.is_finite() && min - 6.0 * tangent * radius > MIN_LENS_SLOPE
}

fn lens_map_minimum(end: f64, a: f64, b: f64, c: f64) -> f64 {
    let min = 1.0_f64.min(lens_map_polynomial(end, a, b, c));
    if c == 0.0 {
        return if b == 0.0 {
            min
        } else {
            lens_map_include_critical_point(min, -a / (2.0 * b), end, a, b, c)
        };
    }
    let discriminant = b * b - 3.0 * c * a;
    if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        let min = lens_map_include_critical_point(min, (-b + root) / (3.0 * c), end, a, b, c);
        lens_map_include_critical_point(min, (-b - root) / (3.0 * c), end, a, b, c)
    } else {
        min
    }
}

fn lens_map_include_critical_point(min: f64, t: f64, end: f64, a: f64, b: f64, c: f64) -> f64 {
    if t > 0.0 && t < end {
        min.min(lens_map_polynomial(t, a, b, c))
    } else {
        min
    }
}

fn lens_map_polynomial(t: f64, a: f64, b: f64, c: f64) -> f64 {
    1.0 + t * (a + t * (b + t * c))
}

fn round_size(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

fn compute_virtual_camera_matrix(
    camera_matrix: [f64; 9],
    coefficients: [f64; 8],
    rectification: [f64; 9],
    raw_size: [f64; 2],
    alpha: f64,
    principal_point: Option<[f64; 3]>,
) -> Result<([f64; 9], [f64; 2])> {
    const POINTS_PER_SIDE: usize = 250;
    let [width, height] = raw_size;
    let x_step = (width - 1.0) / (POINTS_PER_SIDE as f64 - 1.0);
    let y_step = (height - 1.0) / (POINTS_PER_SIDE as f64 - 1.0);
    let mut distorted = Vec::with_capacity(4 * (POINTS_PER_SIDE - 1));
    for index in 0..POINTS_PER_SIDE - 1 {
        let t = index as f64;
        distorted.push([0.0, t * y_step]);
        distorted.push([t * x_step, height - 1.0]);
        distorted.push([width - 1.0, (POINTS_PER_SIDE - 1 - index) as f64 * y_step]);
        distorted.push([(POINTS_PER_SIDE - 1 - index) as f64 * x_step, 0.0]);
    }
    let undistorted = undistort_points(&distorted, camera_matrix, coefficients, rectification);
    let (keep_principal_point, center_x, center_y) = match principal_point {
        Some(point) => {
            let x = rectification[0] * point[0]
                + rectification[1] * point[1]
                + rectification[2] * point[2];
            let y = rectification[3] * point[0]
                + rectification[4] * point[1]
                + rectification[5] * point[2];
            let w = rectify_w(&rectification, point);
            ensure!(
                w.is_finite() && w.abs() > 1e-12,
                "invalid advanced principal point"
            );
            (true, x / w, y / w)
        }
        None => (false, 0.0, 0.0),
    };
    let mut outer_max_x = f64::NEG_INFINITY;
    let mut outer_min_x = f64::INFINITY;
    let mut outer_max_y = f64::NEG_INFINITY;
    let mut outer_min_y = f64::INFINITY;
    for point in &undistorted {
        if point[0] > outer_max_x {
            outer_max_x = point[0];
        } else if point[0] < outer_min_x {
            outer_min_x = point[0];
        }
        if point[1] > outer_max_y {
            outer_max_y = point[1];
        } else if point[1] < outer_min_y {
            outer_min_y = point[1];
        }
    }
    if keep_principal_point {
        let outer = (outer_max_x - center_x)
            .abs()
            .max((center_x - outer_min_x).abs());
        outer_max_x = center_x + outer;
        outer_min_x = center_x - outer;
        let outer = (outer_max_y - center_y)
            .abs()
            .max((center_y - outer_min_y).abs());
        outer_max_y = center_y + outer;
        outer_min_y = center_y - outer;
    }
    let outer_center_x = (outer_max_x + outer_min_x) / 2.0;
    let outer_center_y = (outer_max_y + outer_min_y) / 2.0;
    let outer_aspect = (outer_max_y - outer_min_y) / (outer_max_x - outer_min_x);
    let max_pixels = width.max(height);
    let min_pixels = width.min(height);
    let outer_width = if outer_aspect >= 1.0 {
        min_pixels.min(max_pixels / outer_aspect)
    } else {
        max_pixels.min(min_pixels / outer_aspect)
    };
    let outer_height = outer_width * outer_aspect;
    let outer_f = if (outer_max_y - outer_min_y) / (outer_max_x - outer_min_x)
        >= outer_height / outer_width
    {
        outer_height / (outer_max_y - outer_min_y)
    } else {
        outer_width / (outer_max_x - outer_min_x)
    };
    let outer_cx = (outer_width - 1.0) / 2.0 - outer_f * outer_center_x;
    let outer_cy = (outer_height - 1.0) / 2.0 - outer_f * outer_center_y;

    let max_aspect: f64 = 10.0;
    let min_aspect: f64 = 1.0 / max_aspect;
    let aspect_count = 121usize;
    let aspect_step = min_aspect.powf(1.0 / (aspect_count as f64 - 1.0));
    let mut max_area = 0.0;
    let mut best_width = 0.0;
    let mut best_height = 0.0;
    let mut best_size = [0.0; 2];
    let mut best_center = [0.0; 2];
    for index in 0..aspect_count {
        let aspect = max_aspect * aspect_step.powf(2.0 * index as f64);
        let inner_width = if aspect >= 1.0 {
            min_pixels.min(max_pixels / aspect)
        } else {
            max_pixels.min(min_pixels / aspect)
        };
        let inner_height = inner_width * aspect;
        let corners =
            std::array::from_fn::<_, 4, _>(|corner| undistorted[corner * POINTS_PER_SIDE]);
        let (x, y): ([f64; 4], [f64; 4]) =
            (corners.map(|point| point[0]), corners.map(|point| point[1]));
        let denom = (x[1] - x[3]) * y[0] - x[0] * (y[1] - y[3]) + x[2] * (y[1] - y[3])
            - (x[1] - x[3]) * y[2];
        ensure!(denom.abs() > 1e-15, "invalid advanced calibration corners");
        let mut inner_center_x = ((x[1] - x[3]) * x[2] * y[0]
            - x[0] * (x[1] - x[3]) * y[2]
            - (x[3] * y[1] - x[1] * y[3]) * x[0]
            + (x[3] * y[1] - x[1] * y[3]) * x[2])
            / denom;
        let mut inner_center_y = ((x[2] * (y[1] - y[3]) - x[3] * y[1] + x[1] * y[3]) * y[0]
            - (x[0] * (y[1] - y[3]) - x[3] * y[1] + x[1] * y[3]) * y[2])
            / denom;
        let angle = aspect.atan();
        let mut fully_constrained = false;
        let mut max_width = 0.0;
        let mut max_height = 0.0;
        let mut count = 0;
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (0.0, 0.0, 0.0, 0.0);
        while !fully_constrained && count < 500 {
            count += 1;
            min_x = f64::NEG_INFINITY;
            max_x = f64::INFINITY;
            min_y = f64::NEG_INFINITY;
            max_y = f64::INFINITY;
            for point in &undistorted {
                let mut point_angle = (point[1] - inner_center_y).atan2(point[0] - inner_center_x);
                if point_angle < -angle {
                    point_angle += 2.0 * std::f64::consts::PI;
                }
                if (-angle..angle).contains(&point_angle) {
                    if point[0] < max_x {
                        max_x = point[0];
                    }
                } else if (angle..std::f64::consts::PI - angle).contains(&point_angle) {
                    if point[1] < max_y {
                        max_y = point[1];
                    }
                } else if (std::f64::consts::PI - angle..std::f64::consts::PI + angle)
                    .contains(&point_angle)
                {
                    if point[0] > min_x {
                        min_x = point[0];
                    }
                } else if point[1] > min_y {
                    min_y = point[1];
                }
            }
            if !(max_x.is_finite() && min_x.is_finite() && max_y.is_finite() && min_y.is_finite()) {
                max_x = inner_center_x + 1.0;
                min_x = inner_center_x - 1.0;
                max_y = inner_center_y + 1.0;
                min_y = inner_center_y - 1.0;
            }
            if keep_principal_point {
                let inner = (max_x - center_x).abs().min((center_x - min_x).abs());
                max_x = center_x + inner;
                min_x = center_x - inner;
                let inner = (max_y - center_y).abs().min((center_y - min_y).abs());
                max_y = center_y + inner;
                min_y = center_y - inner;
            }
            let offset_x = (max_x + min_x) / 2.0 - inner_center_x;
            let offset_y = (max_y + min_y) / 2.0 - inner_center_y;
            let (new_width, new_height);
            if (max_y - min_y) / (max_x - min_x) >= aspect {
                new_width = max_x - min_x;
                new_height = new_width * aspect;
                max_y = (max_y + min_y) / 2.0 + new_height / 2.0;
                min_y = (max_y + min_y) / 2.0 - new_height / 2.0;
            } else {
                new_height = max_y - min_y;
                new_width = new_height / aspect;
                max_x = (max_x + min_x) / 2.0 + new_width / 2.0;
                min_x = (max_x + min_x) / 2.0 - new_width / 2.0;
            }
            inner_center_x += offset_x;
            inner_center_y += offset_y;
            fully_constrained = offset_x.abs() < 0.0001 && offset_y.abs() < 0.0001;
            if new_width > max_width {
                max_width = new_width;
                fully_constrained = false;
            }
            if new_height > max_height {
                max_height = new_height;
                fully_constrained = false;
            }
        }
        let area = (max_y - min_y) * (max_x - min_x);
        if area > max_area {
            max_area = area;
            best_height = max_y - min_y;
            best_width = max_x - min_x;
            best_size = [inner_width, inner_height];
            best_center = [inner_center_x, inner_center_y];
        }
    }
    ensure!(
        max_area.is_finite() && max_area > 0.0,
        "advanced calibration has an enclosed image area"
    );
    let inner_f = if best_height / best_width >= best_size[1] / best_size[0] {
        best_size[0] / best_width
    } else {
        best_size[1] / best_height
    };
    let inner_cx = (best_size[0] - 1.0) / 2.0 - inner_f * best_center[0];
    let inner_cy = (best_size[1] - 1.0) / 2.0 - inner_f * best_center[1];
    let f = outer_f * alpha + inner_f * (1.0 - alpha);
    let cx = outer_cx * alpha + inner_cx * (1.0 - alpha);
    let cy = outer_cy * alpha + inner_cy * (1.0 - alpha);
    let virtual_size = [
        outer_width * alpha + best_size[0] * (1.0 - alpha),
        outer_height * alpha + best_size[1] * (1.0 - alpha),
    ];
    ensure!(
        f.is_finite()
            && f > 0.0
            && cx.is_finite()
            && cy.is_finite()
            && virtual_size.iter().all(|n| n.is_finite() && *n > 0.0),
        "advanced calibration produced an invalid virtual camera"
    );
    Ok(([f, 0.0, cx, 0.0, f, cy, 0.0, 0.0, 1.0], virtual_size))
}

fn rectify_w(matrix: &[f64; 9], point: [f64; 3]) -> f64 {
    matrix[6] * point[0] + matrix[7] * point[1] + matrix[8] * point[2]
}

fn undistort_points(
    points: &[[f64; 2]],
    camera_matrix: [f64; 9],
    coefficients: [f64; 8],
    rectification: [f64; 9],
) -> Vec<[f64; 2]> {
    let fx = camera_matrix[0];
    let fy = camera_matrix[4];
    let cx = camera_matrix[2];
    let cy = camera_matrix[5];
    let [k1, k2, p1, p2, k3, k4, k5, k6] = coefficients;
    let distorted = coefficients.iter().any(|value| *value != 0.0);
    points
        .iter()
        .map(|point| {
            let mut x = (point[0] - cx) / fx;
            let mut y = (point[1] - cy) / fy;
            if distorted {
                let x0 = x;
                let y0 = y;
                for _ in 0..5 {
                    let r2 = x * x + y * y;
                    let numerator = 1.0 + r2 * (k4 + r2 * (k5 + r2 * k6));
                    let denominator = 1.0 + r2 * (k1 + r2 * (k2 + r2 * k3));
                    let icdist = numerator / denominator;
                    let delta_x = 2.0 * p1 * x * y + p2 * (r2 + 2.0 * x * x);
                    let delta_y = p1 * (r2 + 2.0 * y * y) + 2.0 * p2 * x * y;
                    x = (x0 - delta_x) * icdist;
                    y = (y0 - delta_y) * icdist;
                }
            }
            let rx = rectification[0] * x + rectification[1] * y + rectification[2];
            let ry = rectification[3] * x + rectification[4] * y + rectification[5];
            let rw = rectification[6] * x + rectification[7] * y + rectification[8];
            [rx / rw, ry / rw]
        })
        .collect()
}

fn matrix3(values: &[f64], name: &str) -> Result<[f64; 9]> {
    if values.is_empty() {
        anyhow::bail!("missing {name}");
    }
    ensure!(values.len() == 9, "{name} must contain 9 values");
    Ok(values.try_into().expect("length checked"))
}

fn vector3(values: &Option<Vec<f64>>, name: &str) -> Result<Option<[f64; 3]>> {
    let Some(values) = values else {
        return Ok(None);
    };
    ensure!(values.len() == 3, "{name} must contain 3 values");
    Ok(Some(values.as_slice().try_into().expect("length checked")))
}

fn mul3x3(a: [f64; 9], b: [f64; 9]) -> [f64; 9] {
    std::array::from_fn(|index| {
        let (row, column) = (index / 3, index % 3);
        (0..3).map(|k| a[row * 3 + k] * b[k * 3 + column]).sum()
    })
}

fn inverse3x3(m: [f64; 9]) -> Result<[f64; 9]> {
    let determinant = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6])
        + m[2] * (m[3] * m[7] - m[4] * m[6]);
    ensure!(
        determinant.is_finite() && determinant.abs() > 1e-15,
        "advanced camera matrix is singular"
    );
    let inverse = [
        m[4] * m[8] - m[5] * m[7],
        m[2] * m[7] - m[1] * m[8],
        m[1] * m[5] - m[2] * m[4],
        m[5] * m[6] - m[3] * m[8],
        m[0] * m[8] - m[2] * m[6],
        m[2] * m[3] - m[0] * m[5],
        m[3] * m[7] - m[4] * m[6],
        m[1] * m[6] - m[0] * m[7],
        m[0] * m[4] - m[1] * m[3],
    ];
    Ok(inverse.map(|value| value / determinant))
}

impl LensDistortion {
    fn from_model(calibration: &CameraLensCalibration) -> Result<Self> {
        let matrix = &calibration.camera_matrix;
        ensure!(!matrix.is_empty(), "missing camera-matrix");
        ensure!(
            matrix.len() == 9 && matrix[0] > 0.0 && matrix[4] > 0.0,
            "invalid camera matrix"
        );
        ensure!(
            !calibration.distortion_coefficients.is_empty(),
            "missing distortion-coefficients"
        );
        let distortion = &calibration.distortion_coefficients;
        ensure!(
            matches!(distortion.len(), 4 | 5 | 8),
            "unsupported camera distortion model"
        );
        let mut coefficients = [0.0; 8];
        coefficients[..distortion.len()].copy_from_slice(distortion);
        Ok(Self {
            fx: matrix[0],
            fy: matrix[4],
            cx: matrix[2],
            cy: matrix[5],
            coefficients,
        })
    }

    fn source(&self, image_x: f64, image_y: f64) -> [f64; 2] {
        let x = (image_x - self.cx) / self.fx;
        let y = (image_y - self.cy) / self.fy;
        let r2 = x * x + y * y;
        let [k1, k2, p1, p2, k3, k4, k5, k6] = self.coefficients;
        let radial =
            (1.0 + r2 * (k1 + r2 * (k2 + r2 * k3))) / (1.0 + r2 * (k4 + r2 * (k5 + r2 * k6)));
        let distorted_x = x * radial + 2.0 * p1 * x * y + p2 * (r2 + 2.0 * x * x);
        let distorted_y = y * radial + 2.0 * p2 * x * y + p1 * (r2 + 2.0 * y * y);
        [
            self.cx + self.fx * distorted_x,
            self.cy + self.fy * distorted_y,
        ]
    }
}

fn unsigned(value: i32, name: &str) -> Result<u32> {
    u32::try_from(value).with_context(|| format!("invalid {name}"))
}

fn color_map(colors: [Vec<f64>; 3]) -> Result<[[u8; 3]; 256]> {
    let levels = colors[0].len();
    ensure!(
        (2..=128).contains(&levels)
            && 256 % levels == 0
            && colors.iter().all(|values| values.len() == levels),
        "invalid camera color maps"
    );
    let range = 256 / levels;
    let half = range / 2;
    Ok(std::array::from_fn(|value| {
        let shifted = value + half;
        let mut upper = shifted / range;
        let lower = upper.saturating_sub(1);
        let mut upper_weight = (shifted % range) as f64 / range as f64;
        let mut lower_weight = 1.0 - upper_weight;
        if upper == 0 {
            lower_weight = -lower_weight;
        } else if upper >= levels {
            upper = levels - 2;
            lower_weight += 2.0 * upper_weight;
            upper_weight = -upper_weight;
        }
        std::array::from_fn(|channel| {
            let result =
                colors[channel][lower] * lower_weight + colors[channel][upper] * upper_weight;
            (result * 255.0).clamp(0.0, 255.0) as u8
        })
    }))
}

fn resize(frame: &RgbImage, width: u32, height: u32) -> RgbImage {
    let [x_scale, y_scale] = [
        f64::from(frame.width()) / f64::from(width),
        f64::from(frame.height()) / f64::from(height),
    ];
    RgbImage::from_fn(width, height, |x, y| {
        let x = ((f64::from(x) + 0.5) * x_scale - 0.5).clamp(0.0, f64::from(frame.width() - 1));
        let y = ((f64::from(y) + 0.5) * y_scale - 0.5).clamp(0.0, f64::from(frame.height() - 1));
        bilinear(frame, x, y)
    })
}

fn rotate(frame: &RgbImage, degrees: f64) -> Result<RgbImage> {
    let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
    let [cx, cy] = [
        f64::from(frame.width()) / 2.0,
        f64::from(frame.height()) / 2.0,
    ];
    let [rx, ry] = [
        cx * cos.abs() + cy * sin.abs(),
        cx * sin.abs() + cy * cos.abs(),
    ];
    // OpenCV's RotatedRect bounding rectangle includes both integer endpoints.
    let width = ((cx + rx).ceil() - (cx - rx).floor()) as u32 + 1;
    let height = ((cy + ry).ceil() - (cy - ry).floor()) as u32 + 1;
    ensure!(
        width <= 8192 && height <= 8192,
        "rotated frame exceeds 8192 pixels"
    );
    Ok(RgbImage::from_fn(width, height, |x, y| {
        let x = f64::from(x) - f64::from(width) / 2.0;
        let y = f64::from(y) - f64::from(height) / 2.0;
        bilinear(frame, cx + cos * x - sin * y, cy + sin * x + cos * y)
    }))
}

fn pixel(frame: &RgbImage, x: i64, y: i64) -> Rgb<u8> {
    if x < 0 || y < 0 || x >= i64::from(frame.width()) || y >= i64::from(frame.height()) {
        Rgb([0; 3])
    } else {
        *frame.get_pixel(x as u32, y as u32)
    }
}

fn bilinear(frame: &RgbImage, x: f64, y: f64) -> Rgb<u8> {
    if !(-1.0..f64::from(frame.width())).contains(&x)
        || !(-1.0..f64::from(frame.height())).contains(&y)
    {
        return Rgb([0; 3]);
    }
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let borders = [
        pixel(frame, ix, iy),
        pixel(frame, ix + 1, iy),
        pixel(frame, ix, iy + 1),
        pixel(frame, ix + 1, iy + 1),
    ];
    let (fx, fy) = (x - ix as f64, y - iy as f64);
    Rgb(std::array::from_fn(|channel| {
        let [a, b, c, d] = borders.map(|value| f64::from(value[channel]));
        ((1.0 - fy) * ((1.0 - fx) * a + fx * b) + fy * ((1.0 - fx) * c + fx * d)).round() as u8
    }))
}
