//! Pure-Rust execution of a practical subset of OpenPnP vision pipeline stages.
//!
//! The port works on the existing RGB frame type and does not link OpenCV.
//! Stages whose Java implementation needs OpenCV detectors, models, scripting
//! or machine access are rejected with an explicit error instead of succeeding
//! silently. Disabled stages are skipped.

use std::collections::{HashMap, VecDeque};

use anyhow::{Context, Result, bail, ensure};
use image::{Rgb, RgbImage};

use crate::model::{CvPipeline, CvStage, PipelineColor, PipelineValue};
use crate::vision::pipeline::{StageExecutionSupport, apply_stage_defaults, stage_descriptor};

/// Fully qualified Java classes with a native Rust executor.
pub const EXECUTABLE_STAGE_CLASSES: &[&str] = &[
    "org.openpnp.vision.pipeline.stages.BlurGaussian",
    "org.openpnp.vision.pipeline.stages.BlurMedian",
    "org.openpnp.vision.pipeline.stages.ConvertColor",
    "org.openpnp.vision.pipeline.stages.DetectCirclesHough",
    "org.openpnp.vision.pipeline.stages.DetectEdgesLaplacian",
    "org.openpnp.vision.pipeline.stages.DetectEdgesRobertsCross",
    "org.openpnp.vision.pipeline.stages.DetectLinesHough",
    "org.openpnp.vision.pipeline.stages.DrawCircles",
    "org.openpnp.vision.pipeline.stages.DrawContours",
    "org.openpnp.vision.pipeline.stages.DrawImageCenter",
    "org.openpnp.vision.pipeline.stages.FilterContours",
    "org.openpnp.vision.pipeline.stages.FindContours",
    "org.openpnp.vision.pipeline.stages.HistogramEqualize",
    "org.openpnp.vision.pipeline.stages.MaskCircle",
    "org.openpnp.vision.pipeline.stages.MaskHsv",
    "org.openpnp.vision.pipeline.stages.MaskPolygon",
    "org.openpnp.vision.pipeline.stages.MaskRectangle",
    "org.openpnp.vision.pipeline.stages.Normalize",
    "org.openpnp.vision.pipeline.stages.Rotate",
    "org.openpnp.vision.pipeline.stages.SetColor",
    "org.openpnp.vision.pipeline.stages.Threshold",
    "org.openpnp.vision.pipeline.stages.ThresholdAdaptive",
];

/// A point in image pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImagePoint {
    pub x: f64,
    pub y: f64,
}

/// One detected contour from `FindContours` or `FilterContours`.
#[derive(Clone, Debug, PartialEq)]
pub struct DetectedContour {
    pub points: Vec<ImagePoint>,
    /// Polygon area in square pixels (always non-negative).
    pub area: f64,
    /// True when the contour encloses a hole in the foreground.
    pub is_hole: bool,
}

impl DetectedContour {
    /// Axis-aligned bounds as `(min_x, min_y, max_x, max_y)`.
    pub fn bounding_box(&self) -> Option<(f64, f64, f64, f64)> {
        let first = self.points.first()?;
        let mut bounds = (first.x, first.y, first.x, first.y);
        for point in &self.points[1..] {
            bounds.0 = bounds.0.min(point.x);
            bounds.1 = bounds.1.min(point.y);
            bounds.2 = bounds.2.max(point.x);
            bounds.3 = bounds.3.max(point.y);
        }
        Some(bounds)
    }

    /// Closed perimeter length in pixels.
    pub fn perimeter(&self) -> f64 {
        if self.points.len() < 2 {
            return 0.0;
        }
        let mut length = 0.0;
        for index in 0..self.points.len() {
            let a = self.points[index];
            let b = self.points[(index + 1) % self.points.len()];
            length += (a.x - b.x).hypot(a.y - b.y);
        }
        length
    }
}

/// A detected circle, matching Java `Result.Circle` semantics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedCircle {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
}

/// One detected line segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl DetectedLine {
    pub fn length(&self) -> f64 {
        (self.x2 - self.x1).hypot(self.y2 - self.y1)
    }
}

/// Stage result data stored under the stage name.
#[derive(Clone, Debug, PartialEq)]
pub enum PipelineStageResult {
    Contours(Vec<DetectedContour>),
    Circles(Vec<DetectedCircle>),
    Lines(Vec<DetectedLine>),
}

impl PipelineStageResult {
    pub fn contours(&self) -> Option<&[DetectedContour]> {
        match self {
            Self::Contours(contours) => Some(contours),
            _ => None,
        }
    }

    pub fn circles(&self) -> Option<&[DetectedCircle]> {
        match self {
            Self::Circles(circles) => Some(circles),
            _ => None,
        }
    }

    pub fn lines(&self) -> Option<&[DetectedLine]> {
        match self {
            Self::Lines(lines) => Some(lines),
            _ => None,
        }
    }
}

/// Output of one pipeline run.
#[derive(Clone, Debug)]
pub struct PipelineExecutionOutput {
    pub image: RgbImage,
    /// Enabled stages that ran, in pipeline order.
    pub completed_stages: Vec<String>,
    /// Disabled stages that were skipped, in pipeline order.
    pub skipped_stages: Vec<String>,
    /// Non-fatal model validation warnings, such as unknown properties.
    pub warnings: Vec<String>,
    /// Detector results keyed by stage name.
    pub results: HashMap<String, PipelineStageResult>,
}

