//! Pure-Rust image geometry and template matching helpers for the OpenPnP
//! vision pipeline stages.
//!
//! These helpers mirror the Java stages `MatchTemplate`, `MatchPartTemplate`,
//! `MatchPartsTemplate`, `CreateModelTemplateImage`, `AffineWarp` and
//! `AffineUnwarp`, using only the `image` crate (no OpenCV).

use anyhow::{Result, ensure};
use image::{Rgb, RgbImage};

use crate::vision::pipeline_exec::{DetectedCircle, DetectedRotatedRect};

/// One template match, matching Java `CvStage.Result.TemplateMatch`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemplateMatch {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub score: f64,
}

/// Normalized correlation score map from OpenCV `TM_CCOEFF_NORMED`.
#[derive(Clone, Debug)]
pub struct TemplateScoreMap {
    pub width: u32,
    pub height: u32,
    pub max_val: f64,
    pub scores: Vec<f64>,
}

impl TemplateScoreMap {
    /// Score at a map position, or `None` when out of bounds.
    pub fn score(&self, x: u32, y: u32) -> Option<f64> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.scores
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }

    /// Row-wise local maxima matching Java `OpenCvUtils.matMaxima`.
    ///
    /// Only maxima with a score in `range_min..=range_max` are returned.
    /// Positions are emitted row by row in the same order as Java.
    pub fn local_maxima(&self, range_min: f64, range_max: f64) -> Vec<(u32, u32)> {
        let width = self.width as usize;
        let height = self.height as usize;
        if width == 0 || height == 0 || self.scores.len() < width * height {
            return Vec::new();
        }
        let mut locations = Vec::new();
        let r_end = height - 1;
        let c_end = width - 1;
        for r in 0..height {
            let mut before_inflection = true;
            let mut cur_val = self.scores[r * width];
            for c in 1..=c_end {
                let val = self.scores[r * width + c];
                if val == cur_val {
                    continue;
                }
                if cur_val < val {
                    if !before_inflection {
                        before_inflection = true;
                    }
                } else if cur_val > val && before_inflection {
                    if cur_val >= range_min && cur_val <= range_max {
                        let candidate = c - 1;
                        let reject = (r > 0
                            && (self.scores[(r - 1) * width + candidate] >= cur_val
                                || self.scores[(r - 1) * width + c] >= cur_val))
                            || (r < r_end
                                && (self.scores[(r + 1) * width + candidate] > cur_val
                                    || self.scores[(r + 1) * width + c] > cur_val))
                            || (c > 1
                                && ((r > 0 && self.scores[(r - 1) * width + c - 2] >= cur_val)
                                    || self.scores[r * width + c - 2] > cur_val
                                    || (r < r_end
                                        && self.scores[(r + 1) * width + c - 2] > cur_val)));
                        if !reject {
                            locations.push((candidate as u32, r as u32));
                        }
                    }
                    before_inflection = false;
                }
                cur_val = val;
            }
            // Process the end of the row exactly like Java OpenCvUtils.matMaxima.
            if before_inflection && cur_val >= range_min && cur_val <= range_max {
                let last = c_end;
                let reject = (r > 0
                    && ((last > 0 && self.scores[(r - 1) * width + last - 1] >= cur_val)
                        || self.scores[(r - 1) * width + last] >= cur_val))
                    || (r < r_end
                        && ((last > 0 && self.scores[(r + 1) * width + last - 1] > cur_val)
                            || self.scores[(r + 1) * width + last] > cur_val))
                    || (last >= 2
                        && ((r > 1 && self.scores[(r - 1) * width + last - 2] >= cur_val)
                            || self.scores[r * width + last - 2] > cur_val
                            || (r < r_end && self.scores[(r + 1) * width + last - 2] > cur_val)));
                if !reject {
                    locations.push((last as u32, r as u32));
                }
            }
        }
        locations
    }
}

