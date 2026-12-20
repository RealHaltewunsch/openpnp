//! Pure-Rust execution of a practical subset of OpenPnP vision pipeline stages.
//!
//! The port works on the existing RGB frame type and does not link OpenCV.
//! Stages whose Java implementation needs OpenCV detectors, models, scripting
//! or machine access are rejected with an explicit error instead of succeeding
//! silently. Disabled stages are skipped.

use anyhow::{Context, Result, bail, ensure};
use image::{Rgb, RgbImage};

use crate::model::{CvPipeline, CvStage, PipelineColor, PipelineValue};
use crate::vision::pipeline::{StageExecutionSupport, apply_stage_defaults, stage_descriptor};

/// Fully qualified Java classes with a native Rust executor.
pub const EXECUTABLE_STAGE_CLASSES: &[&str] = &[
    "org.openpnp.vision.pipeline.stages.BlurGaussian",
    "org.openpnp.vision.pipeline.stages.BlurMedian",
    "org.openpnp.vision.pipeline.stages.ConvertColor",
    "org.openpnp.vision.pipeline.stages.DetectEdgesLaplacian",
    "org.openpnp.vision.pipeline.stages.DetectEdgesRobertsCross",
    "org.openpnp.vision.pipeline.stages.DrawImageCenter",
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
    })
}

struct ExecutionState {
    image: RgbImage,
    format: ImageFormat,
    completed_stages: Vec<String>,
    skipped_stages: Vec<String>,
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
    let threshold = int_property(stage, "threshold")?
        .unwrap_or(100)
        .clamp(0, 255) as u8;
    let auto = bool_property(stage, "auto")?.unwrap_or(false);
    let invert = bool_property(stage, "invert")?.unwrap_or(false);
    if auto {
        let threshold = otsu_threshold(&state.image);
        for pixel in state.image.pixels_mut() {
            let value = if (luminance(pixel.0) > threshold) ^ invert {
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
                let on = (*channel > threshold) ^ invert;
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
        block_size >= 3 && block_size % 2 == 1 && block_size <= 101,
        "blockSize must be an odd integer between 3 and 101, got {block_size}"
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
        kernel_size >= 3 && kernel_size % 2 == 1 && kernel_size <= 101,
        "kernelSize must be an odd integer between 3 and 101, got {kernel_size}"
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
        kernel_size >= 3 && kernel_size % 2 == 1 && kernel_size <= 31,
        "kernelSize must be an odd integer between 3 and 31, got {kernel_size}"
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
    let shapes = parse_shapes(&shapes)?;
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
    let size = int_property(stage, "size")?.unwrap_or(40).max(0);
    let (width, height) = state.image.dimensions();
    let cx = (width / 2) as i64;
    let cy = (height / 2) as i64;
    let half = size / 2;
    for x in (cx - half)..=(cx + half) {
        draw_mark(&mut state.image, x, cy, thickness, color);
    }
    for y in (cy - half)..=(cy + half) {
        draw_mark(&mut state.image, cx, y, thickness, color);
    }
    Ok(())
}

fn draw_mark(image: &mut RgbImage, x: i64, y: i64, thickness: i64, color: [u8; 3]) {
    let radius = thickness / 2;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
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
        cx: f64,
        cy: f64,
        width: f64,
        height: f64,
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
                cx,
                cy,
                width,
                height,
            } => {
                (x >= cx - width / 2.0 && x <= cx + width / 2.0)
                    && (y >= cy - height / 2.0 && y <= cy + height / 2.0)
            }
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

fn parse_shapes(shapes: &str) -> Result<Vec<Shape>> {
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
                    let cx = parse_shape_number(coords[0], "circle center X")?;
                    let cy = parse_shape_number(coords[1], "circle center Y")?;
                    let radius = parse_shape_number(coords[2], "circle radius")?;
                    ensure!(radius >= 0.0, "circle radius must not be negative");
                    parsed.push(Shape::Circle { cx, cy, radius });
                } else if coords.len() == 4 {
                    let cx = parse_shape_number(coords[0], "rectangle center X")?;
                    let cy = parse_shape_number(coords[1], "rectangle center Y")?;
                    let width = parse_shape_number(coords[2], "rectangle width")?;
                    let height = parse_shape_number(coords[3], "rectangle height")?;
                    parsed.push(Shape::Rectangle {
                        cx,
                        cy,
                        width,
                        height,
                    });
                } else {
                    bail!("invalid two-point shape {item:?}: expected X,Y:R or X,Y:W,H");
                }
            }
            _ => {
                let mut points = Vec::with_capacity(atoms.len());
                for atom in atoms {
                    let coords: Vec<&str> = atom
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .collect();
                    ensure!(
                        coords.len() == 2,
                        "invalid polygon point {atom:?}: expected X,Y"
                    );
                    points.push((
                        parse_shape_number(coords[0], "polygon X")?,
                        parse_shape_number(coords[1], "polygon Y")?,
                    ));
                }
                ensure!(
                    points.len() >= 3,
                    "polygon {item:?} has fewer than 3 points"
                );
                parsed.push(Shape::Polygon(points));
            }
        }
    }
    ensure!(!parsed.is_empty(), "shapes does not define any shape");
    Ok(parsed)
}

fn parse_shape_number(raw: &str, what: &str) -> Result<f64> {
    let value = raw
        .parse::<f64>()
        .with_context(|| format!("invalid {what} {raw:?}"))?;
    ensure!(value.is_finite(), "invalid {what} {raw:?}");
    Ok(value)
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