impl PipelineExecutionOutput {
    /// Return the detector/result data saved by `stage_name`.
    pub fn result(&self, stage_name: &str) -> Option<&PipelineStageResult> {
        self.results.get(stage_name)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ImageFormat {
    Color,
    Gray,
}

/// True when the class has a native pure-Rust executor.
pub fn is_stage_executable(class_name: &str) -> bool {
    let short = class_name.rsplit('.').next().unwrap_or(class_name);
    EXECUTABLE_STAGE_CLASSES
        .iter()
        .any(|class| class.rsplit('.').next() == Some(short))
}

/// Run a saved pipeline on an RGB frame.
///
/// Disabled stages are skipped. Every enabled stage must be supported by this
/// module; use [`is_stage_executable`] to check a pipeline before running it.
pub fn execute_pipeline(pipeline: &CvPipeline, image: RgbImage) -> Result<PipelineExecutionOutput> {
    pipeline.validate().context("invalid vision pipeline")?;
    ensure!(
        image.width() > 0 && image.height() > 0,
        "pipeline input image is empty"
    );
    let mut state = ExecutionState {
        image,
        format: ImageFormat::Color,
        completed_stages: Vec::new(),
        skipped_stages: Vec::new(),
        results: HashMap::new(),
    };
    let mut warnings = Vec::new();
    for saved in &pipeline.stages {
        if !saved.enabled {
            state.skipped_stages.push(saved.name.clone());
            continue;
        }
        let mut stage = saved.clone();
        apply_stage_defaults(&mut stage)?;
        if let Some(descriptor) = stage_descriptor(&stage.class_name) {
            for property in &stage.properties {
                if descriptor.property(&property.name).is_none() {
                    warnings.push(format!(
                        "stage {} ({}): unknown property {:?} was preserved",
                        stage.name,
                        short_name(&stage.class_name),
                        property.name
                    ));
                }
            }
        }
        execute_stage(&stage, &mut state)
            .with_context(|| format!("stage {} ({})", stage.name, short_name(&stage.class_name)))?;
        state.completed_stages.push(saved.name.clone());
    }
    Ok(PipelineExecutionOutput {
        image: state.image,
        completed_stages: state.completed_stages,
        skipped_stages: state.skipped_stages,
        warnings,
        results: state.results,
    })
}

struct ExecutionState {
    image: RgbImage,
    format: ImageFormat,
    completed_stages: Vec<String>,
    skipped_stages: Vec<String>,
    results: HashMap<String, PipelineStageResult>,
}

fn execute_stage(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let short = short_name(&stage.class_name);
    match short {
        "ConvertColor" => convert_color(stage, state),
        "Threshold" => threshold(stage, state),
        "ThresholdAdaptive" => threshold_adaptive(stage, state),
        "BlurGaussian" => blur_gaussian(stage, state),
        "BlurMedian" => blur_median(stage, state),
        "MaskCircle" => mask_circle(stage, state),
        "MaskPolygon" => mask_polygon(stage, state),
        "MaskRectangle" => mask_rectangle(stage, state),
        "MaskHsv" => mask_hsv(stage, state),
        "SetColor" => set_color(stage, state),
        "Normalize" => normalize(stage, state),
        "Rotate" => rotate(stage, state),
        "DrawImageCenter" => draw_image_center(stage, state),
        "HistogramEqualize" => histogram_equalize(stage, state),
        "DetectEdgesRobertsCross" => detect_edges_roberts_cross(state),
        "DetectEdgesLaplacian" => detect_edges_laplacian(state),
        "FindContours" => find_contours(stage, state),
        "FilterContours" => filter_contours(stage, state),
        "DetectCirclesHough" => detect_circles_hough(stage, state),
        "DetectLinesHough" => detect_lines_hough(stage, state),
        "DrawContours" => draw_contours(stage, state),
        "DrawCircles" => draw_circles(stage, state),
        _ => {
            let reason = stage_descriptor(&stage.class_name)
                .map(|descriptor| match descriptor.execution {
                    StageExecutionSupport::Ported => "native executor not selected",
                    support => support.reason(),
                })
                .unwrap_or("unknown stage class; a custom Rust executor is required");
            bail!("stage execution is not ported in Rust for {short}: {reason}")
        }
    }
}

fn short_name(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn convert_color(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let conversion = string_property(stage, "conversion")?.unwrap_or_else(|| "Bgr2Gray".to_owned());
    match conversion.as_str() {
        "Bgr2Gray" | "Rgb2Gray" => {
            for pixel in state.image.pixels_mut() {
                let gray = luminance(pixel.0);
                *pixel = Rgb([gray, gray, gray]);
            }
            state.format = ImageFormat::Gray;
        }
        "Gray2Bgr" | "Gray2Rgb" => {
            for pixel in state.image.pixels_mut() {
                let gray = pixel.0[0];
                *pixel = Rgb([gray, gray, gray]);
            }
            state.format = ImageFormat::Color;
        }
        other => {
            ensure!(
                matches!(
                    other,
                    "Bgr2Gray"
                        | "Rgb2Gray"
                        | "Gray2Bgr"
                        | "Gray2Rgb"
                        | "Bgr2Hls"
                        | "Hls2Bgr"
                        | "Bgr2HlsFull"
                        | "Hls2BgrFull"
                        | "Bgr2Hsv"
                        | "Hsv2Bgr"
                        | "Bgr2HsvFull"
                        | "Hsv2BgrFull"
                ),
                "unknown ConvertColor conversion {other:?}"
            );
            bail!(
                "ConvertColor conversion {other:?} is not ported in Rust; supported conversions are Bgr2Gray, Rgb2Gray, Gray2Bgr and Gray2Rgb"
            );
        }
    }
    Ok(())
}

fn threshold(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let threshold = int_property(stage, "threshold")?.unwrap_or(100);
    let auto = bool_property(stage, "auto")?.unwrap_or(false);
    let invert = bool_property(stage, "invert")?.unwrap_or(false);
    if auto {
        let threshold = i64::from(otsu_threshold(&state.image));
        for pixel in state.image.pixels_mut() {
            let value = if (i64::from(luminance(pixel.0)) > threshold) ^ invert {
                255
            } else {
                0
            };
            *pixel = Rgb([value, value, value]);
        }
        state.format = ImageFormat::Gray;
    } else {
        for pixel in state.image.pixels_mut() {
            for channel in &mut pixel.0 {
                let on = (i64::from(*channel) > threshold) ^ invert;
                *channel = if on { 255 } else { 0 };
            }
        }
    }
    Ok(())
}

fn threshold_adaptive(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let method = string_property(stage, "adaptiveMethod")?.unwrap_or_else(|| "Mean".to_owned());
    ensure!(
        matches!(method.as_str(), "Mean" | "Gaussian"),
        "unknown adaptiveMethod {method:?}; expected Mean or Gaussian"
    );
    let invert = bool_property(stage, "invert")?.unwrap_or(false);
    let block_size = int_property(stage, "blockSize")?.unwrap_or(127);
    ensure!(
        block_size >= 3 && block_size % 2 == 1,
        "blockSize must be an odd integer >= 3, got {block_size}"
    );
    let c_parm = int_property(stage, "cParm")?.unwrap_or(80);
    let block_size = block_size as usize;
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    let mut output = state.image.clone();
    for channel in 0..3 {
        let source: Vec<f64> = state
            .image
            .pixels()
            .map(|pixel| f64::from(pixel.0[channel]))
            .collect();
        let local = match method.as_str() {
            "Mean" => box_blur_channel(&source, w, h, block_size, Border::Replicate),
            _ => {
                let kernel = gaussian_kernel(block_size);
                let horizontal = convolve_horizontal(&source, w, h, &kernel, Border::Replicate);
                convolve_vertical(&horizontal, w, h, &kernel, Border::Replicate)
            }
        };
        for (index, pixel) in output.pixels_mut().enumerate() {
            let above = f64::from(pixel.0[channel]) > local[index] - c_parm as f64;
            let value = if above ^ invert { 255 } else { 0 };
            pixel.0[channel] = value;
        }
    }
    state.image = output;
    Ok(())
}

fn blur_gaussian(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let kernel_size = int_property(stage, "kernelSize")?.unwrap_or(3);
    ensure!(
        kernel_size >= 3 && kernel_size % 2 == 1,
        "kernelSize must be an odd integer >= 3, got {kernel_size}"
    );
    let kernel = gaussian_kernel(kernel_size as usize);
    let mut output = state.image.clone();
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    for channel in 0..3 {
        let source: Vec<f64> = state
            .image
            .pixels()
            .map(|pixel| f64::from(pixel.0[channel]))
            .collect();
        let horizontal = convolve_horizontal(&source, w, h, &kernel, Border::Reflect101);
        let blurred = convolve_vertical(&horizontal, w, h, &kernel, Border::Reflect101);
        for (pixel, value) in output.pixels_mut().zip(blurred) {
            pixel.0[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
    state.image = output;
    Ok(())
}

fn blur_median(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let kernel_size = int_property(stage, "kernelSize")?.unwrap_or(3);
    ensure!(
        kernel_size >= 3 && kernel_size % 2 == 1,
        "kernelSize must be an odd integer >= 3, got {kernel_size}"
    );
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    let radius = (kernel_size as usize) / 2;
    let mut output = state.image.clone();
    let mut values = Vec::with_capacity((kernel_size as usize).pow(2));
    for y in 0..h {
        for x in 0..w {
            for channel in 0..3 {
                values.clear();
                for dy in 0..=2 * radius {
                    let sy = reflect101(y as i64 + dy as i64 - radius as i64, h);
                    for dx in 0..=2 * radius {
                        let sx = reflect101(x as i64 + dx as i64 - radius as i64, w);
                        values.push(state.image.get_pixel(sx as u32, sy as u32).0[channel]);
                    }
                }
                values.sort_unstable();
                output.get_pixel_mut(x as u32, y as u32).0[channel] = values[values.len() / 2];
            }
        }
    }
    state.image = output;
    Ok(())
}

fn mask_circle(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let diameter = int_property(stage, "diameter")?.unwrap_or(100);
    let (width, height) = state.image.dimensions();
    let cx = f64::from(width) * 0.5;
    let cy = f64::from(height) * 0.5;
    let radius = diameter.unsigned_abs() as f64 * 0.5;
    for y in 0..height {
        for x in 0..width {
            let inside = diameter != 0
                && (f64::from(x) - cx).powi(2) + (f64::from(y) - cy).powi(2) <= radius * radius;
            let keep = if diameter < 0 { !inside } else { inside };
            if !keep {
                *state.image.get_pixel_mut(x, y) = Rgb([0, 0, 0]);
            }
        }
    }
    Ok(())
}

fn mask_polygon(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let shapes = string_property(stage, "shapes")?.context("requires property \"shapes\"")?;
    let inverted = bool_property(stage, "inverted")?.unwrap_or(false);
    let color = color_property(stage, "color")?.unwrap_or(PipelineColor {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    });
    let shapes = parse_shapes(&shapes);
    let (width, height) = state.image.dimensions();
    for y in 0..height {
        for x in 0..width {
            let inside = shapes
                .iter()
                .any(|shape| shape.contains(f64::from(x), f64::from(y)));
            let keep = inside ^ inverted;
            if !keep {
                *state.image.get_pixel_mut(x, y) = Rgb([color.r, color.g, color.b]);
            }
        }
    }
    Ok(())
}

fn set_color(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let color = color_property(stage, "color")?.unwrap_or(PipelineColor {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    });
    for pixel in state.image.pixels_mut() {
        *pixel = Rgb([color.r, color.g, color.b]);
    }
    Ok(())
}

fn normalize(_stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    match state.format {
        ImageFormat::Gray => {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for pixel in state.image.pixels() {
                let value = f64::from(pixel.0[0]);
                min = min.min(value);
                max = max.max(value);
            }
            let range = max - min;
            for pixel in state.image.pixels_mut() {
                let value = if range > 0.0 {
                    ((f64::from(pixel.0[0]) - min) * 255.0 / range).round() as u8
                } else {
                    0
                };
                *pixel = Rgb([value, value, value]);
            }
        }
        ImageFormat::Color => {
            for pixel in state.image.pixels_mut() {
                let [r, g, b] = pixel.0.map(f64::from);
                let sum = r + g + b;
                if sum != 0.0 {
                    pixel.0 = [
                        (r / sum * 255.0).round().clamp(0.0, 255.0) as u8,
                        (g / sum * 255.0).round().clamp(0.0, 255.0) as u8,
                        (b / sum * 255.0).round().clamp(0.0, 255.0) as u8,
                    ];
                }
            }
        }
    }
    Ok(())
}

fn rotate(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let degrees = number_property(stage, "degrees")?.unwrap_or(0.0);
    ensure!(degrees.is_finite(), "degrees must be finite");
    if degrees == 0.0 {
        return Ok(());
    }
    let frame = &state.image;
    let (width, height) = frame.dimensions();
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
    let rx = cx * cos.abs() + cy * sin.abs();
    let ry = cx * sin.abs() + cy * cos.abs();
    let out_width = ((cx + rx).ceil() - (cx - rx).floor()) as u32 + 1;
    let out_height = ((cy + ry).ceil() - (cy - ry).floor()) as u32 + 1;
    ensure!(
        out_width <= 8192 && out_height <= 8192,
        "rotated image exceeds 8192 pixels"
    );
    let rotated = RgbImage::from_fn(out_width, out_height, |x, y| {
        let dx = f64::from(x) - f64::from(out_width) / 2.0;
        let dy = f64::from(y) - f64::from(out_height) / 2.0;
        bilinear(frame, cx + cos * dx - sin * dy, cy + sin * dx + cos * dy)
    });
    state.image = rotated;
    Ok(())
}

fn draw_image_center(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let show = bool_property(stage, "showImageCenter")?.unwrap_or(true);
    if !show {
        return Ok(());
    }
    let color = match color_property(stage, "color")? {
        Some(color) => [color.r, color.g, color.b],
        None => indexed_color(0),
    };
    let thickness = int_property(stage, "thickness")?.unwrap_or(2).max(1);
    let size = int_property(stage, "size")?.unwrap_or(40);
    let (width, height) = state.image.dimensions();
    let cx = (width / 2) as i64;
    let cy = (height / 2) as i64;
    // Java integer division truncates toward zero, so a negative size mirrors
    // the line endpoints around the center.
    let half = (size.unsigned_abs() / 2) as i64;
    for x in (cx - half)..=(cx + half) {
        draw_mark(&mut state.image, x, cy, thickness, color);
    }
    for y in (cy - half)..=(cy + half) {
        draw_mark(&mut state.image, cx, y, thickness, color);
    }
    Ok(())
}

fn draw_mark(image: &mut RgbImage, x: i64, y: i64, thickness: i64, color: [u8; 3]) {
    let thickness = thickness.max(1);
    let low = -(thickness / 2);
    let high = (thickness - 1) / 2;
    for dy in low..=high {
        for dx in low..=high {
            let px = x + dx;
            let py = y + dy;
            if px >= 0 && py >= 0 && px < i64::from(image.width()) && py < i64::from(image.height())
            {
                *image.get_pixel_mut(px as u32, py as u32) = Rgb(color);
            }
        }
    }
}

fn property_any_value<'a>(stage: &'a CvStage, names: &[&str]) -> Option<&'a PipelineValue> {
    names.iter().find_map(|name| stage.property_value(name))
}

fn has_any_property(stage: &CvStage, names: &[&str]) -> bool {
    property_any_value(stage, names).is_some()
}

fn string_property_any(stage: &CvStage, names: &[&str]) -> Result<Option<String>> {
    match property_any_value(stage, names) {
        None => Ok(None),
        Some(PipelineValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => bail!("property {:?} must be a string", names[0]),
    }
}

fn int_property_any(stage: &CvStage, names: &[&str]) -> Result<Option<i64>> {
    match property_any_value(stage, names) {
        None => Ok(None),
        Some(PipelineValue::Integer(value)) => Ok(Some(*value)),
        Some(PipelineValue::Number(value))
            if value.is_finite()
                && value.fract() == 0.0
                && *value >= i64::MIN as f64
                && *value <= i64::MAX as f64 =>
        {
            Ok(Some(*value as i64))
        }
        Some(_) => bail!("property {:?} must be an integer", names[0]),
    }
}

fn number_property_any(stage: &CvStage, names: &[&str]) -> Result<Option<f64>> {
    let value = match property_any_value(stage, names) {
        None => return Ok(None),
        Some(PipelineValue::Integer(value)) => *value as f64,
        Some(PipelineValue::Number(value)) if value.is_finite() => *value,
        Some(_) => bail!("property {:?} must be a finite number", names[0]),
    };
    ensure!(value.is_finite(), "property {:?} must be finite", names[0]);
    Ok(Some(value))
}

fn bool_property_any(stage: &CvStage, names: &[&str]) -> Result<Option<bool>> {
    match property_any_value(stage, names) {
        None => Ok(None),
        Some(PipelineValue::Boolean(value)) => Ok(Some(*value)),
        Some(_) => bail!("property {:?} must be a boolean", names[0]),
    }
}

fn mask_rectangle(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let width = int_property_any(stage, &["width"])?.unwrap_or(100);
    let height = int_property_any(stage, &["height"])?.unwrap_or(100);
    let (image_width, image_height) = state.image.dimensions();
    let center_x = i64::from(image_width) / 2;
    let center_y = i64::from(image_height) / 2;
    let low_x = center_x - width / 2;
    let high_x = center_x + width / 2;
    let low_y = center_y - height / 2;
    let high_y = center_y + height / 2;
    let (min_x, max_x) = (low_x.min(high_x), low_x.max(high_x));
    let (min_y, max_y) = (low_y.min(high_y), low_y.max(high_y));
    let draw_rectangle = width != 0 && height != 0;
    let invert = width.saturating_mul(height) < 0;
    for y in 0..image_height {
        for x in 0..image_width {
            let ix = i64::from(x);
            let iy = i64::from(y);
            let inside_rectangle =
                draw_rectangle && ix >= min_x && ix <= max_x && iy >= min_y && iy <= max_y;
            let keep = inside_rectangle ^ invert;
            if !keep {
                *state.image.get_pixel_mut(x, y) = Rgb([0, 0, 0]);
            }
        }
    }
    Ok(())
}

fn mask_hsv(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let auto = bool_property_any(stage, &["auto"])?.unwrap_or(false);
    ensure!(
        !auto,
        "MaskHsv auto histogram adjustment is not ported in Rust; set auto=false"
    );
    let fraction =
        number_property_any(stage, &["fraction-to-mask", "fractionToMask"])?.unwrap_or(0.0);
    ensure!(
        (0.0..=1.0).contains(&fraction),
        "fractionToMask must be between 0.0 and 1.0, got {fraction}"
    );
    let channel = |value: i64, name: &str| -> Result<i64> {
        ensure!(
            (0..=255).contains(&value),
            "{name} must be between 0 and 255, got {value}"
        );
        Ok(value)
    };
    let mut hue_min = channel(
        int_property_any(stage, &["hue-min", "hueMin"])?.unwrap_or(31),
        "hueMin",
    )?;
    let mut hue_max = channel(
        int_property_any(stage, &["hue-max", "hueMax"])?.unwrap_or(116),
        "hueMax",
    )?;
    let saturation_min = channel(
        int_property_any(stage, &["saturation-min", "saturationMin"])?.unwrap_or(0),
        "saturationMin",
    )?;
    let saturation_max = channel(
        int_property_any(stage, &["saturation-max", "saturationMax"])?.unwrap_or(255),
        "saturationMax",
    )?;
    let value_min = channel(
        int_property_any(stage, &["value-min", "valueMin"])?.unwrap_or(0),
        "valueMin",
    )?;
    let value_max = channel(
        int_property_any(stage, &["value-max", "valueMax"])?.unwrap_or(255),
        "valueMax",
    )?;
    let soft_edge = int_property_any(stage, &["soft-edge", "softEdge"])?.unwrap_or(0);
    ensure!(
        soft_edge >= 0,
        "softEdge must not be negative, got {soft_edge}"
    );
    let soft_factor = number_property_any(stage, &["soft-factor", "softFactor"])?.unwrap_or(1.0);
    ensure!(
        (0.0..=1.0).contains(&soft_factor),
        "softFactor must be between 0.0 and 1.0, got {soft_factor}"
    );
    ensure!(
        soft_edge == 0 && soft_factor == 1.0,
        "MaskHsv soft edge/factor is not ported in Rust; set softEdge=0 and softFactor=1.0"
    );
    let _property_name = string_property_any(stage, &["property-name", "propertyName"])?;
    let invert = if has_any_property(stage, &["invert"]) {
        bool_property_any(stage, &["invert"])?.unwrap_or(false)
    } else {
        // Java's @Commit migration: an old-format stage without an invert flag
        // and with hueMin > hueMax swaps the limits and sets invert=true.
        if hue_min > hue_max {
            std::mem::swap(&mut hue_min, &mut hue_max);
            true
        } else {
            false
        }
    };
    let binary_mask = bool_property_any(stage, &["binary-mask", "binaryMask"])?.unwrap_or(false);
    let source = state.image.clone();
    let (width, height) = source.dimensions();
    for y in 0..height {
        for x in 0..width {
            let pixel = source.get_pixel(x, y).0;
            let (hue, saturation, value) = rgb_to_hsv_full(pixel);
            let hue_in_range = if hue_min <= hue_max {
                (hue_min as u8..=hue_max as u8).contains(&hue)
            } else {
                hue >= hue_min as u8 || hue <= hue_max as u8
            };
            let in_range = hue_in_range
                && (saturation_min as u8..=saturation_max as u8).contains(&saturation)
                && (value_min as u8..=value_max as u8).contains(&value);
            let keep = if invert { in_range } else { !in_range };
            let output = if binary_mask {
                if keep { [255, 255, 255] } else { [0, 0, 0] }
            } else if keep {
                pixel
            } else {
                [0, 0, 0]
            };
            *state.image.get_pixel_mut(x, y) = Rgb(output);
        }
    }
    if binary_mask {
        state.format = ImageFormat::Gray;
    }
    Ok(())
}

fn rgb_to_hsv_full([red, green, blue]: [u8; 3]) -> (u8, u8, u8) {
    let (r, g, b) = (f64::from(red), f64::from(green), f64::from(blue));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta == 0.0 {
        return (0, 0, max.round() as u8);
    }
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let hue = (hue.rem_euclid(360.0) * 255.0 / 360.0).round() as u8;
    let saturation = (delta * 255.0 / max).round().clamp(0.0, 255.0) as u8;
    (hue, saturation, max.round() as u8)
}

fn histogram_equalize(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let selection = string_property_any(stage, &["channels-to-equalize", "channelsToEqualize"])?
        .unwrap_or_else(|| "All".to_owned());
    let selected = match selection.as_str() {
        "First" => [true, false, false],
        "Second" => [false, true, false],
        "Third" => [false, false, true],
        "FirstAndSecond" => [true, true, false],
        "FirstAndThird" => [true, false, true],
        "SecondAndThird" => [false, true, true],
        "All" => [true, true, true],
        other => bail!(
            "unknown channelsToEqualize {other:?}; expected First, Second, Third, FirstAndSecond, FirstAndThird, SecondAndThird, or All"
        ),
    };
    if state.format == ImageFormat::Gray {
        equalize_channel(&mut state.image, 0, true);
    } else {
        for (channel, selected) in selected.into_iter().enumerate() {
            if selected {
                equalize_channel(&mut state.image, channel, false);
            }
        }
    }
    Ok(())
}

fn equalize_channel(image: &mut RgbImage, channel: usize, replicate_gray: bool) {
    let total = u64::from(image.width()) * u64::from(image.height());
    if total == 0 {
        return;
    }
    let mut histogram = [0u64; 256];
    for pixel in image.pixels() {
        let source_channel = if replicate_gray { 0 } else { channel };
        histogram[usize::from(pixel.0[source_channel])] += 1;
    }
    let mut cumulative = [0u64; 256];
    let mut running = 0;
    for value in 0..256 {
        running += histogram[value];
        cumulative[value] = running;
    }
    let cdf_min = cumulative
        .iter()
        .copied()
        .find(|value| *value > 0)
        .unwrap_or(0);
    let denominator = total.saturating_sub(cdf_min);
    let mut lookup = [0u8; 256];
    for value in 0..256 {
        lookup[value] = if denominator == 0 {
            value as u8
        } else {
            ((cumulative[value].saturating_sub(cdf_min) as f64 / denominator as f64) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8
        };
    }
    for pixel in image.pixels_mut() {
        if replicate_gray {
            let mapped = lookup[usize::from(pixel.0[0])];
            pixel.0 = [mapped, mapped, mapped];
        } else {
            pixel.0[channel] = lookup[usize::from(pixel.0[channel])];
        }
    }
}

fn detect_edges_roberts_cross(state: &mut ExecutionState) -> Result<()> {
    let source = state.image.clone();
    let (width, height) = source.dimensions();
    let (w, h) = (width as usize, height as usize);
    let mut output = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let mut channels = [0u8; 3];
            for (channel, value) in channels.iter_mut().enumerate() {
                let sample = |dx: i64, dy: i64| -> i32 {
                    let sx = border_index(i64::from(x) + dx, w, Border::Replicate) as u32;
                    let sy = border_index(i64::from(y) + dy, h, Border::Replicate) as u32;
                    i32::from(source.get_pixel(sx, sy).0[channel])
                };
                let a = sample(0, 0);
                let b = sample(1, 0);
                let c = sample(0, 1);
                let d = sample(1, 1);
                *value = ((a - d).abs() + (b - c).abs()).min(255) as u8;
            }
            *output.get_pixel_mut(x, y) = Rgb(channels);
        }
    }
    state.image = output;
    Ok(())
}

fn detect_edges_laplacian(state: &mut ExecutionState) -> Result<()> {
    let source = state.image.clone();
    let (width, height) = source.dimensions();
    let (w, h) = (width as usize, height as usize);
    let mut output = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let mut channels = [0u8; 3];
            for (channel, value) in channels.iter_mut().enumerate() {
                let sample = |dx: i64, dy: i64| -> i32 {
                    let sx = border_index(i64::from(x) + dx, w, Border::Replicate) as u32;
                    let sy = border_index(i64::from(y) + dy, h, Border::Replicate) as u32;
                    i32::from(source.get_pixel(sx, sy).0[channel])
                };
                let center = sample(0, 0);
                let neighbors = sample(-1, 0) + sample(1, 0) + sample(0, -1) + sample(0, 1);
                *value = (4 * center - neighbors).clamp(0, 255) as u8;
            }
            *output.get_pixel_mut(x, y) = Rgb(channels);
        }
    }
    state.image = output;
    Ok(())
}

fn find_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let mode = string_property_any(stage, &["retrievalMode", "retrieval-mode"])?
        .unwrap_or_else(|| "List".to_owned());
    let include_holes = match mode.as_str() {
        "External" => false,
        "List" | "Tree" | "ConnectedComponent" => true,
        "FloodFill" => {
            bail!("FindContours retrievalMode \"FloodFill\" is not ported in Rust")
        }
        other => bail!("unknown retrievalMode {other:?}"),
    };
    let approximation =
        string_property_any(stage, &["approximationMethod", "approximation-method"])?
            .unwrap_or_else(|| "None".to_owned());
    let simplify = match approximation.as_str() {
        "None" => false,
        "Simple" => true,
        "Tc89Kcos" | "Tc89L1" => {
            bail!("FindContours approximationMethod \"{approximation}\" is not ported in Rust")
        }
        other => bail!("unknown approximationMethod {other:?}"),
    };
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    let foreground: Vec<bool> = state
        .image
        .pixels()
        .map(|pixel| luminance(pixel.0) > 127)
        .collect();
    let mut contours = Vec::new();
    for start in component_starts(&foreground, w, h, true, false) {
        let mut points = trace_boundary(&foreground, w, h, start);
        if simplify {
            points = simplify_collinear(points);
        }
        let area = polygon_area(&points);
        contours.push(DetectedContour {
            points,
            area,
            is_hole: false,
        });
    }
    if include_holes {
        let background: Vec<bool> = foreground.iter().map(|value| !value).collect();
        for start in component_starts(&background, w, h, true, true) {
            let mut points = trace_boundary(&background, w, h, start);
            if simplify {
                points = simplify_collinear(points);
            }
            let area = polygon_area(&points);
            contours.push(DetectedContour {
                points,
                area,
                is_hole: true,
            });
        }
    }
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Contours(contours));
    Ok(())
}