/// Compute the OpenCV `TM_CCOEFF_NORMED` score map with RGB channels averaged.
///
/// Template and image must be non-empty and the template must fit inside the
/// image. Windows with zero variance get a correlation of `0.0`.
pub fn match_template_scores(image: &RgbImage, template: &RgbImage) -> Result<TemplateScoreMap> {
    let (image_w, image_h) = image.dimensions();
    let (template_w, template_h) = template.dimensions();
    ensure!(
        image_w > 0 && image_h > 0,
        "template matching image is empty"
    );
    ensure!(
        template_w > 0 && template_h > 0,
        "template matching template is empty"
    );
    ensure!(
        template_w <= image_w && template_h <= image_h,
        "template {template_w}x{template_h} is larger than image {image_w}x{image_h}"
    );
    let w = image_w as usize;
    let h = image_h as usize;
    let tw = template_w as usize;
    let th = template_h as usize;
    let out_w = w - tw + 1;
    let out_h = h - th + 1;
    let mut totals = vec![0.0f64; out_w * out_h];
    let n = (tw * th) as f64;
    for channel in 0..3usize {
        let channel_values: Vec<f64> = image
            .pixels()
            .map(|pixel| f64::from(pixel.0[channel]))
            .collect();
        let template_values: Vec<f64> = template
            .pixels()
            .map(|pixel| f64::from(pixel.0[channel]))
            .collect();
        let mut sum_t = 0.0;
        let mut sum_t2 = 0.0;
        for &value in &template_values {
            sum_t += value;
            sum_t2 += value * value;
        }
        let template_variance = sum_t2 - sum_t * sum_t / n;
        let integral = integral_image(&channel_values, w, h);
        let squared: Vec<f64> = channel_values.iter().map(|value| value * value).collect();
        let integral_squared = integral_image(&squared, w, h);
        for oy in 0..out_h {
            for ox in 0..out_w {
                let sum_i = window_sum(&integral, w, ox, oy, tw, th);
                let sum_i2 = window_sum(&integral_squared, w, ox, oy, tw, th);
                let mut sum_it = 0.0;
                for ty in 0..th {
                    let image_row = (oy + ty) * w + ox;
                    let template_row = ty * tw;
                    for tx in 0..tw {
                        sum_it +=
                            channel_values[image_row + tx] * template_values[template_row + tx];
                    }
                }
                let image_variance = sum_i2 - sum_i * sum_i / n;
                let numerator = sum_it - sum_t * sum_i / n;
                let denominator = (image_variance * template_variance).sqrt();
                let correlation = if !numerator.is_finite()
                    || !denominator.is_finite()
                    || template_variance <= 1e-12
                    || image_variance <= 1e-12
                    || denominator <= 1e-12
                {
                    0.0
                } else {
                    (numerator / denominator).clamp(-1.0, 1.0)
                };
                totals[oy * out_w + ox] += correlation / 3.0;
            }
        }
    }
    for value in &mut totals {
        if !value.is_finite() {
            *value = 0.0;
        }
    }
    let max_val = totals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let max_val = if max_val.is_finite() { max_val } else { 0.0 };
    Ok(TemplateScoreMap {
        width: out_w as u32,
        height: out_h as u32,
        max_val,
        scores: totals,
    })
}

fn integral_image(values: &[f64], width: usize, height: usize) -> Vec<f64> {
    let stride = width + 1;
    let mut integral = vec![0.0; stride * (height + 1)];
    for y in 0..height {
        let mut row_sum = 0.0;
        for x in 0..width {
            row_sum += values[y * width + x];
            integral[(y + 1) * stride + x + 1] = integral[y * stride + x + 1] + row_sum;
        }
    }
    integral
}