/// Find the top-left-most pixel of each foreground or enclosed background
/// component using 8-connected flood fill. Border-touching background
/// components are skipped because they are not holes.
fn component_starts(
    mask: &[bool],
    width: usize,
    height: usize,
    value: bool,
    enclosed_only: bool,
) -> Vec<(i32, i32)> {
    let mut visited = vec![false; mask.len()];
    let mut starts = Vec::new();
    let mut queue = VecDeque::new();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if visited[index] || mask[index] != value {
                continue;
            }
            let mut touches_border = x == 0 || y == 0 || x + 1 == width || y + 1 == height;
            visited[index] = true;
            queue.push_back((x as i32, y as i32));
            while let Some((cx, cy)) = queue.pop_front() {
                for (dx, dy) in [
                    (-1, -1),
                    (0, -1),
                    (1, -1),
                    (-1, 0),
                    (1, 0),
                    (-1, 1),
                    (0, 1),
                    (1, 1),
                ] {
                    let nx = cx + dx;
                    let ny = cy + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let neighbor = ny as usize * width + nx as usize;
                    if visited[neighbor] || mask[neighbor] != value {
                        continue;
                    }
                    visited[neighbor] = true;
                    touches_border |=
                        nx == 0 || ny == 0 || nx as usize + 1 == width || ny as usize + 1 == height;
                    queue.push_back((nx, ny));
                }
            }
            if !enclosed_only || !touches_border {
                starts.push((x as i32, y as i32));
            }
        }
    }
    starts
}

fn trace_boundary(
    mask: &[bool],
    width: usize,
    height: usize,
    start: (i32, i32),
) -> Vec<ImagePoint> {
    const DIRS: [(i32, i32); 8] = [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];
    let inside =
        |x: i32, y: i32| -> bool { x >= 0 && y >= 0 && x < width as i32 && y < height as i32 };
    let filled = |x: i32, y: i32| -> bool { inside(x, y) && mask[y as usize * width + x as usize] };
    let mut points = vec![start];
    let mut current = start;
    let mut backtrack = (start.0 - 1, start.1);
    let limit = width.saturating_mul(height).saturating_mul(4).max(16);
    for _ in 0..limit {
        let dx = backtrack.0 - current.0;
        let dy = backtrack.1 - current.1;
        let back_dir = DIRS
            .iter()
            .position(|&(dir_x, dir_y)| dir_x == dx && dir_y == dy)
            .unwrap_or(6);
        let mut found = None;
        for step in 1..=8 {
            let dir = (back_dir + step) % 8;
            let (step_x, step_y) = DIRS[dir];
            let next = (current.0 + step_x, current.1 + step_y);
            if filled(next.0, next.1) {
                found = Some((next, dir));
                break;
            }
        }
        let Some((next, dir)) = found else {
            break;
        };
        if next == start {
            break;
        }
        points.push(next);
        let previous = (dir + 7) % 8;
        let (prev_x, prev_y) = DIRS[previous];
        backtrack = (current.0 + prev_x, current.1 + prev_y);
        current = next;
    }
    points
        .into_iter()
        .map(|(x, y)| ImagePoint {
            x: f64::from(x),
            y: f64::from(y),
        })
        .collect()
}