fn window_sum(
    integral: &[f64],
    image_width: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> f64 {
    let stride = image_width + 1;
    integral[(y + height) * stride + x + width]
        - integral[y * stride + x + width]
        - integral[(y + height) * stride + x]
        + integral[y * stride + x]
}

/// Match a single part template like Java `MatchPartTemplate`.
///
/// Uses the first model rectangle, normalizes it to portrait orientation,
/// compares the template in four 90-degree orientations, and returns the
/// corrected rectangle (or an empty list when no match reaches `threshold`).
pub fn match_part_template(
    image: &RgbImage,
    template_image: &RgbImage,
    template_rect: Option<DetectedRotatedRect>,
    model: &[DetectedRotatedRect],
    threshold: f64,
) -> Result<Vec<DetectedRotatedRect>> {
    let Some(first) = model.first() else {
        return Ok(Vec::new());
    };
    let rrect = normalize_part_rect(*first)?;
    let orect = rrect;
    let trect = template_rect.unwrap_or_else(|| default_template_rect(template_image));
    ensure_positive_rect(&trect, "template rect")?;
    let candidate = match_in_four_orientations(image, template_image, trect, rrect, threshold)?;
    let Some(winrot) = candidate else {
        return Ok(Vec::new());
    };
    let mut matched = orect;
    matched.angle = (rrect.angle + f64::from(winrot - 1) * 90.0) % 360.0;
    Ok(vec![matched])
}

/// Match multiple part candidates like Java `MatchPartsTemplate`.
pub fn match_parts_template(
    image: &RgbImage,
    template_image: &RgbImage,
    template_rect: Option<DetectedRotatedRect>,
    models: &[DetectedRotatedRect],
    threshold: f64,
) -> Result<Vec<DetectedRotatedRect>> {
    let trect = template_rect.unwrap_or_else(|| default_template_rect(template_image));
    ensure_positive_rect(&trect, "template rect")?;
    let template_portrait = (trect.width / trect.height) > 1.0;
    let mut results = Vec::new();
    for candidate in models {
        let mut rrect = *candidate;
        ensure_finite_rect(&rrect, "model rect")?;
        if rrect.width != rrect.height && ((rrect.width > rrect.height) != template_portrait) {
            rrect.angle += 90.0;
            std::mem::swap(&mut rrect.width, &mut rrect.height);
        }
        let orect = rrect;
        let Some(winrot) =
            match_in_four_orientations(image, template_image, trect, rrect, threshold)?
        else {
            continue;
        };
        let mut matched = orect;
        matched.angle = (rrect.angle + f64::from(winrot - 1) * 90.0) % 360.0;
        results.push(matched);
    }
    Ok(results)
}

fn normalize_part_rect(rect: DetectedRotatedRect) -> Result<DetectedRotatedRect> {
    ensure_finite_rect(&rect, "model rect")?;
    let mut normalized = rect;
    if normalized.width > normalized.height {
        normalized.angle += 90.0;
        std::mem::swap(&mut normalized.width, &mut normalized.height);
    }
    Ok(normalized)
}

fn default_template_rect(template_image: &RgbImage) -> DetectedRotatedRect {
    let (width, height) = template_image.dimensions();
    DetectedRotatedRect {
        x: f64::from(width / 2),
        y: f64::from(height / 2),
        width: f64::from(width),
        height: f64::from(height),
        angle: 0.0,
    }
}

fn match_in_four_orientations(
    image: &RgbImage,
    template_image: &RgbImage,
    trect: DetectedRotatedRect,
    rrect: DetectedRotatedRect,
    threshold: f64,
) -> Result<Option<u32>> {
    ensure!(
        threshold.is_finite(),
        "template matching threshold must be finite"
    );
    let (_bbox_x, _bbox_y, bbox_width, bbox_height) = bounding_rect(&rrect);
    let msz = (f64::from(bbox_width).powi(2) + f64::from(bbox_height).powi(2)).sqrt();
    let crop_size = msz.trunc().max(1.0) as u32;
    let crop = crop_rect_sub_pix(image, rrect.x, rrect.y, crop_size, crop_size)?;
    let (mut timage, _) = rotate_image_about_rect(template_image, trect, -rrect.angle)?;
    let mut max_score = 0.0f64;
    let mut winning_rotation = 0u32;
    for rotation in 1..=4u32 {
        if rotation > 1 {
            timage = rotate_90_clockwise(&timage);
        }
        let scores = match_template_scores(&crop, &timage)?;
        let maxima = scores.local_maxima(threshold, scores.max_val);
        let mut rotation_score = 0.0f64;
        for (x, y) in maxima {
            if let Some(score) = scores.score(x, y) {
                if score > rotation_score {
                    rotation_score = score;
                }
            }
        }
        if rotation_score > max_score {
            max_score = rotation_score;
            winning_rotation = rotation;
        }
    }
    Ok((winning_rotation != 0).then_some(winning_rotation))
}

/// Create a portrait-oriented template crop like Java
/// `CreateModelTemplateImage`.
pub fn create_model_template_image(
    image: &RgbImage,
    rect: DetectedRotatedRect,
    degrees: f64,
) -> Result<(RgbImage, DetectedRotatedRect)> {
    ensure_finite_rect(&rect, "model rect")?;
    ensure!(degrees.is_finite(), "template rotation must be finite");
    let mut normalized = rect;
    if normalized.width > normalized.height {
        normalized.angle += 90.0;
        std::mem::swap(&mut normalized.width, &mut normalized.height);
    }
    let mut transform = rotation_matrix(normalized.x, normalized.y, normalized.angle - degrees);
    normalized.angle = degrees;
    let (_bx, _by, output_width, output_height) = bounding_rect(&normalized);
    ensure!(
        output_width > 0 && output_height > 0,
        "model template has an empty bounding rectangle"
    );
    transform.e += f64::from(output_width) / 2.0 - normalized.x;
    transform.f += f64::from(output_height) / 2.0 - normalized.y;
    let output = warp_affine_with_transform(image, &transform, output_width, output_height)?;
    normalized.x = f64::from(output_width) / 2.0;
    normalized.y = f64::from(output_height) / 2.0;
    Ok((output, normalized))
}

/// 2D affine transform matching `java.awt.geom.AffineTransform`.
///
/// Maps `(x, y)` to `(a*x + c*y + e, b*x + d*y + f)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AffineTransform2D {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl AffineTransform2D {
    /// Invert the transform; fails for singular matrices.
    pub fn inverse(&self) -> Result<Self> {
        let determinant = self.a * self.d - self.b * self.c;
        ensure!(
            determinant.is_finite() && determinant.abs() > 1e-12,
            "affine transform is not invertible"
        );
        Ok(Self {
            a: self.d / determinant,
            b: -self.b / determinant,
            c: -self.c / determinant,
            d: self.a / determinant,
            e: (self.c * self.f - self.d * self.e) / determinant,
            f: (self.b * self.e - self.a * self.f) / determinant,
        })
    }

    /// Apply the forward transform to a point.
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
}