fn simplify_collinear(points: Vec<ImagePoint>) -> Vec<ImagePoint> {
    if points.len() <= 3 {
        return points;
    }
    let mut simplified = Vec::with_capacity(points.len());
    for index in 0..points.len() {
        let previous = points[(index + points.len() - 1) % points.len()];
        let current = points[index];
        let next = points[(index + 1) % points.len()];
        let cross = (current.x - previous.x) * (next.y - current.y)
            - (current.y - previous.y) * (next.x - current.x);
        if cross.abs() > 1e-9 {
            simplified.push(current);
        }
    }
    if simplified.is_empty() {
        points
    } else {
        simplified
    }
}

fn polygon_area(points: &[ImagePoint]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut twice = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        twice += a.x * b.y - b.x * a.y;
    }
    twice.abs() * 0.5
}

fn filter_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) =
        string_property_any(stage, &["contoursStageName", "contours-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let _ = string_property_any(stage, &["propertyName", "property-name"])?;
    let contours = contours_from_stage(stage, state, &stage_name)?;
    let min_area = number_property_any(stage, &["minArea", "min-area"])?.unwrap_or(-1.0);
    let max_area = number_property_any(stage, &["maxArea", "max-area"])?.unwrap_or(-1.0);
    ensure!(
        min_area >= -1.0 && max_area >= -1.0,
        "contour areas must be -1 or greater"
    );
    let minimum = if min_area < 0.0 {
        f64::MIN_POSITIVE
    } else {
        min_area
    };
    let maximum = if max_area < 0.0 {
        f64::INFINITY
    } else {
        max_area
    };
    let filtered: Vec<_> = contours
        .into_iter()
        .filter(|contour| contour.area >= minimum && contour.area <= maximum)
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Contours(filtered));
    Ok(())
}

fn draw_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let stage_name = string_property_any(stage, &["contoursStageName", "contours-stage-name"])?
        .context("requires property \"contoursStageName\"")?;
    ensure!(!stage_name.trim().is_empty(), "requires contoursStageName");
    let contours = contours_from_stage(stage, state, &stage_name)?;
    let thickness = int_property_any(stage, &["thickness"])?.unwrap_or(1);
    let fill = thickness < 0;
    let thickness = if thickness == 0 { 1 } else { thickness };
    let index = int_property_any(stage, &["index"])?.unwrap_or(-1);
    let explicit_color = stage
        .property_value("color")
        .is_some()
        .then(|| color_property(stage, "color"))
        .transpose()?
        .flatten()
        .map(|color| [color.r, color.g, color.b]);
    let selected: Vec<usize> = if index < 0 {
        (0..contours.len()).collect()
    } else {
        let index = index as usize;
        ensure!(
            index < contours.len(),
            "contour index {index} is out of range for {} contour(s)",
            contours.len()
        );
        vec![index]
    };
    for contour_index in selected {
        let color = explicit_color.unwrap_or_else(|| indexed_color(contour_index as i32));
        if fill {
            fill_polygon(&mut state.image, &contours[contour_index].points, color);
        } else {
            draw_polygon(
                &mut state.image,
                &contours[contour_index].points,
                thickness,
                color,
            );
        }
    }
    Ok(())
}

fn draw_circles(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = string_property_any(stage, &["circlesStageName", "circles-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let circles = circles_from_stage(stage, state, &stage_name)?;
    let thickness = int_property_any(stage, &["thickness"])?.unwrap_or(1);
    let fill = thickness < 0;
    let thickness = if thickness == 0 { 1 } else { thickness };
    let explicit_color = if stage.property_value("color").is_some() {
        Some(color_property(stage, "color")?.context("invalid color")?)
    } else {
        None
    };
    let explicit_center = if stage.property_value("centerColor").is_some() {
        Some(color_property(stage, "centerColor")?.context("invalid centerColor")?)
    } else {
        None
    };
    for (index, circle) in circles.iter().enumerate() {
        ensure!(
            circle.x.is_finite() && circle.y.is_finite() && circle.diameter.is_finite(),
            "circle {index} has non-finite coordinates"
        );
        let color = explicit_color
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| indexed_color(index as i32));
        let center_color = explicit_center
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| complementary_color(color));
        let cx = circle.x.round() as i64;
        let cy = circle.y.round() as i64;
        let radius = (circle.diameter / 2.0).trunc().max(0.0) as i64;
        if fill {
            fill_circle(&mut state.image, cx, cy, radius, color);
        } else {
            draw_circle_outline(&mut state.image, cx, cy, radius, thickness, color);
        }
        draw_mark(&mut state.image, cx, cy, 3, center_color);
    }
    Ok(())
}

fn contours_from_stage(
    stage: &CvStage,
    state: &ExecutionState,
    stage_name: &str,
) -> Result<Vec<DetectedContour>> {
    let name = stage_name.trim();
    ensure!(!name.is_empty(), "contoursStageName must not be empty");
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} does not contain contours (no saved result)",
            stage.name
        )
    })?;
    match result {
        PipelineStageResult::Contours(contours) => Ok(contours.clone()),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain contours",
            stage.name
        ),
    }
}

fn circles_from_stage(
    stage: &CvStage,
    state: &ExecutionState,
    stage_name: &str,
) -> Result<Vec<DetectedCircle>> {
    let name = stage_name.trim();
    ensure!(!name.is_empty(), "circlesStageName must not be empty");
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} does not contain circles (no saved result)",
            stage.name
        )
    })?;
    match result {
        PipelineStageResult::Circles(circles) => Ok(circles.clone()),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain circles",
            stage.name
        ),
    }
}

fn detect_circles_hough(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let min_distance = int_property_any(stage, &["minDistance", "min-distance"])?.unwrap_or(10);
    ensure!(
        min_distance >= 1,
        "minDistance must be positive, got {min_distance}"
    );
    let min_diameter = int_property_any(stage, &["minDiameter", "min-diameter"])?.unwrap_or(10);
    let max_diameter = int_property_any(stage, &["maxDiameter", "max-diameter"])?.unwrap_or(100);
    ensure!(
        min_diameter >= 1 && max_diameter >= min_diameter,
        "invalid diameter range {min_diameter}..={max_diameter}"
    );
    let min_radius = (min_diameter / 2).max(1);
    let max_radius = (max_diameter / 2).max(min_radius);
    let dp = number_property_any(stage, &["dp"])?.unwrap_or(1.0);
    ensure!(dp.is_finite() && dp > 0.0, "dp must be finite and positive");
    let param1 = number_property_any(stage, &["param1"])?.unwrap_or(80.0);
    let param2 = number_property_any(stage, &["param2"])?.unwrap_or(10.0);
    ensure!(
        param1.is_finite() && param1 >= 0.0 && param2.is_finite() && param2 >= 0.0,
        "param1 and param2 must be finite and not negative"
    );
    let edge_threshold = param1.max(1.0);
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    let gray: Vec<f64> = state
        .image
        .pixels()
        .map(|pixel| {
            0.299 * f64::from(pixel.0[0])
                + 0.587 * f64::from(pixel.0[1])
                + 0.114 * f64::from(pixel.0[2])
        })
        .collect();
    let mut edges = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let sample = |dx: i64, dy: i64| -> f64 {
                let sx = border_index(x as i64 + dx, w, Border::Replicate);
                let sy = border_index(y as i64 + dy, h, Border::Replicate);
                gray[sy * w + sx]
            };
            let gx = (sample(1, -1) + 2.0 * sample(1, 0) + sample(1, 1))
                - (sample(-1, -1) + 2.0 * sample(-1, 0) + sample(-1, 1));
            let gy = (sample(-1, 1) + 2.0 * sample(0, 1) + sample(1, 1))
                - (sample(-1, -1) + 2.0 * sample(0, -1) + sample(1, -1));
            let magnitude = gx.hypot(gy);
            if magnitude >= edge_threshold && magnitude > 0.0 {
                edges.push((x as f64, y as f64, gx / magnitude, gy / magnitude));
            }
        }
    }
    let radii = u64::from((max_radius - min_radius + 1) as u32);
    ensure!(
        (edges.len() as u64).saturating_mul(radii).saturating_mul(2) <= 20_000_000,
        "circle search is too large: {} edge pixels and {} radii",
        edges.len(),
        radii
    );
    let mut votes: HashMap<(i32, i32, i64), u32> = HashMap::new();
    for &(px, py, nx, ny) in &edges {
        for radius in min_radius..=max_radius {
            for sign in [-1.0_f64, 1.0_f64] {
                let cx = px + sign * nx * radius as f64;
                let cy = py + sign * ny * radius as f64;
                if cx < -0.5
                    || cy < -0.5
                    || cx > (w as f64 - 1.0) + 0.5
                    || cy > (h as f64 - 1.0) + 0.5
                {
                    continue;
                }
                let bin_x = (cx / dp).round();
                let bin_y = (cy / dp).round();
                let snapped_x = bin_x * dp;
                let snapped_y = bin_y * dp;
                if snapped_x < 0.0
                    || snapped_y < 0.0
                    || snapped_x > (w as f64 - 1.0)
                    || snapped_y > (h as f64 - 1.0)
                {
                    continue;
                }
                *votes
                    .entry((bin_x as i32, bin_y as i32, radius))
                    .or_insert(0) += 1;
            }
        }
    }
    // OpenCV's gradient Hough transform accumulates circle centres across all
    // radii. Collapse the per-radius votes before peak selection so that a
    // single edge does not create a high-scoring false centre near borders.
    let mut center_votes: HashMap<(i32, i32), u32> = HashMap::new();
    for (&(bin_x, bin_y, _), &count) in &votes {
        *center_votes.entry((bin_x, bin_y)).or_insert(0) += count;
    }
    let mut candidates = Vec::new();
    for &(bin_x, bin_y) in center_votes.keys() {
        let mut score = 0_u32;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(count) = center_votes.get(&(bin_x + dx, bin_y + dy)) {
                    score = score.saturating_add(*count);
                }
            }
        }
        if f64::from(score) < param2 {
            continue;
        }
        let mut best_radius = min_radius;
        let mut best_votes = 0_u32;
        for radius in min_radius..=max_radius {
            let mut radius_votes = 0_u32;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(count) = votes.get(&(bin_x + dx, bin_y + dy, radius)) {
                        radius_votes = radius_votes.saturating_add(*count);
                    }
                }
            }
            if radius_votes > best_votes {
                best_votes = radius_votes;
                best_radius = radius;
            }
        }
        candidates.push((score, best_radius, bin_x, bin_y));
    }
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    let mut accepted: Vec<(f64, f64, i64)> = Vec::new();
    for (_, radius, bin_x, bin_y) in candidates {
        let x = f64::from(bin_x) * dp;
        let y = f64::from(bin_y) * dp;
        let separated = accepted
            .iter()
            .all(|&(other_x, other_y, _)| (other_x - x).hypot(other_y - y) >= min_distance as f64);
        if separated {
            accepted.push((x, y, radius));
        }
    }
    // Candidates are already ordered by accumulator score, matching OpenCV's
    // strongest-circle-first result order.
    let circles = accepted
        .into_iter()
        .map(|(x, y, radius)| DetectedCircle {
            x,
            y,
            diameter: radius as f64 * 2.0,
        })
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Circles(circles));
    Ok(())
}

fn detect_lines_hough(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let rho_step = number_property_any(stage, &["rho"])?.unwrap_or(0.5);
    let theta_step =
        number_property_any(stage, &["theta"])?.unwrap_or(std::f64::consts::PI / 180.0);
    let threshold = int_property_any(stage, &["threshold"])?.unwrap_or(1000);
    let min_line_length_percent =
        number_property_any(stage, &["minLineLength", "min-line-length"])?.unwrap_or(30.0);
    let max_line_gap_percent =
        number_property_any(stage, &["maxLineGap", "max-line-gap"])?.unwrap_or(5.0);
    ensure!(
        rho_step.is_finite() && rho_step > 0.0,
        "rho must be finite and positive"
    );
    ensure!(
        theta_step.is_finite() && theta_step > 0.0,
        "theta must be finite and positive"
    );
    ensure!(threshold >= 0, "threshold must not be negative");
    ensure!(
        min_line_length_percent.is_finite()
            && min_line_length_percent >= 0.0
            && max_line_gap_percent.is_finite()
            && max_line_gap_percent >= 0.0,
        "line length/gap percentages must be finite and not negative"
    );
    let theta_bins = (std::f64::consts::PI / theta_step).ceil() as usize;
    ensure!(
        (1..=4096).contains(&theta_bins),
        "theta resolution creates {theta_bins} Hough angle bins"
    );
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as f64, height as f64);
    let diagonal = w.hypot(h);
    let min_length = diagonal * min_line_length_percent / 100.0;
    let max_gap = diagonal * max_line_gap_percent / 100.0;
    let mut points = Vec::new();
    for (x, y, pixel) in state.image.enumerate_pixels() {
        if luminance(pixel.0) >= 128 {
            points.push((f64::from(x), f64::from(y)));
        }
    }
    let mut lines = Vec::new();
    if !points.is_empty() {
        let max_rho = diagonal.max(1.0);
        let rho_bins = ((2.0 * max_rho) / rho_step).ceil() as usize + 1;
        ensure!(
            rho_bins <= 20_000,
            "rho resolution creates {rho_bins} Hough distance bins"
        );
        let accumulator_len = theta_bins.saturating_mul(rho_bins);
        ensure!(
            accumulator_len <= 4_000_000,
            "Hough accumulator is too large ({theta_bins} x {rho_bins})"
        );
        let mut accumulator = vec![0_u32; accumulator_len];
        for theta_index in 0..theta_bins {
            let angle = theta_index as f64 * theta_step;
            let (sin, cos) = angle.sin_cos();
            let row = theta_index * rho_bins;
            for &(x, y) in &points {
                let rho = x * cos + y * sin;
                let bin = ((rho + max_rho) / rho_step).round();
                if bin < 0.0 || bin >= rho_bins as f64 {
                    continue;
                }
                accumulator[row + bin as usize] += 1;
            }
        }
        let minimum_votes = threshold.max(1) as u32;
        let mut peaks = Vec::new();
        for theta_index in 0..theta_bins {
            let row = theta_index * rho_bins;
            for rho_index in 0..rho_bins {
                let count = accumulator[row + rho_index];
                if count >= minimum_votes {
                    peaks.push((count, theta_index, rho_index));
                }
            }
        }
        peaks.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut selected_peaks: Vec<(f64, f64)> = Vec::new();
        let gap_limit = max_gap.max(1.0);
        for (_, theta_index, rho_index) in peaks {
            if lines.len() >= 1024 {
                break;
            }
            let angle = theta_index as f64 * theta_step;
            let rho = rho_index as f64 * rho_step - max_rho;
            let duplicate_peak = selected_peaks.iter().any(|&(other_angle, other_rho)| {
                let mut difference = (angle - other_angle).abs();
                if difference > std::f64::consts::PI {
                    difference = 2.0 * std::f64::consts::PI - difference;
                }
                difference <= theta_step * 1.5 && (rho - other_rho).abs() <= rho_step * 2.0
            });
            if duplicate_peak {
                continue;
            }
            let (sin, cos) = angle.sin_cos();
            let tolerance = (rho_step * 1.5).max(1.0);
            let mut along = Vec::new();
            for &(x, y) in &points {
                if (x * cos + y * sin - rho).abs() <= tolerance {
                    along.push(-x * sin + y * cos);
                }
            }
            if along.is_empty() {
                continue;
            }
            along.sort_by(f64::total_cmp);
            let mut groups = Vec::new();
            let mut start = along[0];
            let mut previous = along[0];
            for &value in &along[1..] {
                if value - previous > gap_limit {
                    groups.push((start, previous));
                    start = value;
                }
                previous = value;
            }
            groups.push((start, previous));
            let mut found_for_peak = false;
            for (start, end) in groups {
                if end <= start || end - start + 1.0 < min_length {
                    continue;
                }
                let x1 = (rho * cos - start * sin).clamp(0.0, w - 1.0);
                let y1 = (rho * sin + start * cos).clamp(0.0, h - 1.0);
                let x2 = (rho * cos - end * sin).clamp(0.0, w - 1.0);
                let y2 = (rho * sin + end * cos).clamp(0.0, h - 1.0);
                lines.push(DetectedLine { x1, y1, x2, y2 });
                found_for_peak = true;
            }
            if found_for_peak {
                selected_peaks.push((angle, rho));
            }
        }
    }
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Lines(lines));
    Ok(())
}