/// Warp the image so that source points `p0`, `p1`, `p2` map to
/// `(0,0)`, `(w_px,0)`, `(0,h_px)` like Java `AffineWarp`.
///
/// Returns the warped image and the forward transform mapping source pixels
/// to warped pixels. Sampling matches `cv::warpAffine` with bilinear
/// interpolation and a zero border.
pub fn affine_warp_image(
    image: &RgbImage,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    w_px: f64,
    h_px: f64,
) -> Result<(RgbImage, AffineTransform2D)> {
    ensure!(
        [p0.0, p0.1, p1.0, p1.1, p2.0, p2.1, w_px, h_px]
            .into_iter()
            .all(f64::is_finite),
        "affine warp coordinates must be finite"
    );
    ensure!(
        w_px > 0.0 && h_px > 0.0,
        "affine warp requires positive output dimensions"
    );
    let dx1 = p1.0 - p0.0;
    let dy1 = p1.1 - p0.1;
    let dx2 = p2.0 - p0.0;
    let dy2 = p2.1 - p0.1;
    let determinant = dx1 * dy2 - dx2 * dy1;
    ensure!(
        determinant.is_finite() && determinant.abs() > 1e-12,
        "affine warp points are collinear"
    );
    let a = w_px * dy2 / determinant;
    let c = -w_px * dx2 / determinant;
    let b = -h_px * dy1 / determinant;
    let d = h_px * dx1 / determinant;
    let transform = AffineTransform2D {
        a,
        b,
        c,
        d,
        e: -(a * p0.0 + c * p0.1),
        f: -(b * p0.0 + d * p0.1),
    };
    let width = w_px.trunc().max(1.0) as u32;
    let height = h_px.trunc().max(1.0) as u32;
    let warped = warp_affine_with_transform(image, &transform, width, height)?;
    Ok((warped, transform))
}

/// Apply the inverse of a forward warp transform to a rotated rectangle,
/// matching Java `AffineUnwarp.transformRotatedRect`.
pub fn unwarp_rotated_rect(
    transform: &AffineTransform2D,
    rect: DetectedRotatedRect,
) -> Result<DetectedRotatedRect> {
    ensure_finite_rect(&rect, "rotated rect")?;
    let inverse = transform.inverse()?;
    let corners = rect.corners();
    let transformed: Vec<(f64, f64)> = corners
        .iter()
        .map(|point| inverse.apply(point.x, point.y))
        .collect();
    let distance = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let center = (
        (transformed[0].0 + transformed[2].0) / 2.0,
        (transformed[0].1 + transformed[2].1) / 2.0,
    );
    let width = distance(transformed[2], transformed[1]);
    let height = distance(transformed[1], transformed[0]);
    let angle =
        if distance(transformed[0], transformed[1]) > distance(transformed[1], transformed[2]) {
            (transformed[1].1 - transformed[0].1)
                .atan2(transformed[1].0 - transformed[0].0)
                .to_degrees()
                + 90.0
        } else {
            (transformed[2].1 - transformed[1].1)
                .atan2(transformed[2].0 - transformed[1].0)
                .to_degrees()
        };
    Ok(DetectedRotatedRect {
        x: center.0,
        y: center.1,
        width,
        height,
        angle,
    })
}

/// Apply the inverse of a forward warp transform to a circle, matching Java
/// `AffineUnwarp.transformCircle`.
pub fn unwarp_circle(
    transform: &AffineTransform2D,
    circle: DetectedCircle,
) -> Result<DetectedCircle> {
    ensure!(
        circle.x.is_finite() && circle.y.is_finite() && circle.diameter.is_finite(),
        "circle coordinates must be finite"
    );
    let inverse = transform.inverse()?;
    let center = inverse.apply(circle.x, circle.y);
    let horizontal = inverse.apply(circle.x + circle.diameter, circle.y);
    let vertical = inverse.apply(circle.x, circle.y + circle.diameter);
    let distance = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let diameter = (distance(horizontal, center) + distance(vertical, center)) / 2.0;
    Ok(DetectedCircle {
        x: center.0,
        y: center.1,
        diameter,
    })
}

fn ensure_positive_rect(rect: &DetectedRotatedRect, name: &str) -> Result<()> {
    ensure_finite_rect(rect, name)?;
    ensure!(
        rect.width > 0.0 && rect.height > 0.0,
        "{name} dimensions must be positive"
    );
    Ok(())
}

fn ensure_finite_rect(rect: &DetectedRotatedRect, name: &str) -> Result<()> {
    ensure!(
        [rect.x, rect.y, rect.width, rect.height, rect.angle]
            .into_iter()
            .all(f64::is_finite),
        "{name} coordinates must be finite"
    );
    Ok(())
}

fn bounding_rect(rect: &DetectedRotatedRect) -> (i32, i32, u32, u32) {
    let corners = rect.corners();
    let min_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let max_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    let min_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f64::INFINITY, f64::min)
        .floor();
    let max_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil();
    // OpenCV 4.5.5 RotatedRect::boundingRect returns the inclusive union-pixel
    // extent from floor(min) through ceil(max).
    let width = (max_x - min_x + 1.0).max(1.0) as u32;
    let height = (max_y - min_y + 1.0).max(1.0) as u32;
    (min_x as i32, min_y as i32, width, height)
}

fn rotation_matrix(center_x: f64, center_y: f64, degrees: f64) -> AffineTransform2D {
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    let alpha = cos;
    let beta = sin;
    AffineTransform2D {
        a: alpha,
        b: -beta,
        c: beta,
        d: alpha,
        e: (1.0 - alpha) * center_x - beta * center_y,
        f: beta * center_x + (1.0 - alpha) * center_y,
    }
}