fn fill_polygon(image: &mut RgbImage, points: &[ImagePoint], color: [u8; 3]) {
    if points.len() < 3 {
        draw_polygon(image, points, 1, color);
        return;
    }
    let shape = Shape::Polygon(points.iter().map(|point| (point.x, point.y)).collect());
    let max_x = i64::from(image.width()) - 1;
    let max_y = i64::from(image.height()) - 1;
    let min_x = points
        .iter()
        .map(|point| point.x)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .clamp(0.0, max_x as f64) as i64;
    let max_x = points
        .iter()
        .map(|point| point.x)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .clamp(0.0, max_x as f64) as i64;
    let min_y = points
        .iter()
        .map(|point| point.y)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .clamp(0.0, max_y as f64) as i64;
    let max_y = points
        .iter()
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .clamp(0.0, max_y as f64) as i64;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            if shape.contains(x as f64, y as f64) {
                *image.get_pixel_mut(x as u32, y as u32) = Rgb(color);
            }
        }
    }
}

fn fill_circle(image: &mut RgbImage, cx: i64, cy: i64, radius: i64, color: [u8; 3]) {
    if radius <= 0 {
        draw_mark(image, cx, cy, 1, color);
        return;
    }
    let max_x = i64::from(image.width()) - 1;
    let max_y = i64::from(image.height()) - 1;
    for y in cy.saturating_sub(radius)..=cy.saturating_add(radius) {
        if y < 0 || y > max_y {
            continue;
        }
        for x in cx.saturating_sub(radius)..=cx.saturating_add(radius) {
            if x < 0 || x > max_x {
                continue;
            }
            let dx = x - cx;
            let dy = y - cy;
            if dx * dx + dy * dy <= radius * radius {
                *image.get_pixel_mut(x as u32, y as u32) = Rgb(color);
            }
        }
    }
}

fn draw_polygon(image: &mut RgbImage, points: &[ImagePoint], thickness: i64, color: [u8; 3]) {
    if points.is_empty() {
        return;
    }
    if points.len() == 1 {
        draw_mark(
            image,
            points[0].x.round() as i64,
            points[0].y.round() as i64,
            thickness,
            color,
        );
        return;
    }
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        draw_line(
            image,
            a.x.round() as i64,
            a.y.round() as i64,
            b.x.round() as i64,
            b.y.round() as i64,
            thickness,
            color,
        );
    }
}

fn draw_line(
    image: &mut RgbImage,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    thickness: i64,
    color: [u8; 3],
) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let (mut x, mut y) = (x0, y0);
    loop {
        draw_mark(image, x, y, thickness, color);
        if x == x1 && y == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += sx;
        }
        if doubled <= dx {
            error += dx;
            y += sy;
        }
    }
}

fn draw_circle_outline(
    image: &mut RgbImage,
    cx: i64,
    cy: i64,
    radius: i64,
    thickness: i64,
    color: [u8; 3],
) {
    if radius <= 0 {
        draw_mark(image, cx, cy, thickness, color);
        return;
    }
    let mut x = radius;
    let mut y = 0_i64;
    let mut error = 0_i64;
    while x >= y {
        for (px, py) in [
            (x, y),
            (y, x),
            (-y, x),
            (-x, y),
            (-x, -y),
            (-y, -x),
            (y, -x),
            (x, -y),
        ] {
            draw_mark(image, cx + px, cy + py, thickness, color);
        }
        y += 1;
        if error <= 0 {
            error += 2 * y + 1;
        }
        if error > 0 {
            x -= 1;
            error -= 2 * x + 1;
        }
    }
}

fn complementary_color([r, g, b]: [u8; 3]) -> [u8; 3] {
    let red = f64::from(r) / 255.0;
    let green = f64::from(g) / 255.0;
    let blue = f64::from(b) / 255.0;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let delta = max - min;
    if delta.abs() < 1e-9 {
        return [r, g, b];
    }
    let lightness = (max + min) * 0.5;
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if (max - red).abs() < 1e-9 {
        ((green - blue) / delta).rem_euclid(6.0)
    } else if (max - green).abs() < 1e-9 {
        ((blue - red) / delta) + 2.0
    } else {
        ((red - green) / delta) + 4.0
    } * 60.0;
    hsl_to_rgb((hue + 180.0).rem_euclid(360.0), saturation, lightness)
}

fn string_property(stage: &CvStage, name: &str) -> Result<Option<String>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => bail!("property {name:?} must be a string"),
    }
}

fn int_property(stage: &CvStage, name: &str) -> Result<Option<i64>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::Integer(value)) => Ok(Some(*value)),
        Some(PipelineValue::Number(value))
            if value.is_finite()
                && value.fract() == 0.0
                && *value >= i64::MIN as f64
                && *value <= i64::MAX as f64 =>
        {
            Ok(Some(*value as i64))
        }
        Some(_) => bail!("property {name:?} must be an integer"),
    }
}

fn number_property(stage: &CvStage, name: &str) -> Result<Option<f64>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::Integer(value)) => Ok(Some(*value as f64)),
        Some(PipelineValue::Number(value)) if value.is_finite() => Ok(Some(*value)),
        Some(_) => bail!("property {name:?} must be a finite number"),
    }
}

fn bool_property(stage: &CvStage, name: &str) -> Result<Option<bool>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::Boolean(value)) => Ok(Some(*value)),
        Some(_) => bail!("property {name:?} must be a boolean"),
    }
}

fn color_property(stage: &CvStage, name: &str) -> Result<Option<PipelineColor>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::Color(color)) => Ok(Some(*color)),
        Some(_) => bail!("property {name:?} must be a color"),
    }
}

fn luminance([r, g, b]: [u8; 3]) -> u8 {
    (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b))
        .round()
        .clamp(0.0, 255.0) as u8
}

fn otsu_threshold(image: &RgbImage) -> u8 {
    let mut histogram = [0u64; 256];
    for pixel in image.pixels() {
        histogram[usize::from(luminance(pixel.0))] += 1;
    }
    let total = image.pixels().len() as f64;
    let sum_total: f64 = histogram
        .iter()
        .enumerate()
        .map(|(value, count)| value as f64 * *count as f64)
        .sum();
    let mut weight_background = 0.0;
    let mut sum_background = 0.0;
    let mut best_variance = -1.0;
    let mut threshold = 0u8;
    for (value, count) in histogram.iter().enumerate() {
        weight_background += *count as f64;
        if weight_background == 0.0 {
            continue;
        }
        let weight_foreground = total - weight_background;
        if weight_foreground <= 0.0 {
            break;
        }
        sum_background += value as f64 * *count as f64;
        let mean_background = sum_background / weight_background;
        let mean_foreground = (sum_total - sum_background) / weight_foreground;
        let difference = mean_background - mean_foreground;
        let variance = weight_background * weight_foreground * difference * difference;
        if variance > best_variance {
            best_variance = variance;
            threshold = value as u8;
        }
    }
    threshold
}

#[derive(Clone, Copy)]
enum Border {
    Reflect101,
    Replicate,
}

fn border_index(index: i64, len: usize, border: Border) -> usize {
    if len <= 1 {
        return 0;
    }
    match border {
        Border::Replicate => index.clamp(0, len as i64 - 1) as usize,
        Border::Reflect101 => reflect101(index, len),
    }
}

fn reflect101(index: i64, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let period = 2 * (len as i64 - 1);
    let mut reflected = index.rem_euclid(period);
    if reflected >= len as i64 {
        reflected = period - 1 - reflected;
    }
    reflected as usize
}

fn gaussian_kernel(size: usize) -> Vec<f64> {
    let sigma = 0.3 * ((size as f64 - 1.0) * 0.5 - 1.0) + 0.8;
    let radius = (size / 2) as i64;
    let mut weights = Vec::with_capacity(size);
    let mut sum = 0.0;
    for offset in -radius..=radius {
        let weight = (-(offset as f64).powi(2) / (2.0 * sigma * sigma)).exp();
        weights.push(weight);
        sum += weight;
    }
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

fn convolve_horizontal(
    source: &[f64],
    width: usize,
    height: usize,
    kernel: &[f64],
    border: Border,
) -> Vec<f64> {
    let radius = (kernel.len() / 2) as i64;
    let mut output = vec![0.0; source.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (index, weight) in kernel.iter().enumerate() {
                let sx = border_index(x as i64 + index as i64 - radius, width, border);
                sum += source[y * width + sx] * weight;
            }
            output[y * width + x] = sum;
        }
    }
    output
}

fn convolve_vertical(
    source: &[f64],
    width: usize,
    height: usize,
    kernel: &[f64],
    border: Border,
) -> Vec<f64> {
    let radius = (kernel.len() / 2) as i64;
    let mut output = vec![0.0; source.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (index, weight) in kernel.iter().enumerate() {
                let sy = border_index(y as i64 + index as i64 - radius, height, border);
                sum += source[sy * width + x] * weight;
            }
            output[y * width + x] = sum;
        }
    }
    output
}

fn box_blur_channel(
    source: &[f64],
    width: usize,
    height: usize,
    kernel_size: usize,
    border: Border,
) -> Vec<f64> {
    let radius = (kernel_size / 2) as i64;
    let mut horizontal = vec![0.0; source.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for offset in -radius..=radius {
                let sx = border_index(x as i64 + offset, width, border);
                sum += source[y * width + sx];
            }
            horizontal[y * width + x] = sum / kernel_size as f64;
        }
    }
    let mut output = vec![0.0; source.len()];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for offset in -radius..=radius {
                let sy = border_index(y as i64 + offset, height, border);
                sum += horizontal[sy * width + x];
            }
            output[y * width + x] = sum / kernel_size as f64;
        }
    }
    output
}

enum Shape {
    Circle {
        cx: f64,
        cy: f64,
        radius: f64,
    },
    Rectangle {
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
    },
    Polygon(Vec<(f64, f64)>),
}

impl Shape {
    fn contains(&self, x: f64, y: f64) -> bool {
        match self {
            Self::Circle { cx, cy, radius } => {
                (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
            }
            Self::Rectangle {
                min_x,
                max_x,
                min_y,
                max_y,
            } => x >= *min_x && x <= *max_x && y >= *min_y && y <= *max_y,
            Self::Polygon(points) => {
                let mut inside = false;
                for index in 0..points.len() {
                    let (x1, y1) = points[index];
                    let (x2, y2) = points[(index + 1) % points.len()];
                    if point_on_segment(x, y, x1, y1, x2, y2) {
                        return true;
                    }
                    if (y1 > y) != (y2 > y) && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1 {
                        inside = !inside;
                    }
                }
                inside
            }
        }
    }
}

fn point_on_segment(px: f64, py: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> bool {
    let cross = (px - x1) * (y2 - y1) - (py - y1) * (x2 - x1);
    if cross.abs() > 1e-9 {
        return false;
    }
    px >= x1.min(x2) - 1e-9
        && px <= x1.max(x2) + 1e-9
        && py >= y1.min(y2) - 1e-9
        && py <= y1.max(y2) + 1e-9
}

fn parse_shapes(shapes: &str) -> Vec<Shape> {
    let mut parsed = Vec::new();
    for item in shapes
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let atoms: Vec<&str> = item
            .split(':')
            .map(str::trim)
            .filter(|atom| !atom.is_empty())
            .collect();
        match atoms.len() {
            0 | 1 => continue,
            2 => {
                let coords: Vec<&str> = item
                    .split([',', ':'])
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .collect();
                if coords.len() == 3 {
                    let (Some(cx), Some(cy), Some(radius)) = (
                        parse_shape_int(coords[0]),
                        parse_shape_int(coords[1]),
                        parse_shape_int(coords[2]),
                    ) else {
                        // Java logs and skips a shape whose numbers do not parse.
                        continue;
                    };
                    if radius >= 0 {
                        parsed.push(Shape::Circle {
                            cx: cx as f64,
                            cy: cy as f64,
                            radius: radius as f64,
                        });
                    }
                } else if coords.len() == 4 {
                    let mut values = [0_i64; 4];
                    let mut valid = true;
                    for (value, raw) in values.iter_mut().zip(coords) {
                        match parse_shape_int(raw) {
                            Some(parsed) => *value = parsed,
                            None => {
                                valid = false;
                                break;
                            }
                        }
                    }
                    if !valid {
                        continue;
                    }
                    let [cx, cy, width, height] = values;
                    let (x1, x2) = (cx - width / 2, cx + width / 2);
                    let (y1, y2) = (cy + height / 2, cy - height / 2);
                    parsed.push(Shape::Rectangle {
                        min_x: x1.min(x2) as f64,
                        max_x: x1.max(x2) as f64,
                        min_y: y1.min(y2) as f64,
                        max_y: y1.max(y2) as f64,
                    });
                }
            }
            _ => {
                let mut points = Vec::with_capacity(atoms.len());
                let mut valid = true;
                for atom in atoms {
                    let coords: Vec<&str> = atom
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .collect();
                    if coords.len() != 2 {
                        valid = false;
                        break;
                    }
                    let (Some(x), Some(y)) =
                        (parse_shape_int(coords[0]), parse_shape_int(coords[1]))
                    else {
                        valid = false;
                        break;
                    };
                    points.push((x as f64, y as f64));
                }
                if valid && points.len() >= 3 {
                    parsed.push(Shape::Polygon(points));
                }
            }
        }
    }
    parsed
}

fn parse_shape_int(raw: &str) -> Option<i64> {
    raw.parse::<i64>().ok()
}

fn indexed_color(index: i32) -> [u8; 3] {
    let hue = (f64::from(index) * 59.0) % 360.0;
    let saturation = f64::from((index * index) % 100).max(80.0) / 100.0;
    let lightness = f64::from((index * index) % 100).max(50.0) / 100.0;
    hsl_to_rgb(hue, saturation, lightness)
}

fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> [u8; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let x = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector.floor() as i32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    [r + m, g + m, b + m].map(|value| (value * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn bilinear(image: &RgbImage, x: f64, y: f64) -> Rgb<u8> {
    if !(-1.0..f64::from(image.width())).contains(&x)
        || !(-1.0..f64::from(image.height())).contains(&y)
    {
        return Rgb([0, 0, 0]);
    }
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let pixel = |px: i64, py: i64| {
        if px < 0 || py < 0 || px >= i64::from(image.width()) || py >= i64::from(image.height()) {
            [0u8; 3]
        } else {
            image.get_pixel(px as u32, py as u32).0
        }
    };
    let corners = [
        pixel(ix, iy),
        pixel(ix + 1, iy),
        pixel(ix, iy + 1),
        pixel(ix + 1, iy + 1),
    ];
    let (fx, fy) = (x - ix as f64, y - iy as f64);
    Rgb(std::array::from_fn(|channel| {
        let [a, b, c, d] = corners.map(|value| f64::from(value[channel]));
        ((1.0 - fy) * ((1.0 - fx) * a + fx * b) + fy * ((1.0 - fx) * c + fx * d))
            .round()
            .clamp(0.0, 255.0) as u8
    }))
}