fn rotate_image_about_rect(
    image: &RgbImage,
    rect: DetectedRotatedRect,
    degrees: f64,
) -> Result<(RgbImage, DetectedRotatedRect)> {
    ensure_finite_rect(&rect, "rotation rect")?;
    ensure!(degrees.is_finite(), "rotation angle must be finite");
    let mut rotated = rect;
    rotated.angle -= degrees;
    let (_bx, _by, output_width, output_height) = bounding_rect(&rotated);
    ensure!(
        output_width > 0 && output_height > 0,
        "rotated rectangle has an empty bounding box"
    );
    let mut transform = rotation_matrix(rect.x, rect.y, degrees);
    transform.e += f64::from(output_width) / 2.0 - rect.x;
    transform.f += f64::from(output_height) / 2.0 - rect.y;
    let output = warp_affine_with_transform(image, &transform, output_width, output_height)?;
    rotated.x = f64::from(output_width) / 2.0;
    rotated.y = f64::from(output_height) / 2.0;
    Ok((output, rotated))
}

fn crop_rect_sub_pix(
    image: &RgbImage,
    center_x: f64,
    center_y: f64,
    width: u32,
    height: u32,
) -> Result<RgbImage> {
    ensure!(width > 0 && height > 0, "crop dimensions must be positive");
    ensure!(
        center_x.is_finite() && center_y.is_finite(),
        "crop center must be finite"
    );
    let start_x = center_x - (f64::from(width) - 1.0) / 2.0;
    let start_y = center_y - (f64::from(height) - 1.0) / 2.0;
    let mut output = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let pixel = sample_bilinear(
                image,
                start_x + f64::from(x),
                start_y + f64::from(y),
                BorderMode::Replicate,
            );
            output.put_pixel(x, y, Rgb(pixel));
        }
    }
    Ok(output)
}

fn rotate_90_clockwise(image: &RgbImage) -> RgbImage {
    // Matches OpenCV `Core.flip(image.t(), dst, 1)`.
    let (width, height) = image.dimensions();
    let mut output = RgbImage::new(height, width);
    for y in 0..height {
        for x in 0..width {
            let pixel = *image.get_pixel(x, y);
            output.put_pixel(height - 1 - y, x, pixel);
        }
    }
    output
}

fn warp_affine_with_transform(
    image: &RgbImage,
    transform: &AffineTransform2D,
    width: u32,
    height: u32,
) -> Result<RgbImage> {
    ensure!(width > 0 && height > 0, "warp output size must be positive");
    let inverse = transform.inverse()?;
    let mut output = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let (source_x, source_y) = inverse.apply(f64::from(x), f64::from(y));
            let pixel = sample_bilinear(image, source_x, source_y, BorderMode::Zero);
            output.put_pixel(x, y, Rgb(pixel));
        }
    }
    Ok(output)
}

enum BorderMode {
    Zero,
    Replicate,
}

fn sample_bilinear(image: &RgbImage, x: f64, y: f64, mode: BorderMode) -> [u8; 3] {
    if !x.is_finite() || !y.is_finite() {
        return [0, 0, 0];
    }
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let ix = x0 as i64;
    let iy = y0 as i64;
    let mut result = [0.0f64; 3];
    let weights = [
        (ix, iy, (1.0 - fx) * (1.0 - fy)),
        (ix + 1, iy, fx * (1.0 - fy)),
        (ix, iy + 1, (1.0 - fx) * fy),
        (ix + 1, iy + 1, fx * fy),
    ];
    for (px, py, weight) in weights {
        if weight == 0.0 {
            continue;
        }
        let sample = sample_pixel(image, px, py, &mode);
        for channel in 0..3 {
            result[channel] += sample[channel] * weight;
        }
    }
    result.map(|value| value.round().clamp(0.0, 255.0) as u8)
}

fn sample_pixel(image: &RgbImage, x: i64, y: i64, mode: &BorderMode) -> [f64; 3] {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return [0.0; 3];
    }
    let (x, y) = match mode {
        BorderMode::Zero => {
            if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
                return [0.0; 3];
            }
            (x, y)
        }
        BorderMode::Replicate => (
            x.clamp(0, i64::from(width) - 1),
            y.clamp(0, i64::from(height) - 1),
        ),
    };
    let pixel = image.get_pixel(x as u32, y as u32);
    [
        f64::from(pixel.0[0]),
        f64::from(pixel.0[1]),
        f64::from(pixel.0[2]),
    ]
}
