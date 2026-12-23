//! Pure-Rust execution of a practical subset of OpenPnP vision pipeline stages.
//!
//! The port works on the existing RGB frame type and does not link OpenCV.
//! Stages whose Java implementation needs OpenCV detectors, models, scripting
//! or machine access are rejected with an explicit error instead of succeeding
//! silently. Disabled stages are skipped.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use image::{Rgb, RgbImage};

use crate::model::{
    CvPipeline, CvStage, LengthUnit, PipelineColor, PipelineLocation, PipelineObject, PipelineValue,
};
use crate::vision::image_filters::{luminance, reflect101_index};
use crate::vision::pipeline::{StageExecutionSupport, apply_stage_defaults, stage_descriptor};
use crate::vision::template_stages::{self, AffineTransform2D, TemplateMatch};

/// Fully qualified Java classes with a native Rust executor.
pub const EXECUTABLE_STAGE_CLASSES: &[&str] = &[
    "org.openpnp.vision.pipeline.stages.Add",
    "org.openpnp.vision.pipeline.stages.AffineUnwarp",
    "org.openpnp.vision.pipeline.stages.AffineWarp",
    "org.openpnp.vision.pipeline.stages.BlurGaussian",
    "org.openpnp.vision.pipeline.stages.BlurMedian",
    "org.openpnp.vision.pipeline.stages.ClosestModel",
    "org.openpnp.vision.pipeline.stages.ComposeResult",
    "org.openpnp.vision.pipeline.stages.ConvertColor",
    "org.openpnp.vision.pipeline.stages.ConvertModelToKeyPoints",
    "org.openpnp.vision.pipeline.stages.ConvertModelToPoints",
    "org.openpnp.vision.pipeline.stages.CreateModelTemplateImage",
    "org.openpnp.vision.pipeline.stages.DetectCirclesHough",
    "org.openpnp.vision.pipeline.stages.DetectCircularSymmetry",
    "org.openpnp.vision.pipeline.stages.DetectEdgesCanny",
    "org.openpnp.vision.pipeline.stages.DetectEdgesLaplacian",
    "org.openpnp.vision.pipeline.stages.DetectEdgesRobertsCross",
    "org.openpnp.vision.pipeline.stages.DetectLinesHough",
    "org.openpnp.vision.pipeline.stages.DilateModel",
    "org.openpnp.vision.pipeline.stages.DrawCircles",
    "org.openpnp.vision.pipeline.stages.DrawContours",
    "org.openpnp.vision.pipeline.stages.DrawEllipses",
    "org.openpnp.vision.pipeline.stages.DrawImageCenter",
    "org.openpnp.vision.pipeline.stages.DrawKeyPoints",
    "org.openpnp.vision.pipeline.stages.DrawRotatedRects",
    "org.openpnp.vision.pipeline.stages.DrawTemplateMatches",
    "org.openpnp.vision.pipeline.stages.FilterContours",
    "org.openpnp.vision.pipeline.stages.FilterRects",
    "org.openpnp.vision.pipeline.stages.FindContours",
    "org.openpnp.vision.pipeline.stages.FitEllipseContours",
    "org.openpnp.vision.pipeline.stages.HistogramEqualize",
    "org.openpnp.vision.pipeline.stages.HistogramEqualizeAdaptive",
    "org.openpnp.vision.pipeline.stages.ImageCapture",
    "org.openpnp.vision.pipeline.stages.ImageRead",
    "org.openpnp.vision.pipeline.stages.ImageRecall",
    "org.openpnp.vision.pipeline.stages.ImageWrite",
    "org.openpnp.vision.pipeline.stages.ImageWriteDebug",
    "org.openpnp.vision.pipeline.stages.MaskCircle",
    "org.openpnp.vision.pipeline.stages.MaskHsv",
    "org.openpnp.vision.pipeline.stages.MaskModel",
    "org.openpnp.vision.pipeline.stages.MaskPolygon",
    "org.openpnp.vision.pipeline.stages.MaskRectangle",
    "org.openpnp.vision.pipeline.stages.MatchPartTemplate",
    "org.openpnp.vision.pipeline.stages.MatchPartsTemplate",
    "org.openpnp.vision.pipeline.stages.MatchTemplate",
    "org.openpnp.vision.pipeline.stages.MinAreaRectContours",
    "org.openpnp.vision.pipeline.stages.MinEnclosingCircle",
    "org.openpnp.vision.pipeline.stages.Normalize",
    "org.openpnp.vision.pipeline.stages.OrientRotatedRects",
    "org.openpnp.vision.pipeline.stages.ReadModelProperty",
    "org.openpnp.vision.pipeline.stages.ReadPartTemplateImage",
    "org.openpnp.vision.pipeline.stages.Rotate",
    "org.openpnp.vision.pipeline.stages.SelectSingleRect",
    "org.openpnp.vision.pipeline.stages.SetColor",
    "org.openpnp.vision.pipeline.stages.SimpleOcr",
    "org.openpnp.vision.pipeline.stages.SizeCheck",
    "org.openpnp.vision.pipeline.stages.Threshold",
    "org.openpnp.vision.pipeline.stages.ThresholdAdaptive",
    "org.openpnp.vision.pipeline.stages.WritePartTemplateImage",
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

/// A detected key point matching OpenCV `KeyPoint` semantics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedKeyPoint {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub angle: f64,
    pub response: f64,
    pub octave: i32,
    pub class_id: i32,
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

/// A rotated rectangle matching OpenCV `RotatedRect` semantics: center,
/// width/height and clockwise angle in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedRotatedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,
}

impl DetectedRotatedRect {
    /// Four corners in OpenCV `RotatedRect.points()` order.
    pub fn corners(&self) -> [ImagePoint; 4] {
        let theta = self.angle.to_radians();
        let (sin, cos) = theta.sin_cos();
        let b = cos * 0.5;
        let a = sin * 0.5;
        let p0 = ImagePoint {
            x: self.x - a * self.height - b * self.width,
            y: self.y + b * self.height - a * self.width,
        };
        let p1 = ImagePoint {
            x: self.x + a * self.height - b * self.width,
            y: self.y - b * self.height - a * self.width,
        };
        let p2 = ImagePoint {
            x: 2.0 * self.x - p0.x,
            y: 2.0 * self.y - p0.y,
        };
        let p3 = ImagePoint {
            x: 2.0 * self.x - p1.x,
            y: 2.0 * self.y - p1.y,
        };
        [p0, p1, p2, p3]
    }
}

/// Stage result data stored under the stage name.
#[derive(Clone, Debug, PartialEq)]
pub enum PipelineStageResult {
    Contours(Vec<DetectedContour>),
    Circles(Vec<DetectedCircle>),
    Lines(Vec<DetectedLine>),
    Points(Vec<ImagePoint>),
    RotatedRects(Vec<DetectedRotatedRect>),
    RotatedRect(DetectedRotatedRect),
    Number(f64),
    Point(ImagePoint),
    KeyPoint(DetectedKeyPoint),
    KeyPoints(Vec<DetectedKeyPoint>),
    TemplateMatches(Vec<TemplateMatch>),
    AffineTransform(AffineTransform2D),
    Ocr(crate::vision::ocr::OcrModel),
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

    pub fn key_point(&self) -> Option<&DetectedKeyPoint> {
        match self {
            Self::KeyPoint(point) => Some(point),
            _ => None,
        }
    }

    pub fn key_points(&self) -> Option<&[DetectedKeyPoint]> {
        match self {
            Self::KeyPoints(points) => Some(points),
            Self::KeyPoint(point) => Some(std::slice::from_ref(point)),
            _ => None,
        }
    }

    pub fn lines(&self) -> Option<&[DetectedLine]> {
        match self {
            Self::Lines(lines) => Some(lines),
            _ => None,
        }
    }

    pub fn points(&self) -> Option<&[ImagePoint]> {
        match self {
            Self::Points(points) => Some(points),
            _ => None,
        }
    }

    pub fn rotated_rects(&self) -> Option<&[DetectedRotatedRect]> {
        match self {
            Self::RotatedRects(rects) => Some(rects),
            _ => None,
        }
    }

    pub fn rotated_rect(&self) -> Option<&DetectedRotatedRect> {
        match self {
            Self::RotatedRect(rect) => Some(rect),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn point(&self) -> Option<&ImagePoint> {
        match self {
            Self::Point(point) => Some(point),
            _ => None,
        }
    }

    pub fn template_matches(&self) -> Option<&[TemplateMatch]> {
        match self {
            Self::TemplateMatches(matches) => Some(matches),
            _ => None,
        }
    }

    pub fn affine_transform(&self) -> Option<&AffineTransform2D> {
        match self {
            Self::AffineTransform(transform) => Some(transform),
            _ => None,
        }
    }

    pub fn ocr(&self) -> Option<&crate::vision::ocr::OcrModel> {
        match self {
            Self::Ocr(model) => Some(model),
            _ => None,
        }
    }
}

/// Optional offline context for stages that resolve files or camera geometry.
#[derive(Clone, Debug, Default)]
pub struct PipelineContext {
    pub configuration_directory: Option<PathBuf>,
    pub part_id: Option<String>,
    pub package_id: Option<String>,
    pub debug_directory: Option<PathBuf>,
    pub units_per_pixel_mm: Option<[f64; 2]>,
    /// Runtime pipeline properties like Java `CvPipeline.setProperty`, used
    /// for stage property overrides such as `SimpleOcr.alphabet`.
    pub properties: HashMap<String, PipelineValue>,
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
    execute_pipeline_with_context(pipeline, image, &PipelineContext::default())
}

/// Run a saved pipeline with optional file and camera context.
pub fn execute_pipeline_with_context(
    pipeline: &CvPipeline,
    image: RgbImage,
    context: &PipelineContext,
) -> Result<PipelineExecutionOutput> {
    pipeline.validate().context("invalid vision pipeline")?;
    ensure!(
        image.width() > 0 && image.height() > 0,
        "pipeline input image is empty"
    );
    let captured_image = image.clone();
    let mut state = ExecutionState {
        image,
        format: ImageFormat::Color,
        captured_image,
        context: context.clone(),
        stage_images: HashMap::new(),
        completed_stages: Vec::new(),
        skipped_stages: Vec::new(),
        results: HashMap::new(),
        working_model: None,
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
        state
            .stage_images
            .insert(stage.name.clone(), (state.image.clone(), state.format));
        if let Some(result) = state.results.get(&stage.name) {
            state.working_model = Some(result.clone());
        }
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
    captured_image: RgbImage,
    context: PipelineContext,
    stage_images: HashMap<String, (RgbImage, ImageFormat)>,
    completed_stages: Vec<String>,
    skipped_stages: Vec<String>,
    results: HashMap<String, PipelineStageResult>,
    working_model: Option<PipelineStageResult>,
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
        "DetectEdgesCanny" => detect_edges_canny(stage, state),
        "DetectEdgesRobertsCross" => detect_edges_roberts_cross(state),
        "DetectEdgesLaplacian" => detect_edges_laplacian(state),
        "HistogramEqualizeAdaptive" => histogram_equalize_adaptive(stage, state),
        "DetectCircularSymmetry" => detect_circular_symmetry(stage, state),
        "FindContours" => find_contours(stage, state),
        "FilterContours" => filter_contours(stage, state),
        "DetectCirclesHough" => detect_circles_hough(stage, state),
        "DetectLinesHough" => detect_lines_hough(stage, state),
        "DrawContours" => draw_contours(stage, state),
        "DrawCircles" => draw_circles(stage, state),
        "DrawEllipses" => draw_ellipses(stage, state),
        "DrawKeyPoints" => draw_key_points(stage, state),
        "DrawTemplateMatches" => draw_template_matches(stage, state),
        "ImageWrite" => image_write(stage, state),
        "ImageCapture" => image_capture(stage, state),
        "ImageRecall" => image_recall(stage, state),
        "Add" => add_images(stage, state),
        "ImageRead" => image_read(stage, state),
        "ImageWriteDebug" => image_write_debug(stage, state),
        "ReadPartTemplateImage" => read_part_template_image(stage, state),
        "ComposeResult" => compose_result(stage, state),
        "MaskModel" => mask_model(stage, state),
        "ClosestModel" => closest_model(stage, state),
        "CreateModelTemplateImage" => create_model_template_image(stage, state),
        "WritePartTemplateImage" => write_part_template_image(stage, state),
        "MatchTemplate" => match_template_stage(stage, state),
        "MatchPartTemplate" => match_part_template_stage(stage, state),
        "MatchPartsTemplate" => match_parts_template_stage(stage, state),
        "FilterRects" => filter_rects(stage, state),
        "AffineWarp" => affine_warp(stage, state),
        "AffineUnwarp" => affine_unwarp(stage, state),
        "ReadModelProperty" => read_model_property(stage, state),
        "MinEnclosingCircle" => min_enclosing_circle(stage, state),
        "MinAreaRectContours" => min_area_rect_contours(stage, state),
        "FitEllipseContours" => fit_ellipse_contours(stage, state),
        "ConvertModelToKeyPoints" => convert_model_to_key_points(stage, state),
        "ConvertModelToPoints" => convert_model_to_points(stage, state),
        "DilateModel" => dilate_model(stage, state),
        "SelectSingleRect" => select_single_rect(stage, state),
        "SizeCheck" => size_check(stage, state),
        "OrientRotatedRects" => orient_rotated_rects(stage, state),
        "DrawRotatedRects" => draw_rotated_rects(stage, state),
        "SimpleOcr" => simple_ocr(stage, state),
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
        "Bgr2Hsv" | "Bgr2HsvFull" => {
            let scale = if conversion.ends_with("Full") {
                255.0
            } else {
                180.0
            };
            for pixel in state.image.pixels_mut() {
                let (h, s, v) = rgb_to_hsv_scaled(pixel.0, scale);
                *pixel = Rgb([h, s, v]);
            }
            state.format = ImageFormat::Color;
        }
        "Hsv2Bgr" | "Hsv2BgrFull" => {
            let scale = if conversion.ends_with("Full") {
                255.0
            } else {
                180.0
            };
            for pixel in state.image.pixels_mut() {
                *pixel = Rgb(hsv_to_rgb_scaled(pixel.0, scale));
            }
            state.format = ImageFormat::Color;
        }
        "Bgr2Hls" | "Bgr2HlsFull" => {
            let scale = if conversion.ends_with("Full") {
                255.0
            } else {
                180.0
            };
            for pixel in state.image.pixels_mut() {
                let (h, l, s) = rgb_to_hls_scaled(pixel.0, scale);
                *pixel = Rgb([h, l, s]);
            }
            state.format = ImageFormat::Color;
        }
        "Hls2Bgr" | "Hls2BgrFull" => {
            let scale = if conversion.ends_with("Full") {
                255.0
            } else {
                180.0
            };
            for pixel in state.image.pixels_mut() {
                *pixel = Rgb(hls_to_rgb_scaled(pixel.0, scale));
            }
            state.format = ImageFormat::Color;
        }
        other => {
            bail!(
                "unknown ConvertColor conversion {other:?}; expected one of Bgr2Gray, Rgb2Gray, Gray2Bgr, Gray2Rgb, Bgr2Hls, Hls2Bgr, Bgr2HlsFull, Hls2BgrFull, Bgr2Hsv, Hsv2Bgr, Bgr2HsvFull, Hsv2BgrFull"
            );
        }
    }
    Ok(())
}

/// Fixed-point reciprocal tables used by OpenCV `RGB2HSV_b` (OpenCV 4.5.5,
/// `color_hsv.simd.hpp`).
struct HsvTables {
    sdiv: [i32; 256],
    hdiv_180: [i32; 256],
    hdiv_256: [i32; 256],
}

fn hsv_tables() -> &'static HsvTables {
    static TABLES: std::sync::OnceLock<HsvTables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables = HsvTables {
            sdiv: [0; 256],
            hdiv_180: [0; 256],
            hdiv_256: [0; 256],
        };
        for i in 1..256 {
            let denominator = i as f64;
            tables.sdiv[i] = (f64::from(255 << 12) / denominator)
                .round_ties_even()
                .clamp(0.0, f64::from(i32::MAX)) as i32;
            tables.hdiv_180[i] = (f64::from(180 << 12) / (6.0 * denominator))
                .round_ties_even()
                .clamp(0.0, f64::from(i32::MAX)) as i32;
            tables.hdiv_256[i] = (f64::from(256 << 12) / (6.0 * denominator))
                .round_ties_even()
                .clamp(0.0, f64::from(i32::MAX)) as i32;
        }
        tables
    })
}

fn rgb_to_hsv_scaled([red, green, blue]: [u8; 3], hue_scale: f64) -> (u8, u8, u8) {
    const HSV_SHIFT: i32 = 12;
    let hue_range = if hue_scale > 180.0 { 256 } else { 180 };
    let tables = hsv_tables();
    let hdiv = if hue_range == 180 {
        &tables.hdiv_180
    } else {
        &tables.hdiv_256
    };
    let (r, g, b) = (i32::from(red), i32::from(green), i32::from(blue));
    let value = r.max(g).max(b);
    let minimum = r.min(g).min(b);
    let diff = value - minimum;
    let saturation = ((diff * tables.sdiv[value as usize] + (1 << (HSV_SHIFT - 1))) >> HSV_SHIFT)
        .clamp(0, 255) as u8;
    let mut hue = if value == r {
        g - b
    } else if value == g {
        b - r + 2 * diff
    } else {
        r - g + 4 * diff
    };
    hue = (hue * hdiv[diff as usize] + (1 << (HSV_SHIFT - 1))) >> HSV_SHIFT;
    if hue < 0 {
        hue += hue_range;
    }
    (hue.clamp(0, 255) as u8, saturation, value as u8)
}

fn hsv_to_rgb_scaled([hue, saturation, value]: [u8; 3], hue_scale: f64) -> [u8; 3] {
    // OpenCV 4.5.5 `HSV2RGB_b` uses hue range 180 for HSV2BGR and 255 for
    // HSV2BGR_FULL (`color_hsv.simd.hpp`). The scalar path rounds the float
    // channels with `cvRound` (round to nearest, ties to even).
    let hue_range = if hue_scale > 180.0 { 255.0 } else { 180.0 };
    let hscale = 6.0f32 / hue_range;
    let s = f32::from(saturation) * (1.0 / 255.0);
    let v = f32::from(value) * (1.0 / 255.0);
    let channel = |component: f32| (component * 255.0).clamp(0.0, 255.0).round_ties_even() as u8;
    if saturation == 0 {
        return [channel(v), channel(v), channel(v)];
    }
    let mut h = f32::from(hue) * hscale;
    h %= 6.0;
    let floor_sector = h.floor();
    let mut sector = floor_sector as i32;
    let mut frac = h - floor_sector;
    if !(0..6).contains(&sector) {
        sector = 0;
        frac = 0.0;
    }
    let tab = [
        v,
        v * (1.0 - s),
        v * (1.0 - s * frac),
        v * (1.0 - s * (1.0 - frac)),
    ];
    const SECTOR_DATA: [[usize; 3]; 6] = [
        [1, 3, 0],
        [1, 0, 2],
        [3, 0, 1],
        [0, 2, 1],
        [0, 1, 3],
        [2, 1, 0],
    ];
    let data = SECTOR_DATA[sector as usize];
    [
        channel(tab[data[2]]),
        channel(tab[data[1]]),
        channel(tab[data[0]]),
    ]
}

fn rgb_to_hls_scaled([red, green, blue]: [u8; 3], hue_scale: f64) -> (u8, u8, u8) {
    let (r, g, b) = (f64::from(red), f64::from(green), f64::from(blue));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let lightness = (max + min) * 0.5;
    if delta == 0.0 {
        return (0, lightness.round().clamp(0.0, 255.0) as u8, 0);
    }
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let hue = (hue.rem_euclid(360.0) * hue_scale / 360.0)
        .round()
        .clamp(0.0, hue_scale) as u8;
    let l = lightness / 255.0;
    let denominator = 1.0 - (2.0 * l - 1.0).abs();
    let saturation = if denominator > 0.0 {
        (delta / denominator).round().clamp(0.0, 255.0) as u8
    } else {
        0
    };
    (hue, lightness.round().clamp(0.0, 255.0) as u8, saturation)
}

fn hls_to_rgb_scaled([hue, lightness, saturation]: [u8; 3], hue_scale: f64) -> [u8; 3] {
    if saturation == 0 {
        return [lightness, lightness, lightness];
    }
    let h = f64::from(hue) * 360.0 / hue_scale;
    let l = f64::from(lightness) / 255.0;
    let s = f64::from(saturation) / 255.0;
    let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = chroma * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - chroma * 0.5;
    let sector = (h / 60.0).floor() as i32 % 6;
    let (r, g, b) = match sector {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    [r + m, g + m, b + m].map(|component| (component * 255.0).round().clamp(0.0, 255.0) as u8)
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
    let method = string_property_any(stage, &["adaptiveMethod", "adaptive-method"])?
        .unwrap_or_else(|| "Mean".to_owned());
    ensure!(
        matches!(method.as_str(), "Mean" | "Gaussian"),
        "unknown adaptiveMethod {method:?}; expected Mean or Gaussian"
    );
    let invert = bool_property_any(stage, &["invert"])?.unwrap_or(false);
    let block_size = int_property_any(stage, &["blockSize", "block-size"])?.unwrap_or(127);
    ensure!(
        block_size >= 3 && block_size % 2 == 1,
        "blockSize must be an odd integer >= 3, got {block_size}"
    );
    let c_parm = int_property_any(stage, &["cParm", "c-parm"])?.unwrap_or(80);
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
            // OpenCV adaptiveThreshold computes the local mean in the 8-bit
            // working depth, subtracts the constant with saturation, and then
            // compares against that quantized threshold.
            let mean = local[index].round_ties_even().clamp(0.0, 255.0) as i64;
            let threshold = (mean - c_parm).clamp(0, 255);
            let above = i64::from(pixel.0[channel]) > threshold;
            let value = if above ^ invert { 255 } else { 0 };
            pixel.0[channel] = value;
        }
    }
    state.image = output;
    Ok(())
}

fn blur_gaussian(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let kernel_size = int_property_any(stage, &["kernelSize", "kernel-size"])?.unwrap_or(3);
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
    let kernel_size = int_property_any(stage, &["kernelSize", "kernel-size"])?.unwrap_or(3);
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
                    // OpenCV's 3x3/5x5 medianBlur sort network clamps border coordinates.
                    let sy =
                        border_index(y as i64 + dy as i64 - radius as i64, h, Border::Replicate);
                    for dx in 0..=2 * radius {
                        let sx = border_index(
                            x as i64 + dx as i64 - radius as i64,
                            w,
                            Border::Replicate,
                        );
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
    let radians = degrees * std::f64::consts::PI / 180.0;
    let (sin, cos) = radians.sin_cos();
    // Match Java's RotatedRect.points()/boundingRect() double-precision
    // corner calculation, including its floor/ceil and +1 rounding behavior.
    let half_sin = sin * 0.5;
    let half_cos = cos * 0.5;
    let sw = f64::from(width);
    let sh = f64::from(height);
    let p0x = cx - half_sin * sh - half_cos * sw;
    let p0y = cy + half_cos * sh - half_sin * sw;
    let p1x = cx + half_sin * sh - half_cos * sw;
    let p1y = cy - half_cos * sh - half_sin * sw;
    let xs = [p0x, p1x, 2.0 * cx - p0x, 2.0 * cx - p1x];
    let ys = [p0y, p1y, 2.0 * cy - p0y, 2.0 * cy - p1y];
    let min_x = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let max_x = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
    let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let out_width = (max_x.ceil() - min_x.floor() + 1.0) as u32;
    let out_height = (max_y.ceil() - min_y.floor() + 1.0) as u32;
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

fn stage_name_property_any(stage: &CvStage, names: &[&str]) -> Result<Option<String>> {
    match property_any_value(stage, names) {
        None => Ok(None),
        Some(PipelineValue::String(value)) => Ok(Some(value.clone())),
        Some(PipelineValue::Integer(value)) => Ok(Some(value.to_string())),
        Some(PipelineValue::Number(value)) if value.is_finite() => Ok(Some(value.to_string())),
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
    let mut saturation_min = channel(
        int_property_any(stage, &["saturation-min", "saturationMin"])?.unwrap_or(0),
        "saturationMin",
    )?;
    let mut saturation_max = channel(
        int_property_any(stage, &["saturation-max", "saturationMax"])?.unwrap_or(255),
        "saturationMax",
    )?;
    let mut value_min = channel(
        int_property_any(stage, &["value-min", "valueMin"])?.unwrap_or(0),
        "valueMin",
    )?;
    let mut value_max = channel(
        int_property_any(stage, &["value-max", "valueMax"])?.unwrap_or(255),
        "valueMax",
    )?;
    let soft_edge = int_property_any(stage, &["soft-edge", "softEdge"])?.unwrap_or(0);
    ensure!(
        soft_edge >= 0,
        "softEdge must not be negative, got {soft_edge}"
    );
    let soft_factor = number_property_any(stage, &["soft-factor", "softFactor"])?.unwrap_or(1.0);
    ensure!(soft_factor.is_finite(), "softFactor must be finite");
    // Java clamps negative values to zero; values above one remain allowed.
    let soft_factor = soft_factor.max(0.0);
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
    // Like Java, this stage interprets the working image channels directly as
    // HSV. Pipelines convert the image to HSV space (for example with
    // ConvertColor Bgr2HsvFull) before MaskHsv.
    let source = state.image.clone();
    let hsv_values: Vec<(u8, u8, u8)> = source
        .pixels()
        .map(|pixel| (pixel.0[0], pixel.0[1], pixel.0[2]))
        .collect();
    if auto {
        auto_adjust_hsv(
            &hsv_values,
            fraction,
            &mut hue_min,
            &mut hue_max,
            &mut saturation_min,
            &mut saturation_max,
            &mut value_min,
            &mut value_max,
        );
    }
    let (width, height) = source.dimensions();
    if soft_edge > 0 || soft_factor < 1.0 {
        let complement = 1.0 - soft_factor;
        let floor = (complement * 255.999) as u8;
        let factor_one = soft_factor == 1.0;
        let hue_all = hue_min == 0 && hue_max == 255;
        let saturation_min_extended = if saturation_min == 0 {
            saturation_min - soft_edge
        } else {
            saturation_min
        };
        let saturation_max_extended = if saturation_max == 255 {
            saturation_max + soft_edge
        } else {
            saturation_max
        };
        let value_min_extended = if value_min == 0 {
            value_min - soft_edge
        } else {
            value_min
        };
        let value_max_extended = if value_max == 255 {
            value_max + soft_edge
        } else {
            value_max
        };
        let hue_mid = if hue_all {
            128
        } else if hue_min <= hue_max {
            (hue_min + hue_max) / 2
        } else {
            ((256 + hue_min + hue_max) / 2) & 0xFF
        };
        let hue_span = if hue_all {
            128
        } else {
            0.max((((hue_max - hue_min) & 0xFF) + 1) / 2 - soft_edge / 2)
        };
        let saturation_mid = (saturation_min_extended + saturation_max_extended) / 2;
        let saturation_span =
            0.max((saturation_max_extended - saturation_min_extended + 1) / 2 - soft_edge / 2);
        let value_mid = (value_min_extended + value_max_extended) / 2;
        let value_span = 0.max((value_max_extended - value_min_extended + 1) / 2 - soft_edge / 2);
        let soft_edge_sq = soft_edge * soft_edge;
        let mut output = RgbImage::new(width, height);
        for (index, &(hue, saturation, value)) in hsv_values.iter().enumerate() {
            let x = (index as u32) % width;
            let y = (index as u32) / width;
            let hue_ds = (i64::from(hue) - hue_mid).abs();
            let hue_d = 0.max((if hue_ds < 128 { hue_ds } else { 256 - hue_ds }) - hue_span);
            let saturation_d =
                0.max((i64::from(saturation) - saturation_mid).abs() - saturation_span);
            let value_d = 0.max((i64::from(value) - value_mid).abs() - value_span);
            let sq = hue_d * hue_d + saturation_d * saturation_d + value_d * value_d;
            let mut mask_value = 255_u8;
            let mut factor = 1.0_f64;
            if sq >= soft_edge_sq || sq == 0 {
                if (sq == 0) ^ invert {
                    if factor_one {
                        factor = 0.0;
                    } else {
                        factor = complement;
                    }
                    mask_value = floor;
                }
            } else {
                let mut d = (std::f64::consts::PI * (sq as f64).sqrt() / soft_edge as f64).cos()
                    * -0.5
                    + 0.5;
                if invert {
                    d = 1.0 - d;
                }
                let f = soft_factor * d + complement;
                factor = f;
                mask_value = (255.999 * f) as u8;
            }
            if binary_mask {
                *output.get_pixel_mut(x, y) = Rgb([mask_value, mask_value, mask_value]);
            } else if factor == 0.0 {
                *output.get_pixel_mut(x, y) = Rgb([0, 0, 0]);
            } else if factor < 1.0 {
                let pixel = source.get_pixel(x, y).0;
                *output.get_pixel_mut(x, y) = Rgb([
                    (f64::from(pixel[0]) * factor) as u8,
                    (f64::from(pixel[1]) * factor) as u8,
                    (f64::from(pixel[2]) * factor) as u8,
                ]);
            } else {
                *output.get_pixel_mut(x, y) = Rgb(source.get_pixel(x, y).0);
            }
        }
        state.image = output;
        if binary_mask {
            state.format = ImageFormat::Gray;
        }
        return Ok(());
    }
    let hue_in_range = |hue: i64| -> bool {
        if hue_min <= hue_max {
            hue >= hue_min && hue <= hue_max
        } else {
            hue >= hue_min || hue <= hue_max
        }
    };
    let output = RgbImage::from_fn(width, height, |x, y| {
        let pixel = source.get_pixel(x, y).0;
        let (hue, saturation, value) = hsv_values[(y * width + x) as usize];
        let in_range = hue_in_range(i64::from(hue))
            && i64::from(saturation) >= saturation_min
            && i64::from(saturation) <= saturation_max
            && i64::from(value) >= value_min
            && i64::from(value) <= value_max;
        let keep = if invert { in_range } else { !in_range };
        if binary_mask {
            if keep {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        } else if keep {
            Rgb(pixel)
        } else {
            Rgb([0, 0, 0])
        }
    });
    state.image = output;
    if binary_mask {
        state.format = ImageFormat::Gray;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn auto_adjust_hsv(
    pixels: &[(u8, u8, u8)],
    fraction: f64,
    hue_min: &mut i64,
    hue_max: &mut i64,
    saturation_min: &mut i64,
    saturation_max: &mut i64,
    value_min: &mut i64,
    value_max: &mut i64,
) {
    let total = pixels.len();
    let selected = pixels.iter().filter(|(_, _, value)| *value != 0).count();
    let originally_masked = (total - selected) as f64;
    let amount_to_mask = fraction * selected as f64;
    let mut histograms = [[0.0_f64; 256]; 3];
    for &(hue, saturation, value) in pixels {
        if value != 0 {
            histograms[0][usize::from(hue)] += 1.0;
            histograms[1][usize::from(saturation)] += 1.0;
            histograms[2][usize::from(value)] += 1.0;
        }
    }
    for histogram in &mut histograms {
        histogram[0] -= originally_masked;
    }
    let peak = |histogram: &[f64; 256]| -> usize {
        let mut best_index = 0;
        let mut best_value = f64::NEG_INFINITY;
        for (index, &value) in histogram.iter().enumerate() {
            if value > best_value {
                best_value = value;
                best_index = index;
            }
        }
        best_index
    };
    let hue_peak = peak(&histograms[0]);
    let (h_min, h_max) = hue_histogram_limits(&histograms[0], hue_peak, amount_to_mask);
    *hue_min = h_min;
    *hue_max = h_max;
    let saturation_peak = peak(&histograms[1]);
    let (s_min, s_max) = linear_histogram_limits(&histograms[1], saturation_peak, amount_to_mask);
    *saturation_min = s_min;
    *saturation_max = s_max;
    let value_peak = peak(&histograms[2]);
    let (v_min, v_max) = linear_histogram_limits(&histograms[2], value_peak, amount_to_mask);
    *value_min = v_min;
    *value_max = v_max;
}

fn hue_histogram_limits(histogram: &[f64; 256], peak: usize, amount_to_mask: f64) -> (i64, i64) {
    if amount_to_mask == 0.0 {
        return (-1, -1);
    }
    let mut amount_masked = 0.0;
    let mut current_level;
    let mut last_level = f64::MAX;
    let mut start = peak as i64;
    let mut end = (peak as i64 - 1 + 256) % 256;
    let mut up_down = true;
    let mut iterations = 0;
    while amount_masked < amount_to_mask && iterations <= 1024 {
        if up_down {
            end = (end + 1).rem_euclid(256);
            current_level = histogram[end as usize];
            amount_masked += current_level;
        } else {
            start = (start - 1 + 256).rem_euclid(256);
            current_level = histogram[start as usize];
            amount_masked += current_level;
        }
        if current_level <= last_level {
            last_level = current_level;
            up_down = !up_down;
        }
        iterations += 1;
    }
    (start, end)
}

fn linear_histogram_limits(histogram: &[f64; 256], peak: usize, amount_to_mask: f64) -> (i64, i64) {
    if amount_to_mask == 0.0 {
        return (-1, -1);
    }
    let mut amount_masked = 0.0;
    let mut current_level;
    let mut last_level = f64::MAX;
    let mut start = peak as i64;
    let mut end = peak as i64 - 1;
    let mut up_down = true;
    let mut iterations = 0;
    while amount_masked < amount_to_mask && (start > 0 || end < 255) && iterations <= 1024 {
        if up_down {
            if end < 255 {
                end += 1;
                current_level = histogram[end as usize];
                amount_masked += current_level;
                if current_level < last_level && start > 0 {
                    last_level = current_level;
                    up_down = !up_down;
                }
            } else {
                up_down = false;
            }
        } else if start > 0 {
            start -= 1;
            current_level = histogram[start as usize];
            amount_masked += current_level;
            if current_level < last_level && end < 255 {
                last_level = current_level;
                up_down = !up_down;
            }
        } else {
            up_down = true;
        }
        iterations += 1;
    }
    (start, end)
}

fn histogram_equalize(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let selection = string_property_any(stage, &["channels-to-equalize", "channelsToEqualize"])?
        .unwrap_or_else(|| "All".to_owned());
    // Java selects channels of the OpenCV BGR Mat. Rust stores RGB, so First
    // (blue) maps to channel 2, Second to 1, and Third (red) to channel 0.
    let selected = match selection.as_str() {
        "First" => [false, false, true],
        "Second" => [false, true, false],
        "Third" => [true, false, false],
        "FirstAndSecond" => [false, true, true],
        "FirstAndThird" => [true, false, true],
        "SecondAndThird" => [true, true, false],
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

fn histogram_equalize_adaptive(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let selection = string_property_any(stage, &["channelsToEqualize", "channels-to-equalize"])?
        .unwrap_or_else(|| "All".to_owned());
    let mask = match selection.as_str() {
        "First" => 0b001,
        "Second" => 0b010,
        "Third" => 0b100,
        "FirstAndSecond" => 0b011,
        "FirstAndThird" => 0b101,
        "SecondAndThird" => 0b110,
        "All" => 0b111,
        other => bail!(
            "unknown channelsToEqualize {other:?}; expected First, Second, Third, FirstAndSecond, FirstAndThird, SecondAndThird, or All"
        ),
    };
    // The Java stage selects channels of the OpenCV BGR Mat. Rust stores RGB,
    // so map First (blue) to channel 2 and Third (red) to channel 0.
    let mask = if state.format == ImageFormat::Gray {
        0b001
    } else {
        ((mask & 0b001) << 2) | (mask & 0b010) | ((mask & 0b100) >> 2)
    };
    let clip_limit = number_property_any(stage, &["clipLimit", "clip-limit"])?.unwrap_or(2.0);
    ensure!(
        clip_limit > 0.0,
        "clipLimit must be positive, got {clip_limit}"
    );
    let tile_rows =
        int_property_any(stage, &["numberOfTileRows", "number-of-tile-rows"])?.unwrap_or(10);
    let tile_cols =
        int_property_any(stage, &["numberOfTileCols", "number-of-tile-cols"])?.unwrap_or(16);
    ensure!(
        tile_rows > 0 && tile_cols > 0,
        "numberOfTileRows and numberOfTileCols must be positive"
    );
    let output = crate::vision::image_filters::clahe(
        &state.image,
        mask,
        clip_limit,
        tile_rows as usize,
        tile_cols as usize,
    );
    state.image = if state.format == ImageFormat::Gray {
        RgbImage::from_fn(output.width(), output.height(), |x, y| {
            let value = output.get_pixel(x, y).0[0];
            Rgb([value, value, value])
        })
    } else {
        output
    };
    Ok(())
}

fn circular_symmetry_round_i32(value: f64) -> i32 {
    // Java Math.round: round half up (towards positive infinity for ties).
    (value + 0.5).floor() as i32
}

fn circular_symmetry_object_value<'a>(object: &'a PipelineObject, name: &str) -> Option<&'a str> {
    object
        .attributes
        .iter()
        .rev()
        .find(|attribute| attribute.name == name)
        .map(|attribute| attribute.value.as_str())
        .or_else(|| {
            object
                .children
                .iter()
                .rev()
                .find(|child| child.name == name)
                .and_then(|child| child.text.as_deref())
        })
}

fn circular_symmetry_length_pixels(
    key: &str,
    object: &PipelineObject,
    state: &ExecutionState,
) -> Result<f64> {
    if let Some(class_name) = object.class_name() {
        let short = class_name.rsplit('.').next().unwrap_or(class_name);
        ensure!(
            short == "Length",
            "pipeline property {key:?} must be a number or length"
        );
    }
    let value_text = circular_symmetry_object_value(object, "value")
        .with_context(|| format!("pipeline property {key:?} length has no value"))?;
    let value = value_text
        .trim()
        .parse::<f64>()
        .with_context(|| format!("pipeline property {key:?} has invalid length value"))?;
    ensure!(
        value.is_finite(),
        "pipeline property {key:?} must have a finite length"
    );
    let units_text = circular_symmetry_object_value(object, "units")
        .with_context(|| format!("pipeline property {key:?} length has no units"))?;
    let units = LengthUnit::parse(units_text.trim()).with_context(|| {
        format!("pipeline property {key:?} has unknown length units {units_text:?}")
    })?;
    let units_per_pixel = state
        .context
        .units_per_pixel_mm
        .with_context(|| format!("pipeline property {key:?} requires camera units_per_pixel_mm"))?;
    ensure!(
        units_per_pixel[0].is_finite()
            && units_per_pixel[1].is_finite()
            && units_per_pixel[0] > 0.0
            && units_per_pixel[1] > 0.0,
        "pipeline property {key:?} requires positive camera units_per_pixel_mm, got {units_per_pixel:?}"
    );
    let average_units_per_pixel = (units_per_pixel[0] + units_per_pixel[1]) * 0.5;
    Ok(value * units.millimeters_per_unit() / average_units_per_pixel)
}

fn circular_symmetry_double_override(state: &ExecutionState, key: &str) -> Result<Option<f64>> {
    let Some(value) = state.context.properties.get(key) else {
        return Ok(None);
    };
    let number = match value {
        PipelineValue::Integer(number) => *number as f64,
        PipelineValue::Number(number) if number.is_finite() => *number,
        PipelineValue::Object(object) => circular_symmetry_length_pixels(key, object, state)?,
        _ => bail!("pipeline property {key:?} must be a number or length"),
    };
    ensure!(
        number.is_finite(),
        "pipeline property {key:?} must be finite"
    );
    Ok(Some(number))
}

fn circular_symmetry_int_override(state: &ExecutionState, key: &str) -> Result<Option<i32>> {
    let Some(value) = state.context.properties.get(key) else {
        return Ok(None);
    };
    let number = match value {
        PipelineValue::Integer(number) => return Ok(Some(*number as i32)),
        PipelineValue::Number(number) if number.is_finite() => *number,
        PipelineValue::Object(object) => circular_symmetry_length_pixels(key, object, state)?,
        _ => bail!("pipeline property {key:?} must be a number or length"),
    };
    ensure!(
        number.is_finite(),
        "pipeline property {key:?} must be finite"
    );
    Ok(Some(circular_symmetry_round_i32(number)))
}

fn circular_symmetry_location_pixels(
    key: &str,
    location: &PipelineLocation,
    state: &ExecutionState,
) -> Result<(f64, f64)> {
    let units_text = location
        .units
        .as_deref()
        .with_context(|| format!("pipeline property {key:?} location has no units"))?;
    let units = LengthUnit::parse(units_text.trim()).with_context(|| {
        format!("pipeline property {key:?} has unknown location units {units_text:?}")
    })?;
    let units_per_pixel = state
        .context
        .units_per_pixel_mm
        .with_context(|| format!("pipeline property {key:?} requires camera units_per_pixel_mm"))?;
    ensure!(
        units_per_pixel[0].is_finite()
            && units_per_pixel[1].is_finite()
            && units_per_pixel[0] > 0.0
            && units_per_pixel[1] > 0.0,
        "pipeline property {key:?} requires positive camera units_per_pixel_mm, got {units_per_pixel:?}"
    );
    let offset_x = location.x.unwrap_or(0.0) * units.millimeters_per_unit();
    let offset_y = location.y.unwrap_or(0.0) * units.millimeters_per_unit();
    let (width, height) = state.image.dimensions();
    let x = f64::from(width) * 0.5 + offset_x / units_per_pixel[0];
    let y = f64::from(height) * 0.5 - offset_y / units_per_pixel[1];
    ensure!(
        x.is_finite() && y.is_finite(),
        "pipeline property {key:?} must be finite"
    );
    Ok((x, y))
}

fn circular_symmetry_point_object_pixels(key: &str, object: &PipelineObject) -> Result<(f64, f64)> {
    let coordinate = |name: &str| -> Result<f64> {
        let text = circular_symmetry_object_value(object, name)
            .with_context(|| format!("pipeline property {key:?} point has no {name}"))?;
        let value = text
            .trim()
            .parse::<f64>()
            .with_context(|| format!("pipeline property {key:?} has invalid point {name}"))?;
        ensure!(
            value.is_finite(),
            "pipeline property {key:?} must be finite"
        );
        Ok(value)
    };
    Ok((coordinate("x")?, coordinate("y")?))
}

fn circular_symmetry_center_override(
    state: &ExecutionState,
    key: &str,
) -> Result<Option<(f64, f64)>> {
    let Some(value) = state.context.properties.get(key) else {
        return Ok(None);
    };
    let center = match value {
        PipelineValue::Location(location) => {
            circular_symmetry_location_pixels(key, location, state)?
        }
        PipelineValue::Object(object) => circular_symmetry_point_object_pixels(key, object)?,
        _ => bail!("pipeline property {key:?} must be a point or location"),
    };
    Ok(Some(center))
}

fn detect_circular_symmetry(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    use crate::vision::circular_symmetry::{
        CircularSymmetryOptions, SymmetryScore, find_circular_symmetry_in_place,
    };
    let score = string_property_any(stage, &["symmetryScore", "symmetry-score"])?
        .unwrap_or_else(|| "OverallVarianceVsRingVarianceSum".to_owned());
    let symmetry_score = SymmetryScore::parse(&score).map_err(anyhow::Error::msg)?;
    let property_name =
        string_property_any(stage, &["propertyName", "property-name"])?.unwrap_or_default();
    let outer_margin = number_property_any(stage, &["outerMargin", "outer-margin"])?.unwrap_or(0.2);
    let inner_margin = number_property_any(stage, &["innerMargin", "inner-margin"])?.unwrap_or(0.4);
    let diagnostics = bool_property_any(stage, &["diagnostics"])?.unwrap_or(false);
    let heat_map = bool_property_any(stage, &["heatMap", "heat-map"])?.unwrap_or(false);
    let mut min_diameter =
        int_property_any(stage, &["minDiameter", "min-diameter"])?.unwrap_or(10) as i32;
    let mut max_diameter =
        int_property_any(stage, &["maxDiameter", "max-diameter"])?.unwrap_or(100) as i32;
    let mut max_distance =
        int_property_any(stage, &["maxDistance", "max-distance"])?.unwrap_or(100) as i32;
    let mut search_width =
        int_property_any(stage, &["searchWidth", "search-width"])?.unwrap_or(0) as i32;
    let mut search_height =
        int_property_any(stage, &["searchHeight", "search-height"])?.unwrap_or(0) as i32;
    let max_target_count =
        int_property_any(stage, &["maxTargetCount", "max-target-count"])?.unwrap_or(1) as i32;
    let min_symmetry = number_property_any(stage, &["minSymmetry", "min-symmetry"])?.unwrap_or(1.2);
    let corr_symmetry =
        number_property_any(stage, &["corrSymmetry", "corr-symmetry"])?.unwrap_or(0.0);
    let sub_sampling =
        int_property_any(stage, &["subSampling", "sub-sampling"])?.unwrap_or(8) as i32;
    let super_sampling =
        int_property_any(stage, &["superSampling", "super-sampling"])?.unwrap_or(1) as i32;
    let mut center = None;

    if !property_name.is_empty() {
        let diameter_key = format!("{property_name}.diameter");
        if let Some(diameter) = circular_symmetry_double_override(state, &diameter_key)? {
            if diameter.is_finite() {
                min_diameter = circular_symmetry_round_i32(diameter * (1.0 - inner_margin));
                max_diameter = circular_symmetry_round_i32(diameter * (1.0 + outer_margin));
            }
        }
        let max_distance_key = format!("{property_name}.maxDistance");
        if let Some(value) = circular_symmetry_int_override(state, &max_distance_key)? {
            max_distance = value;
        }
        let search_width_key = format!("{property_name}.searchWidth");
        if let Some(value) = circular_symmetry_int_override(state, &search_width_key)? {
            search_width = value;
        }
        let search_height_key = format!("{property_name}.searchHeight");
        if let Some(value) = circular_symmetry_int_override(state, &search_height_key)? {
            search_height = value;
        }
        let center_key = format!("{property_name}.center");
        if let Some(value) = circular_symmetry_center_override(state, &center_key)? {
            center = Some(value);
        }
    }
    if search_width <= 0 {
        search_width = max_distance.saturating_mul(2);
    }
    if search_height <= 0 {
        search_height = max_distance.saturating_mul(2);
    }

    let options = CircularSymmetryOptions {
        min_diameter,
        max_diameter,
        max_distance,
        search_width,
        search_height,
        max_target_count,
        min_symmetry,
        corr_symmetry,
        sub_sampling,
        super_sampling,
        symmetry_score,
        center,
        diagnostics,
        heat_map,
        grayscale: state.format == ImageFormat::Gray,
    };
    let output = find_circular_symmetry_in_place(&mut state.image, &options);
    let circles = output
        .matches
        .iter()
        .map(|found| DetectedCircle {
            x: found.x,
            y: found.y,
            diameter: found.diameter,
        })
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Circles(circles));
    Ok(())
}

struct ScaledOcrInput {
    image: RgbImage,
    rescale: f64,
    scale_pt: f64,
}

fn ocr_scaled_input(
    original: &RgbImage,
    units_per_pixel_y: f64,
    font_max_pixel_size: i32,
    font_size_pt: f64,
) -> ScaledOcrInput {
    let mut scale_pt = (25.4 / 72.0) / units_per_pixel_y;
    let mut rescale = 1.0;
    let max_pixel_size = f64::from(font_max_pixel_size);
    if font_max_pixel_size >= 7 && max_pixel_size < 0.5 * rescale * scale_pt * font_size_pt {
        rescale = max_pixel_size / (rescale * scale_pt * font_size_pt);
    }
    if rescale != 1.0 {
        let width = ((original.width() as f64) * rescale).round().max(1.0) as u32;
        let height = ((original.height() as f64) * rescale).round().max(1.0) as u32;
        let image = image::imageops::resize(
            original,
            width,
            height,
            image::imageops::FilterType::Triangle,
        );
        scale_pt *= rescale;
        ScaledOcrInput {
            image,
            rescale,
            scale_pt,
        }
    } else {
        ScaledOcrInput {
            image: original.clone(),
            rescale,
            scale_pt,
        }
    }
}

fn ocr_override_string(key: &str, value: &PipelineValue) -> Result<String> {
    match value {
        PipelineValue::String(text) => Ok(text.clone()),
        PipelineValue::Integer(number) => Ok(number.to_string()),
        PipelineValue::Number(number) if number.is_finite() => Ok(number.to_string()),
        _ => bail!("pipeline property {key:?} must be a string"),
    }
}

fn ocr_override_number(key: &str, value: &PipelineValue) -> Result<f64> {
    match value {
        PipelineValue::Integer(number) => Ok(*number as f64),
        PipelineValue::Number(number) if number.is_finite() => Ok(*number),
        _ => bail!("pipeline property {key:?} must be a finite number"),
    }
}

/// Pure-Rust port of Java `SimpleOcr.process` and `performOcr`.
fn simple_ocr(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let property_name = string_property_any(stage, &["propertyName", "property-name"])?
        .unwrap_or_else(|| "SimpleOcr".to_owned());
    let alphabet = {
        let key = format!("{property_name}.alphabet");
        match state.context.properties.get(&key) {
            Some(value) => ocr_override_string(&key, value)?,
            None => string_property_any(stage, &["alphabet"])?
                .unwrap_or_else(|| crate::vision::ocr::DEFAULT_ALPHABET.to_owned()),
        }
    };
    if alphabet.is_empty() {
        // An empty alphabet disables the stage for the calling vision code.
        return Ok(());
    }
    let font_name = {
        let key = format!("{property_name}.fontName");
        match state.context.properties.get(&key) {
            Some(value) => ocr_override_string(&key, value)?,
            None => string_property_any(stage, &["fontName", "font-name"])?
                .unwrap_or_else(|| crate::vision::ocr::DEFAULT_FONT_NAME.to_owned()),
        }
    };
    if font_name.is_empty() {
        return Ok(());
    }
    if font_name == crate::vision::ocr::BARCODE_PSEUDO_FONT {
        bail!(
            "SimpleOcr barcode decoding ({}) is not ported to Rust",
            crate::vision::ocr::BARCODE_PSEUDO_FONT
        );
    }
    let font_size_pt = {
        let key = format!("{property_name}.fontSizePt");
        match state.context.properties.get(&key) {
            Some(value) => ocr_override_number(&key, value)?,
            None => number_property_any(stage, &["fontSizePt", "font-size-pt"])?.unwrap_or(7.0),
        }
    };
    if font_size_pt == 0.0 {
        return Ok(());
    }
    ensure!(
        font_size_pt.is_finite() && font_size_pt > 0.0,
        "SimpleOcr fontSizePt must be positive, got {font_size_pt}"
    );
    let font_max_pixel_size =
        int_property_any(stage, &["fontMaxPixelSize", "font-max-pixel-size"])?.unwrap_or(20) as i32;
    let auto_detect_size =
        bool_property_any(stage, &["autoDetectSize", "auto-detect-size"])?.unwrap_or(false);
    let threshold = number_property_any(stage, &["threshold"])?.unwrap_or(0.75);
    let draw_style = string_property_any(stage, &["drawStyle", "draw-style"])?
        .unwrap_or_else(|| "OverOriginalImage".to_owned());
    match draw_style.as_str() {
        "None" | "OverScaledImage" | "OverOriginalImage" => {}
        other => bail!("unknown SimpleOcr drawStyle {other:?}"),
    }
    let debug = bool_property_any(stage, &["debug"])?.unwrap_or(false);
    let units_per_pixel = state.context.units_per_pixel_mm.context(
        "SimpleOcr requires camera units_per_pixel_mm (property \"camera\" is required)",
    )?;
    ensure!(
        units_per_pixel[0].is_finite()
            && units_per_pixel[1].is_finite()
            && units_per_pixel[0] > 0.0
            && units_per_pixel[1] > 0.0,
        "SimpleOcr requires positive camera units_per_pixel_mm, got {units_per_pixel:?}"
    );
    let original = state.image.clone();
    let debug_directory = if debug {
        state.context.debug_directory.as_deref()
    } else {
        None
    };

    let mut chosen_size = font_size_pt;
    if auto_detect_size {
        let mut best: Option<(f64, f64)> = None;
        let mut test_size = font_size_pt * 0.5;
        let mut iterations = 0;
        while test_size < font_size_pt * 2.0 && iterations < 1000 {
            let scaled = ocr_scaled_input(
                &original,
                units_per_pixel[1],
                font_max_pixel_size,
                test_size,
            );
            let pixel_height = (scaled.scale_pt * test_size).round();
            let model = if pixel_height <= 0.0 {
                crate::vision::ocr::OcrModel::new("", 0, 0.0)
            } else {
                crate::vision::ocr::recognize(
                    &scaled.image,
                    &font_name,
                    pixel_height as u32,
                    &alphabet,
                    threshold,
                    None,
                )?
                .model
            };
            if model.overall_score > 0.0 {
                let better = match best {
                    None => true,
                    Some((score, _)) => score < model.overall_score,
                };
                if better {
                    best = Some((model.overall_score, test_size));
                }
            }
            test_size *= 1.05;
            iterations += 1;
        }
        if let Some((_, size)) = best {
            chosen_size = size;
        }
    }

    let scaled = ocr_scaled_input(
        &original,
        units_per_pixel[1],
        font_max_pixel_size,
        chosen_size,
    );
    let pixel_height = (scaled.scale_pt * chosen_size).round();
    let recognized = if pixel_height <= 0.0 {
        crate::vision::ocr::RecognizedText {
            model: crate::vision::ocr::OcrModel::new("", 0, 0.0),
            matches: Vec::new(),
            dud: true,
        }
    } else {
        crate::vision::ocr::recognize(
            &scaled.image,
            &font_name,
            pixel_height as u32,
            &alphabet,
            threshold,
            debug_directory,
        )?
    };
    if recognized.dud {
        // Java returns the (possibly rescaled) working image with an empty model.
        state.image = scaled.image;
        state.results.insert(
            stage.name.clone(),
            PipelineStageResult::Ocr(recognized.model),
        );
        return Ok(());
    }

    let mut output_image = if draw_style == "OverOriginalImage" {
        original
    } else {
        scaled.image
    };
    if draw_style != "None" && !recognized.matches.is_empty() {
        let (draw_scale_pt, match_scale) =
            if draw_style == "OverOriginalImage" && scaled.rescale != 1.0 {
                (scaled.scale_pt / scaled.rescale, 1.0 / scaled.rescale)
            } else {
                (scaled.scale_pt, 1.0)
            };
        let draw_pixel_height = (draw_scale_pt * chosen_size).round();
        if draw_pixel_height > 0.0 {
            let draw_font =
                crate::vision::ocr::OcrFont::load(&font_name, draw_pixel_height as u32)?;
            let denominator = 1.0 - threshold;
            for matched in &recognized.matches {
                if matched.char_num() <= 0 {
                    continue;
                }
                let score = if denominator.abs() > f64::EPSILON {
                    ((matched.score() - threshold) / denominator).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let negative = 1.0 - score;
                let color = [
                    (negative * 255.0).round().clamp(0.0, 255.0) as u8,
                    (score * 255.0).round().clamp(0.0, 255.0) as u8,
                    0,
                ];
                let x = (matched.x() * match_scale).round() as i32;
                let baseline =
                    (matched.y() * match_scale + f64::from(draw_font.ascent())).round() as i32;
                draw_font.draw_glyph(&mut output_image, x, baseline, matched.ch(), color, 0.4);
            }
        }
    }
    state.image = output_image;
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::Ocr(recognized.model),
    );
    Ok(())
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
                    let sx = border_index(i64::from(x) + dx, w, Border::Reflect101) as u32;
                    let sy = border_index(i64::from(y) + dy, h, Border::Reflect101) as u32;
                    i32::from(source.get_pixel(sx, sy).0[channel])
                };
                // OpenCV filter2D uses anchor (1, 1) for a 2x2 kernel and
                // BORDER_REFLECT_101. The two Roberts kernels are
                // [[0, 1], [-1, 0]] and [[1, 0], [0, -1]].
                let top_left = sample(-1, -1);
                let top = sample(0, -1);
                let left = sample(-1, 0);
                let center = sample(0, 0);
                let first = (top - left).abs();
                let second = (top_left - center).abs();
                *value = (first + second).min(255) as u8;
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
                    let sx = border_index(i64::from(x) + dx, w, Border::Reflect101) as u32;
                    let sy = border_index(i64::from(y) + dy, h, Border::Reflect101) as u32;
                    i32::from(source.get_pixel(sx, sy).0[channel])
                };
                let center = sample(0, 0);
                let neighbors = sample(-1, 0) + sample(1, 0) + sample(0, -1) + sample(0, 1);
                // Imgproc.Laplacian with ksize=1 computes neighbors - 4*center
                // and saturates to the 8-bit working image type.
                *value = (neighbors - 4 * center).clamp(0, 255) as u8;
            }
            *output.get_pixel_mut(x, y) = Rgb(channels);
        }
    }
    state.image = output;
    Ok(())
}

fn detect_edges_canny(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let threshold1 = number_property_any(stage, &["threshold1"])?.unwrap_or(40.0);
    let threshold2 = number_property_any(stage, &["threshold2"])?.unwrap_or(180.0);
    state.image = crate::vision::image_filters::canny(&state.image, threshold1, threshold2);
    Ok(())
}

fn find_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let mode = string_property_any(stage, &["retrievalMode", "retrieval-mode"])?
        .unwrap_or_else(|| "List".to_owned());
    let include_holes = match mode.as_str() {
        "External" => false,
        // FloodFill requires a 32-bit label image in OpenCV. On the binary
        // working image used here the equivalent result lists every contour,
        // including holes, in a deterministic order.
        "List" | "Tree" | "ConnectedComponent" | "FloodFill" => true,
        other => bail!("unknown retrievalMode {other:?}"),
    };
    let approximation =
        string_property_any(stage, &["approximationMethod", "approximation-method"])?
            .unwrap_or_else(|| "None".to_owned());
    let simplify = match approximation.as_str() {
        "None" => false,
        "Simple" => true,
        // The Teh-Chin approximation chains are approximated in pure Rust by
        // removing collinear boundary points. This keeps polygon area and
        // corner order while giving deterministic, simplified contours.
        "Tc89Kcos" | "Tc89L1" => true,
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
    let mut foreground_contours = Vec::new();
    for start in component_starts(&foreground, w, h, true, false) {
        let mut points = trace_boundary(&foreground, w, h, start);
        if simplify {
            points = simplify_collinear(points);
        }
        let area = polygon_area(&points);
        foreground_contours.push(DetectedContour {
            points,
            area,
            is_hole: false,
        });
    }
    // OpenCV's findContours prepends discovered contours, so external
    // contours appear in reverse scan order.
    foreground_contours.reverse();
    contours.extend(foreground_contours);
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
        stage_name_property_any(stage, &["contoursStageName", "contours-stage-name"])?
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
        min_area.is_finite() && max_area.is_finite(),
        "contour areas must be finite"
    );
    // Java uses exactly -1 as the "unset" sentinel (Double.MIN_VALUE /
    // Double.MAX_VALUE); other negative limits are ordinary comparisons.
    let minimum = if min_area == -1.0 {
        f64::MIN_POSITIVE
    } else {
        min_area
    };
    let maximum = if max_area == -1.0 { f64::MAX } else { max_area };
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
    let stage_name = stage_name_property_any(stage, &["contoursStageName", "contours-stage-name"])?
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
    let Some(stage_name) =
        stage_name_property_any(stage, &["circlesStageName", "circles-stage-name"])?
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

fn draw_ellipses(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) =
        stage_name_property_any(stage, &["ellipsesStageName", "ellipses-stage-name"])?
    else {
        bail!("ellipsesStageName must be specified.");
    };
    if stage_name.trim().is_empty() {
        bail!("ellipsesStageName must be specified.");
    }
    let name = stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let rects: Vec<DetectedRotatedRect> = match result {
        PipelineStageResult::RotatedRect(rect) => vec![*rect],
        PipelineStageResult::RotatedRects(rects) => rects.clone(),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain rotated rects",
            stage.name
        ),
    };
    let thickness = int_property_any(stage, &["thickness"])?.unwrap_or(1);
    let thickness = if thickness <= 0 { 1 } else { thickness };
    let explicit_color = if stage.property_value("color").is_some() {
        Some(color_property(stage, "color")?.context("invalid color")?)
    } else {
        None
    };
    for (index, rect) in rects.iter().enumerate() {
        ensure!(
            rect.x.is_finite()
                && rect.y.is_finite()
                && rect.width.is_finite()
                && rect.height.is_finite()
                && rect.angle.is_finite(),
            "ellipse {index} has non-finite geometry"
        );
        let color = explicit_color
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| indexed_color(index as i32));
        let (sin, cos) = rect.angle.to_radians().sin_cos();
        let half_width = rect.width / 2.0;
        let half_height = rect.height / 2.0;
        let samples = ((rect.width.max(rect.height) * std::f64::consts::PI / 2.0).ceil() as usize)
            .clamp(48, 360);
        let point = |step: usize| -> ImagePoint {
            let angle = std::f64::consts::TAU * step as f64 / samples as f64;
            let (sin_angle, cos_angle) = angle.sin_cos();
            ImagePoint {
                x: rect.x + cos * half_width * cos_angle + sin * half_height * sin_angle,
                y: rect.y + sin * half_width * cos_angle - cos * half_height * sin_angle,
            }
        };
        let mut previous = point(0);
        for step in 1..=samples {
            let next = point(step);
            draw_line(
                &mut state.image,
                previous.x.round() as i64,
                previous.y.round() as i64,
                next.x.round() as i64,
                next.y.round() as i64,
                thickness,
                color,
            );
            previous = next;
        }
    }
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRects(rects));
    Ok(())
}

fn draw_key_points(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) =
        stage_name_property_any(stage, &["keyPointsStageName", "key-points-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let name = stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let points: Vec<DetectedKeyPoint> = match result {
        PipelineStageResult::KeyPoint(point) => vec![*point],
        PipelineStageResult::KeyPoints(points) => points.clone(),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain key points",
            stage.name
        ),
    };
    let explicit_color = if stage.property_value("color").is_some() {
        Some(color_property(stage, "color")?.context("invalid color")?)
    } else {
        None
    };
    for (index, point) in points.iter().enumerate() {
        ensure!(
            point.x.is_finite()
                && point.y.is_finite()
                && point.size.is_finite()
                && point.angle.is_finite(),
            "key point {index} has non-finite geometry"
        );
        let color = explicit_color
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| indexed_color(index as i32));
        let cx = point.x.round() as i64;
        let cy = point.y.round() as i64;
        // Java calls `Features2d.drawKeypoints` with `flags = 0` (non-rich
        // mode), which uses a fixed radius of 3 px, thickness 1 and does not
        // draw the orientation line. The outline is AA in OpenCV; parity
        // tests allow for the AA fringe difference.
        draw_circle_outline(&mut state.image, cx, cy, 3, 1, color);
    }
    Ok(())
}

fn draw_template_matches(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = stage_name_property_any(
        stage,
        &["templateMatchesStageName", "template-matches-stage-name"],
    )?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let name = stage_name.trim();
    let matches = match state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })? {
        PipelineStageResult::TemplateMatches(matches) => matches.clone(),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain template matches",
            stage.name
        ),
    };
    let explicit_color = if stage.property_value("color").is_some() {
        Some(color_property(stage, "color")?.context("invalid color")?)
    } else {
        None
    };
    for (index, found) in matches.iter().enumerate() {
        let color = explicit_color
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| indexed_color(index as i32));
        let x0 = f64::from(found.x);
        let y0 = f64::from(found.y);
        let x1 = x0 + f64::from(found.width);
        let y1 = y0 + f64::from(found.height);
        let (x0, y0, x1, y1) = (
            x0.round() as i64,
            y0.round() as i64,
            x1.round() as i64,
            y1.round() as i64,
        );
        draw_line(&mut state.image, x0, y0, x1, y0, 1, color);
        draw_line(&mut state.image, x1, y0, x1, y1, 1, color);
        draw_line(&mut state.image, x1, y1, x0, y1, 1, color);
        draw_line(&mut state.image, x0, y1, x0, y0, 1, color);
        let score = format!("{:.3}", found.score);
        draw_score_text(&mut state.image, x1 + 1, y1 + 1, &score, color);
    }
    Ok(())
}

fn image_write(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let file = string_property_any(stage, &["file"])?.unwrap_or_default();
    ensure!(!file.trim().is_empty(), "ImageWrite requires a file path");
    let (width, height) = state.image.dimensions();
    image::save_buffer(
        &file,
        state.image.as_raw(),
        width,
        height,
        image::ColorType::Rgb8,
    )
    .with_context(|| format!("writing image to {file:?}"))?;
    Ok(())
}

fn min_enclosing_circle(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    ensure!(
        state.format == ImageFormat::Gray,
        "MinEnclosingCircle is not compatible with the working color space. Only Grey colorspace is supported."
    );
    let threshold_min = int_property_any(stage, &["thresholdMin", "threshold-min"])?.unwrap_or(0);
    let threshold_max = int_property_any(stage, &["thresholdMax", "threshold-max"])?.unwrap_or(0);
    let mut points = Vec::new();
    for (x, y, pixel) in state.image.enumerate_pixels() {
        let value = i64::from(pixel.0[0]);
        if value >= threshold_min && value <= threshold_max {
            points.push((f64::from(x), f64::from(y)));
        }
    }
    if points.is_empty() {
        return Ok(());
    }
    let (x, y, radius) = minimum_enclosing_circle(&points);
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::Circles(vec![DetectedCircle {
            x,
            y,
            diameter: radius * 2.0,
        }]),
    );
    Ok(())
}

fn min_area_rect_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) =
        stage_name_property_any(stage, &["contoursStageName", "contours-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let contours = contours_from_stage(stage, state, &stage_name)?;
    let rects = contours
        .iter()
        .map(|contour| min_area_rect(&contour.points))
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRects(rects));
    Ok(())
}

/// Java `FitEllipseContours`: fit an ellipse to every contour with OpenCV's
/// `fitEllipseAMS` (the numerically stable algebraic fit).
fn fit_ellipse_contours(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) =
        stage_name_property_any(stage, &["contoursStageName", "contours-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let contours = contours_from_stage(stage, state, &stage_name)?;
    let rects = contours
        .iter()
        .map(|contour| fit_ellipse(&contour.points))
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRects(rects));
    Ok(())
}

fn fit_ellipse(points: &[ImagePoint]) -> DetectedRotatedRect {
    if points.len() >= 5 {
        if let Some(rect) = fit_ellipse_ams(points) {
            return rect;
        }
    }
    min_area_rect(points)
}

/// Port of OpenCV 4.5.5 `cv::fitEllipseAMS` (`shapedescr.cpp`).
fn fit_ellipse_ams(points: &[ImagePoint]) -> Option<DetectedRotatedRect> {
    let n = points.len() as f64;
    if points.len() < 5 {
        return None;
    }
    let cx = points.iter().map(|point| point.x).sum::<f64>() / n;
    let cy = points.iter().map(|point| point.y).sum::<f64>() / n;
    let total = points
        .iter()
        .map(|point| (point.x - cx).abs() + (point.y - cy).abs())
        .sum::<f64>();
    let scale = 100.0
        / if total > f64::from(f32::EPSILON) {
            total
        } else {
            f64::from(f32::EPSILON)
        };
    let mut dm = [[0.0f64; 6]; 6];
    for point in points {
        let px = (point.x - cx) * scale;
        let py = (point.y - cy) * scale;
        let row = [px * px, px * py, py * py, px, py, 1.0];
        for (dm_row, left) in dm.iter_mut().zip(row) {
            for (cell, right) in dm_row.iter_mut().zip(row) {
                *cell += left * right;
            }
        }
    }
    for dm_row in &mut dm {
        for cell in dm_row {
            *cell /= n;
        }
    }
    let d00 = dm[0][0];
    let d01 = dm[0][1];
    let d02 = dm[0][2];
    let d03 = dm[0][3];
    let d04 = dm[0][4];
    let d05 = dm[0][5];
    let d11 = dm[1][1];
    let d12 = dm[1][2];
    let d13 = dm[1][3];
    let d14 = dm[1][4];
    let d15 = dm[1][5];
    let d22 = dm[2][2];
    let d23 = dm[2][3];
    let d24 = dm[2][4];
    let d25 = dm[2][5];
    let d33 = dm[3][3];
    let d34 = dm[3][4];
    let d44 = dm[4][4];
    let dnm = d25 * (d05 + d25) - d15 * d15;
    let ddm = 4.0 * (d05 + d25) * (d05 * d25 - d15 * d15);
    let ddmm = 2.0 * (d05 + d25) * (d05 * d25 - d15 * d15);
    if ddm.abs() < 1e-30 || ddmm.abs() < 1e-30 {
        return None;
    }
    let mut m = [[0.0f64; 5]; 5];
    m[0][0] = ((-d00 + d02 + d05 * d05) * (d15 * d15)
        + (-2.0 * d01 * d15 + d05 * (d00 - d05 * d05 + d15 * d15)) * d25
        + (d00 - d05 * d05) * (d25 * d25))
        / ddm;
    m[0][1] = ((d15 * d15) * (-d01 + d12 + d05 * d15)
        + (d01 * d05 - (d05 * d05 + 2.0 * d11) * d15 + d15 * d15 * d15) * d25
        + (d01 - d05 * d15) * (d25 * d25))
        / ddm;
    m[0][2] = (-2.0 * d12 * d15 * d25 - d05 * (d25 * d25) * (d05 + d25)
        + d02 * dnm
        + (d15 * d15) * (d22 + d25 * (d05 + d25)))
        / ddm;
    m[0][3] = (d15 * (d15 * d23 - 2.0 * d13 * d25) + d03 * dnm) / ddm;
    m[0][4] = (d15 * (d15 * d24 - 2.0 * d14 * d25) + d04 * dnm) / ddm;
    m[1][0] = (-(d02 * d05 * d15) + (2.0 * d01 * d05 - d00 * d15) * d25) / ddmm;
    m[1][1] = (-(d01 * d15 * d25) + d05 * (-(d12 * d15) + 2.0 * d11 * d25)) / ddmm;
    m[1][2] = (-(d02 * d15 * d25) + d05 * (-(d15 * d22) + 2.0 * d12 * d25)) / ddmm;
    m[1][3] = (-(d03 * d15 * d25) + d05 * (-(d15 * d23) + 2.0 * d13 * d25)) / ddmm;
    m[1][4] = (-(d04 * d15 * d25) + d05 * (-(d15 * d24) + 2.0 * d14 * d25)) / ddmm;
    m[2][0] = (-2.0 * d01 * d05 * d15
        + (d00 + d05 * d05) * (d15 * d15)
        + d05 * (-(d05 * d05) + d15 * d15) * d25
        - (d05 * d05) * (d25 * d25)
        + d02 * (-(d15 * d15) + d05 * (d05 + d25)))
        / ddm;
    m[2][1] = ((d05 * d05) * (d12 - d15 * d25)
        + (d15 * d15) * (d01 - d12 + d15 * d25)
        + d05 * (d12 * d25 + d15 * (-2.0 * d11 + (d15 * d15) - (d25 * d25))))
        / ddm;
    m[2][2] = ((d05 * d05) * (d22 - (d25 * d25))
        + (d15 * d15) * (d02 - d22 + (d25 * d25))
        + d05 * (-2.0 * d12 * d15 + d25 * ((d15 * d15) + d22 - (d25 * d25))))
        / ddm;
    m[2][3] =
        ((d15 * d15) * (d03 - d23) + (d05 * d05) * d23 + d05 * (-2.0 * d13 * d15 + d23 * d25))
            / ddm;
    m[2][4] =
        ((d15 * d15) * (d04 - d24) + (d05 * d05) * d24 + d05 * (-2.0 * d14 * d15 + d24 * d25))
            / ddm;
    m[3][0] = d03;
    m[3][1] = d13;
    m[3][2] = d23;
    m[3][3] = d33;
    m[3][4] = d34;
    m[4][0] = d04;
    m[4][1] = d14;
    m[4][2] = d24;
    m[4][3] = d34;
    m[4][4] = d44;
    if determinant_5(&m).abs() <= 1.0e-10 {
        return None;
    }
    let eigenvector = smallest_eigenvector_5(&m)?;
    let norm = eigenvector
        .iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return None;
    }
    let p: [f64; 5] = std::array::from_fn(|i| eigenvector[i] / norm);
    let c5 = -p[0] * d05 - p[1] * d15 - p[2] * d25;
    let c0 = p[0];
    let c1 = p[1];
    let c2 = p[2];
    let c3 = p[3];
    let c4 = p[4];
    let is_ellipse = (c0 < 0.0
        && c2 < (c1 * c1) / (4.0 * c0)
        && c5 > (-(c2 * (c3 * c3)) + c1 * c3 * c4 - c0 * (c4 * c4)) / ((c1 * c1) - 4.0 * c0 * c2))
        || (c0 > 0.0
            && c2 > (c1 * c1) / (4.0 * c0)
            && c5
                < (-(c2 * (c3 * c3)) + c1 * c3 * c4 - c0 * (c4 * c4))
                    / ((c1 * c1) - 4.0 * c0 * c2));
    if !is_ellipse {
        return None;
    }
    let u1 = p[2] * p[3] * p[3] - p[1] * p[3] * p[4] + p[0] * p[4] * p[4] + p[1] * p[1] * c5;
    let u2 = p[0] * p[2] * c5;
    let l1 = (p[1] * p[1] + (p[0] - p[2]) * (p[0] - p[2])).sqrt();
    let l2 = p[0] + p[2];
    let l3 = p[1] * p[1] - 4.0 * p[0] * p[2];
    let p1 = 2.0 * p[2] * p[3] - p[1] * p[4];
    let p2 = 2.0 * p[0] * p[4] - p[1] * p[3];
    let x0 = p1 / l3 / scale + cx;
    let y0 = p2 / l3 / scale + cy;
    let a = std::f64::consts::SQRT_2 * ((u1 - 4.0 * u2) / ((l1 - l2) * l3)).sqrt() / scale;
    let b = std::f64::consts::SQRT_2 * (-((u1 - 4.0 * u2) / ((l1 + l2) * l3))).sqrt() / scale;
    let theta = if p[1] == 0.0 {
        if p[0] < p[2] {
            0.0
        } else {
            std::f64::consts::FRAC_PI_2
        }
    } else {
        std::f64::consts::FRAC_PI_2 + 0.5 * p[1].atan2(p[0] - p[2])
    };
    let mut width = 2.0 * a;
    let mut height = 2.0 * b;
    if !(x0.is_finite()
        && y0.is_finite()
        && width.is_finite()
        && height.is_finite()
        && theta.is_finite())
    {
        return None;
    }
    let mut angle = theta.to_degrees() % 180.0;
    if width > height {
        std::mem::swap(&mut width, &mut height);
        angle = 90.0 + theta.to_degrees();
    }
    Some(DetectedRotatedRect {
        x: x0,
        y: y0,
        width,
        height,
        angle,
    })
}

fn determinant_5(matrix: &[[f64; 5]; 5]) -> f64 {
    let mut a = *matrix;
    let mut determinant = 1.0;
    for col in 0..5 {
        let mut pivot = col;
        for row in col + 1..5 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < 1e-300 {
            return 0.0;
        }
        if pivot != col {
            a.swap(pivot, col);
            determinant = -determinant;
        }
        determinant *= a[col][col];
        for row in col + 1..5 {
            let factor = a[row][col] / a[col][col];
            for k in col + 1..5 {
                a[row][k] -= factor * a[col][k];
            }
        }
    }
    determinant
}

fn solve_5(matrix: &[[f64; 5]; 5], rhs: &[f64; 5]) -> Option<[f64; 5]> {
    let mut a = *matrix;
    let mut b = *rhs;
    for col in 0..5 {
        let mut pivot = col;
        for row in col + 1..5 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < 1e-14 {
            return None;
        }
        if pivot != col {
            a.swap(pivot, col);
            b.swap(pivot, col);
        }
        for row in col + 1..5 {
            let factor = a[row][col] / a[col][col];
            for k in col..5 {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 5];
    for row in (0..5).rev() {
        let mut sum = b[row];
        for (k, value) in x.iter().enumerate().skip(row + 1) {
            sum -= a[row][k] * value;
        }
        x[row] = sum / a[row][row];
    }
    Some(x)
}

fn multiply_5(left: &[[f64; 5]; 5], right: &[[f64; 5]; 5]) -> [[f64; 5]; 5] {
    let mut output = [[0.0; 5]; 5];
    for i in 0..5 {
        for j in 0..5 {
            output[i][j] = (0..5).map(|k| left[i][k] * right[k][j]).sum();
        }
    }
    output
}

fn complex_mul(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn complex_sub(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

fn complex_div(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let norm = b.0 * b.0 + b.1 * b.1;
    (
        (a.0 * b.0 + a.1 * b.1) / norm,
        (a.1 * b.0 - a.0 * b.1) / norm,
    )
}

fn complex_poly_eval(coefficients: &[f64; 6], z: (f64, f64)) -> (f64, f64) {
    let mut value = (coefficients[0], 0.0);
    for coefficient in &coefficients[1..] {
        value = complex_mul(value, z);
        value.0 += coefficient;
    }
    value
}

/// Finds the eigenvector belonging to the smallest real eigenvalue of a 5x5
/// matrix. The characteristic polynomial is built with Faddeev-LeVerrier and
/// solved with Durand-Kerner; inverse iteration then yields the eigenvector.
fn smallest_eigenvector_5(matrix: &[[f64; 5]; 5]) -> Option<[f64; 5]> {
    let mut b = [[0.0f64; 5]; 5];
    for (i, row) in b.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    let mut coefficients = [1.0f64, 0.0, 0.0, 0.0, 0.0, 0.0];
    for (k, coefficient) in coefficients.iter_mut().enumerate().skip(1) {
        let product = multiply_5(matrix, &b);
        let trace: f64 = (0..5).map(|i| product[i][i]).sum();
        let ck = -trace / k as f64;
        *coefficient = ck;
        b = product;
        for (i, row) in b.iter_mut().enumerate() {
            row[i] += ck;
        }
    }
    let bound = 1.0
        + coefficients[1..]
            .iter()
            .map(|value| value.abs())
            .fold(0.0f64, f64::max);
    let mut roots: Vec<(f64, f64)> = (0..5)
        .map(|index| {
            let angle = std::f64::consts::TAU * index as f64 / 5.0 + 0.4;
            (bound * angle.cos(), bound * angle.sin())
        })
        .collect();
    for _ in 0..300 {
        let previous = roots.clone();
        let mut largest_step = 0.0f64;
        for i in 0..5 {
            let value = complex_poly_eval(&coefficients, previous[i]);
            let mut denominator = (1.0, 0.0);
            for j in 0..5 {
                if i != j {
                    denominator = complex_mul(denominator, complex_sub(previous[i], previous[j]));
                }
            }
            if denominator.0.hypot(denominator.1) < 1e-300 {
                continue;
            }
            let delta = complex_div(value, denominator);
            roots[i] = complex_sub(previous[i], delta);
            largest_step = largest_step.max(delta.0.abs().max(delta.1.abs()));
        }
        if largest_step < 1e-12 {
            break;
        }
    }
    let mut lambda = f64::INFINITY;
    for root in roots {
        let real = root.0;
        if root.1.abs() <= 1e-4 * (1.0 + real.abs()) && real < lambda {
            lambda = real;
        }
    }
    if !lambda.is_finite() {
        return None;
    }
    let shift = lambda - 1e-6 * (1.0 + lambda.abs());
    let mut shifted = *matrix;
    for (i, row) in shifted.iter_mut().enumerate() {
        row[i] -= shift;
    }
    let mut vector = [0.4, 0.9, -0.7, 0.2, 1.0];
    for _ in 0..12 {
        let solved = solve_5(&shifted, &vector)?;
        let norm = solved.iter().map(|value| value * value).sum::<f64>().sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return None;
        }
        vector = std::array::from_fn(|i| solved[i] / norm);
    }
    Some(vector)
}

fn convert_model_to_points(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(model_stage_name) =
        stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
    else {
        return Ok(());
    };
    if model_stage_name.trim().is_empty() {
        return Ok(());
    }
    let name = model_stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let points = match result {
        PipelineStageResult::Circles(circles) => circles
            .iter()
            .map(|circle| ImagePoint {
                x: circle.x,
                y: circle.y,
            })
            .collect(),
        PipelineStageResult::RotatedRects(rects) => rects
            .iter()
            .map(|rect| ImagePoint {
                x: rect.x,
                y: rect.y,
            })
            .collect(),
        PipelineStageResult::RotatedRect(rect) => vec![ImagePoint {
            x: rect.x,
            y: rect.y,
        }],
        PipelineStageResult::KeyPoint(point) => vec![ImagePoint {
            x: point.x,
            y: point.y,
        }],
        PipelineStageResult::KeyPoints(points) => points
            .iter()
            .map(|point| ImagePoint {
                x: point.x,
                y: point.y,
            })
            .collect(),
        other => bail!(
            "stage {}: don't know how to convert {other:?} to Point",
            stage.name
        ),
    };
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Points(points));
    Ok(())
}

fn convert_model_to_key_points(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(model_stage_name) =
        stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
    else {
        return Ok(());
    };
    if model_stage_name.trim().is_empty() {
        return Ok(());
    }
    let name = model_stage_name.trim();
    let result = state
        .results
        .get(name)
        .with_context(|| {
            format!(
                "stage {}: earlier stage {name:?} returned no result",
                stage.name
            )
        })?
        .clone();
    let keypoint = |x: f64, y: f64, size: f64, angle: f64, response: f64| DetectedKeyPoint {
        x,
        y,
        size,
        angle,
        response,
        octave: 0,
        class_id: -1,
    };
    let output = match result {
        PipelineStageResult::Circles(circles) => PipelineStageResult::KeyPoints(
            circles
                .iter()
                .map(|circle| keypoint(circle.x, circle.y, circle.diameter, -1.0, 0.0))
                .collect(),
        ),
        PipelineStageResult::Points(points) => PipelineStageResult::KeyPoints(
            points
                .iter()
                .map(|point| keypoint(point.x, point.y, 0.0, -1.0, 0.0))
                .collect(),
        ),
        PipelineStageResult::Point(point) => {
            PipelineStageResult::KeyPoint(keypoint(point.x, point.y, 0.0, -1.0, 0.0))
        }
        PipelineStageResult::RotatedRect(rect) => {
            PipelineStageResult::KeyPoint(keypoint(rect.x, rect.y, 0.0, rect.angle, 0.0))
        }
        PipelineStageResult::RotatedRects(rects) => PipelineStageResult::KeyPoints(
            rects
                .iter()
                .map(|rect| keypoint(rect.x, rect.y, 0.0, rect.angle, 0.0))
                .collect(),
        ),
        PipelineStageResult::TemplateMatches(matches) => PipelineStageResult::KeyPoints(
            matches
                .iter()
                .map(|found| {
                    keypoint(
                        f64::from(found.x) + f64::from(found.width) / 2.0,
                        f64::from(found.y) + f64::from(found.height) / 2.0,
                        f64::from(found.width) + f64::from(found.height),
                        -1.0,
                        found.score,
                    )
                })
                .collect(),
        ),
        other => bail!(
            "stage {}: don't know how to convert {other:?} to KeyPoint",
            stage.name
        ),
    };
    state.results.insert(stage.name.clone(), output);
    Ok(())
}

fn dilate_model(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let model_stage_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    ensure!(
        !model_stage_name.trim().is_empty(),
        "Stage name for model must be specified."
    );
    let dilate = int_property_any(stage, &["dilate"])?.unwrap_or(0);
    let delta = (dilate * 2) as f64;
    let name = model_stage_name.trim();
    let result = state
        .results
        .get(name)
        .with_context(|| {
            format!(
                "stage {}: earlier stage {name:?} returned no result",
                stage.name
            )
        })?
        .clone();
    let output = match result {
        PipelineStageResult::Circles(mut circles) => {
            for circle in &mut circles {
                circle.diameter += delta;
            }
            PipelineStageResult::Circles(circles)
        }
        PipelineStageResult::RotatedRect(mut rect) => {
            rect.width += delta;
            rect.height += delta;
            PipelineStageResult::RotatedRect(rect)
        }
        PipelineStageResult::RotatedRects(mut rects) => {
            for rect in &mut rects {
                rect.width += delta;
                rect.height += delta;
            }
            PipelineStageResult::RotatedRects(rects)
        }
        other => other,
    };
    state.results.insert(stage.name.clone(), output);
    Ok(())
}

fn select_single_rect(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = stage_name_property_any(
        stage,
        &["rotatedRectsStageName", "rotated-rects-stage-name"],
    )?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let position = int_property_any(stage, &["position"])?.unwrap_or(0);
    let name = stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let rects: Vec<DetectedRotatedRect> = match result {
        PipelineStageResult::RotatedRect(rect) => vec![*rect],
        PipelineStageResult::RotatedRects(rects) => rects.clone(),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain rotated rects",
            stage.name
        ),
    };
    let length = rects.len() as i64;
    let index = if position < 0 {
        length + position
    } else {
        position
    };
    if index >= 0 && index < length {
        state.results.insert(
            stage.name.clone(),
            PipelineStageResult::RotatedRect(rects[index as usize]),
        );
    }
    Ok(())
}

fn size_check(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let tolerance = int_property_any(stage, &["tolerance"])?.unwrap_or(5);
    let size_w = int_property_any(stage, &["sizeW", "size-w"])?.unwrap_or(7);
    let size_h = int_property_any(stage, &["sizeH", "size-h"])?.unwrap_or(28);
    let Some(PipelineStageResult::RotatedRect(rect)) = state.working_model.as_ref() else {
        bail!("SizeCheck requires a previous RotatedRect model");
    };
    let max_actual = rect.width.max(rect.height);
    let min_actual = rect.width.min(rect.height);
    let max_expected = size_h.max(size_w) as f64;
    let min_expected = size_h.min(size_w) as f64;
    let tolerance = tolerance as f64;
    if (max_actual - max_expected).abs() <= tolerance
        && (min_actual - min_expected).abs() <= tolerance
    {
        state
            .results
            .insert(stage.name.clone(), PipelineStageResult::RotatedRect(*rect));
    }
    Ok(())
}

fn orient_rotated_rects(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = stage_name_property_any(
        stage,
        &["rotatedRectsStageName", "rotated-rects-stage-name"],
    )?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let orientation =
        string_property_any(stage, &["orientation"])?.unwrap_or_else(|| "Landscape".to_owned());
    ensure!(
        matches!(
            orientation.as_str(),
            "Landscape" | "Portrait" | "SnapToAngle"
        ),
        "unknown orientation {orientation:?}; expected Landscape, Portrait or SnapToAngle"
    );
    let negate_angle = bool_property_any(stage, &["negateAngle", "negate-angle"])?.unwrap_or(false);
    let snap_angle = int_property_any(stage, &["snapAngle", "snap-angle"])?.unwrap_or(0);
    let name = stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let orient = |mut rect: DetectedRotatedRect| -> DetectedRotatedRect {
        if (rect.height > rect.width && orientation == "Landscape")
            || (rect.width > rect.height && orientation == "Portrait")
        {
            std::mem::swap(&mut rect.width, &mut rect.height);
            rect.angle -= 90.0;
        }
        if orientation == "SnapToAngle" {
            let mut angle = (rect.angle + 360.0) % 90.0;
            if angle > 45.0 {
                angle -= 90.0;
            } else {
                std::mem::swap(&mut rect.width, &mut rect.height);
            }
            rect.angle = angle + snap_angle as f64;
        }
        if negate_angle {
            rect.angle = -rect.angle;
        }
        rect
    };
    match result {
        PipelineStageResult::RotatedRects(rects) => {
            let oriented = rects.iter().map(|rect| orient(*rect)).collect();
            state.results.insert(
                stage.name.clone(),
                PipelineStageResult::RotatedRects(oriented),
            );
        }
        PipelineStageResult::RotatedRect(rect) => {
            state.results.insert(
                stage.name.clone(),
                PipelineStageResult::RotatedRect(orient(*rect)),
            );
        }
        _ => {}
    }
    Ok(())
}

fn draw_rotated_rects(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let stage_name = stage_name_property_any(
        stage,
        &["rotatedRectsStageName", "rotated-rects-stage-name"],
    )?
    .unwrap_or_default();
    ensure!(
        !stage_name.trim().is_empty(),
        "rotatedRectsStageName must be specified."
    );
    let name = stage_name.trim();
    let result = state.results.get(name).with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })?;
    let rects: Vec<DetectedRotatedRect> = match result {
        PipelineStageResult::RotatedRect(rect) => vec![*rect],
        PipelineStageResult::RotatedRects(rects) => rects.clone(),
        _ => bail!(
            "stage {}: earlier stage {name:?} does not contain rotated rects",
            stage.name
        ),
    };
    let thickness = int_property_any(stage, &["thickness"])?.unwrap_or(1);
    let thickness = match thickness.cmp(&0) {
        std::cmp::Ordering::Less => -thickness,
        std::cmp::Ordering::Equal => 1,
        std::cmp::Ordering::Greater => thickness,
    };
    let explicit_color = if stage.property_value("color").is_some() {
        Some(color_property(stage, "color")?.context("invalid color")?)
    } else {
        None
    };
    let draw_center =
        bool_property_any(stage, &["drawRectCenter", "draw-rect-center"])?.unwrap_or(false);
    let center_radius =
        int_property_any(stage, &["rectCenterRadius", "rect-center-radius"])?.unwrap_or(20);
    let show_orientation =
        bool_property_any(stage, &["showOrientation", "show-orientation"])?.unwrap_or(false);
    for (index, rect) in rects.iter().enumerate() {
        let color = explicit_color
            .map(|color| [color.r, color.g, color.b])
            .unwrap_or_else(|| indexed_color(index as i32));
        let corners = rect.corners();
        draw_polygon(&mut state.image, &corners, thickness, color);
        if draw_center {
            draw_circle_outline(
                &mut state.image,
                rect.x.round() as i64,
                rect.y.round() as i64,
                center_radius,
                thickness,
                color,
            );
        }
        if show_orientation {
            let mark_angle = (rect.angle - 90.0).to_radians();
            let length = 1.2 * rect.height / 2.0;
            let x1 = rect.x + length * mark_angle.cos();
            let y1 = rect.y + length * mark_angle.sin();
            draw_line(
                &mut state.image,
                rect.x.round() as i64,
                rect.y.round() as i64,
                x1.round() as i64,
                y1.round() as i64,
                thickness,
                color,
            );
        }
    }
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRects(rects));
    Ok(())
}

fn convex_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if points.len() <= 1 {
        return points.to_vec();
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    sorted.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);
    if sorted.len() <= 2 {
        return sorted;
    }
    let cross = |origin: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - origin.0) * (b.1 - origin.1) - (a.1 - origin.1) * (b.0 - origin.0)
    };
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &point in &sorted {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &point in sorted.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn min_area_rect(points: &[ImagePoint]) -> DetectedRotatedRect {
    let points: Vec<(f64, f64)> = points.iter().map(|point| (point.x, point.y)).collect();
    if points.is_empty() {
        return DetectedRotatedRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
        };
    }
    let hull = convex_hull(&points);
    if hull.len() == 1 {
        return DetectedRotatedRect {
            x: hull[0].0,
            y: hull[0].1,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
        };
    }
    if hull.len() == 2 {
        let (a, b) = (hull[0], hull[1]);
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        return DetectedRotatedRect {
            x: (a.0 + b.0) * 0.5,
            y: (a.1 + b.1) * 0.5,
            width: dx.hypot(dy),
            height: 0.0,
            angle: dy.atan2(dx).to_degrees(),
        };
    }
    let mut best: Option<(f64, DetectedRotatedRect)> = None;
    for index in 0..hull.len() {
        let a = hull[index];
        let b = hull[(index + 1) % hull.len()];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let length = dx.hypot(dy);
        if length < 1e-12 {
            continue;
        }
        let (ux, uy) = (dx / length, dy / length);
        let (vx, vy) = (-uy, ux);
        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for &point in &hull {
            let u = point.0 * ux + point.1 * uy;
            let v = point.0 * vx + point.1 * vy;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        let width = max_u - min_u;
        let height = max_v - min_v;
        let area = width * height;
        let center_u = (min_u + max_u) * 0.5;
        let center_v = (min_v + max_v) * 0.5;
        let rect = DetectedRotatedRect {
            x: ux * center_u + vx * center_v,
            y: uy * center_u + vy * center_v,
            width,
            height,
            angle: dy.atan2(dx).to_degrees(),
        };
        if best
            .as_ref()
            .is_none_or(|(best_area, _)| area < *best_area - 1e-9)
        {
            best = Some((area, rect));
        }
    }
    best.map(|(_, rect)| canonicalize_rotated_rect(rect))
        .unwrap_or(DetectedRotatedRect {
            x: hull[0].0,
            y: hull[0].1,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
        })
}

/// Match OpenCV 4.5.5 `minAreaRect`'s raw width/height/angle representation so
/// callers such as `ConvertModelToKeyPoints` receive the same angle value.
fn canonicalize_rotated_rect(mut rect: DetectedRotatedRect) -> DetectedRotatedRect {
    // A vertical edge at -90 degrees is the same width direction as +90 in
    // OpenCV's representation; do not swap width and height at that boundary.
    if (rect.angle + 90.0).abs() < 1e-9 {
        rect.angle = 90.0;
    }
    while rect.angle < 0.0 {
        rect.angle += 90.0;
        std::mem::swap(&mut rect.width, &mut rect.height);
    }
    while rect.angle > 90.0 {
        rect.angle -= 90.0;
        std::mem::swap(&mut rect.width, &mut rect.height);
    }
    // For axis-aligned rectangles OpenCV represents the rectangle along the
    // longer extent (and uses 90 degrees for horizontal/vertical ties).
    if rect.angle.abs() < 1e-9 {
        if rect.height >= rect.width {
            rect.angle = 90.0;
            std::mem::swap(&mut rect.width, &mut rect.height);
        }
    } else if (rect.angle - 90.0).abs() < 1e-9 && rect.height > rect.width {
        rect.angle = 0.0;
        std::mem::swap(&mut rect.width, &mut rect.height);
    }
    rect
}

fn circle_from_two(a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64) {
    let x = (a.0 + b.0) * 0.5;
    let y = (a.1 + b.1) * 0.5;
    let radius = (b.0 - a.0).hypot(b.1 - a.1) * 0.5;
    (x, y, radius)
}

fn circle_from_three(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> (f64, f64, f64) {
    let determinant = 2.0 * (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1));
    if determinant.abs() < 1e-12 {
        let pairs = [(a, b, c), (a, c, b), (b, c, a)];
        let mut best = circle_from_two(a, b);
        let mut best_radius = best.2;
        for (first, second, third) in pairs {
            let circle = circle_from_two(first, second);
            let covers = |circle: (f64, f64, f64)| {
                let distance = (third.0 - circle.0).hypot(third.1 - circle.1);
                distance <= circle.2 + 1e-9
            };
            if covers(circle) && circle.2 < best_radius {
                best = circle;
                best_radius = circle.2;
            }
        }
        return best;
    }
    let a_sq = a.0 * a.0 + a.1 * a.1;
    let b_sq = b.0 * b.0 + b.1 * b.1;
    let c_sq = c.0 * c.0 + c.1 * c.1;
    let x = (a_sq * (b.1 - c.1) + b_sq * (c.1 - a.1) + c_sq * (a.1 - b.1)) / determinant;
    let y = (a_sq * (c.0 - b.0) + b_sq * (a.0 - c.0) + c_sq * (b.0 - a.0)) / determinant;
    let radius = (a.0 - x).hypot(a.1 - y);
    (x, y, radius)
}

fn circle_contains(circle: (f64, f64, f64), point: (f64, f64)) -> bool {
    let distance = (point.0 - circle.0).hypot(point.1 - circle.1);
    distance <= circle.2 + 1e-7 * (1.0 + circle.2)
}

fn minimum_enclosing_circle(points: &[(f64, f64)]) -> (f64, f64, f64) {
    let mut hull = convex_hull(points);
    if hull.len() == 1 {
        return (hull[0].0, hull[0].1, 0.0);
    }
    if hull.len() == 2 {
        return circle_from_two(hull[0], hull[1]);
    }
    // Deterministic Fisher-Yates shuffle keeps the incremental algorithm
    // reproducible while avoiding its worst case on sorted contour points.
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    for index in (1..hull.len()).rev() {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let swap = ((seed >> 33) as usize) % (index + 1);
        hull.swap(index, swap);
    }
    let mut circle = (hull[0].0, hull[0].1, 0.0);
    for i in 0..hull.len() {
        if circle_contains(circle, hull[i]) {
            continue;
        }
        circle = (hull[i].0, hull[i].1, 0.0);
        for j in 0..i {
            if circle_contains(circle, hull[j]) {
                continue;
            }
            circle = circle_from_two(hull[i], hull[j]);
            for k in 0..j {
                if circle_contains(circle, hull[k]) {
                    continue;
                }
                circle = circle_from_three(hull[i], hull[j], hull[k]);
            }
        }
    }
    circle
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

fn cv_round(value: f64) -> i32 {
    value.round_ties_even() as i32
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
    ensure!(
        min_diameter <= i64::from(i32::MAX) && max_diameter <= i64::from(i32::MAX),
        "circle diameters must fit in a 32-bit integer"
    );
    let min_radius = (min_diameter / 2) as i32;
    let mut max_radius = (max_diameter / 2) as i32;
    let dp = number_property_any(stage, &["dp"])?.unwrap_or(1.0);
    ensure!(dp.is_finite() && dp > 0.0, "dp must be finite and positive");
    let param1 = number_property_any(stage, &["param1"])?.unwrap_or(80.0);
    let param2 = number_property_any(stage, &["param2"])?.unwrap_or(10.0);
    ensure!(
        param1.is_finite() && param1 > 0.0 && param2.is_finite() && param2 > 0.0,
        "param1 and param2 must be finite and positive"
    );
    let (width, height) = state.image.dimensions();
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 {
        state
            .results
            .insert(stage.name.clone(), PipelineStageResult::Circles(Vec::new()));
        return Ok(());
    }
    if max_radius <= 0 {
        max_radius = width.max(height) as i32;
    } else if max_radius <= min_radius {
        max_radius = min_radius + 2;
    }
    // Java HoughCircles expects an 8-bit single-channel working image. Rust
    // stores RGB pixels, so convert with OpenCV's Bgr2Gray luminance first;
    // gray pixel values are already unchanged by luminance().
    let gray_values: Vec<u8> = state
        .image
        .pixels()
        .map(|pixel| luminance(pixel.0))
        .collect();
    let mut gray_image = RgbImage::new(width, height);
    for y in 0..h {
        for x in 0..w {
            let value = gray_values[y * w + x];
            gray_image.put_pixel(x as u32, y as u32, Rgb([value, value, value]));
        }
    }
    // HoughCirclesGradient computes 3x3 Sobel derivatives with BORDER_REPLICATE
    // and runs Canny on those gradients. image_filters::canny uses the same
    // Sobel/L1 non-maximum suppression on the grayscale image.
    let sample = |x: i64, y: i64| -> i32 {
        let sx = border_index(x, w, Border::Replicate);
        let sy = border_index(y, h, Border::Replicate);
        i32::from(gray_values[sy * w + sx])
    };
    let mut dx = vec![0_i32; w * h];
    let mut dy = vec![0_i32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            let gx = -sample(xi - 1, yi - 1) + sample(xi + 1, yi - 1) - 2 * sample(xi - 1, yi)
                + 2 * sample(xi + 1, yi)
                - sample(xi - 1, yi + 1)
                + sample(xi + 1, yi + 1);
            let gy = -sample(xi - 1, yi - 1) - 2 * sample(xi, yi - 1) - sample(xi + 1, yi - 1)
                + sample(xi - 1, yi + 1)
                + 2 * sample(xi, yi + 1)
                + sample(xi + 1, yi + 1);
            dx[y * w + x] = gx;
            dy[y * w + x] = gy;
        }
    }
    let canny_threshold = cv_round(param1);
    let low_threshold = f64::from((canny_threshold / 2).max(1));
    let high_threshold = f64::from(canny_threshold);
    let edges = crate::vision::image_filters::canny(&gray_image, low_threshold, high_threshold);
    let dp_effective = dp.max(1.0) as f32;
    let idp = 1.0_f32 / dp_effective;
    let acols = (width as f32 * idp).ceil() as usize;
    let arows = (height as f32 * idp).ceil() as usize;
    let astep = acols + 2;
    let matrix_rows = arows + 2;
    let matrix_cols = acols + 2;
    let mut accum = vec![0_i32; matrix_rows * matrix_cols];
    let mut edge_data: Vec<(usize, usize, i32, i32)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if edges.get_pixel(x as u32, y as u32).0[0] == 0 {
                continue;
            }
            let vx = dx[y * w + x];
            let vy = dy[y * w + x];
            if vx == 0 && vy == 0 {
                continue;
            }
            let vx_f = vx as f32;
            let vy_f = vy as f32;
            let mag = (vx_f * vx_f + vy_f * vy_f).sqrt();
            if mag < 1.0 {
                continue;
            }
            edge_data.push((x, y, vx, vy));
        }
    }
    let radii = u64::from((max_radius - min_radius + 1).max(0) as u32);
    ensure!(
        (edge_data.len() as u64)
            .saturating_mul(radii)
            .saturating_mul(2)
            <= 20_000_000,
        "circle search is too large: {} edge pixels and {} radii",
        edge_data.len(),
        radii
    );
    // HoughCirclesAccumInvoker: step along both gradient directions inside
    // the radius range and vote for quantized centre cells.
    for &(x, y, vx, vy) in &edge_data {
        let vx_f = vx as f32;
        let vy_f = vy as f32;
        let mag = (vx_f * vx_f + vy_f * vy_f).sqrt();
        let mut sx = cv_round(f64::from((vx_f * idp) * 1024.0 / mag));
        let mut sy = cv_round(f64::from((vy_f * idp) * 1024.0 / mag));
        let x0 = cv_round(f64::from((x as f32 * idp) * 1024.0));
        let y0 = cv_round(f64::from((y as f32 * idp) * 1024.0));
        for _direction in 0..2 {
            let mut x1 = x0 + min_radius * sx;
            let mut y1 = y0 + min_radius * sy;
            for _radius in min_radius..=max_radius {
                let x2 = x1 >> 10;
                let y2 = y1 >> 10;
                if x2 < 0 || y2 < 0 || x2 as usize >= acols || y2 as usize >= arows {
                    break;
                }
                accum[(y2 as usize) * astep + x2 as usize] += 1;
                x1 += sx;
                y1 += sy;
            }
            sx = -sx;
            sy = -sy;
        }
    }
    let acc_threshold = cv_round(param2);
    let mut centers = Vec::new();
    for y in 1..matrix_rows - 1 {
        for x in 1..matrix_cols - 1 {
            let base = y * matrix_cols + x;
            if accum[base] > acc_threshold
                && accum[base] > accum[base - 1]
                && accum[base] >= accum[base + 1]
                && accum[base] > accum[base - matrix_cols]
                && accum[base] >= accum[base + matrix_cols]
            {
                centers.push(base);
            }
        }
    }
    centers.sort_by(|&a, &b| accum[b].cmp(&accum[a]).then_with(|| a.cmp(&b)));
    let min_radius_f = min_radius as f32;
    let max_radius_f = max_radius as f32;
    let min_radius2 = min_radius_f * min_radius_f;
    let max_radius2 = max_radius_f * max_radius_f;
    let n_bins_per_dr = 10_i32;
    let n_bins = cv_round(f64::from(
        (max_radius_f - min_radius_f) / dp_effective * n_bins_per_dr as f32,
    ));
    let mut estimated: Vec<(f32, f32, f32, i32)> = Vec::new();
    for ofs in centers {
        let cy = (ofs / matrix_cols) as i32;
        let cx = (ofs % matrix_cols) as i32;
        let center_x = (cx as f32 + 0.5) * dp_effective;
        let center_y = (cy as f32 + 0.5) * dp_effective;
        let mut max_count = 0_i32;
        let mut best_radius = 0.0_f32;
        if n_bins > 0 {
            let mut distances = Vec::new();
            for &(px, py, _, _) in &edge_data {
                let ddx = center_x - px as f32;
                let ddy = center_y - py as f32;
                let r2 = ddx * ddx + ddy * ddy;
                if min_radius2 <= r2 && r2 <= max_radius2 {
                    distances.push(r2);
                }
            }
            if !distances.is_empty() {
                let mut bins = vec![0_i32; n_bins as usize];
                for r2 in distances {
                    let dist = r2.sqrt();
                    let bin = cv_round(f64::from(
                        (dist - min_radius_f) / dp_effective * n_bins_per_dr as f32,
                    ))
                    .clamp(0, n_bins - 1) as usize;
                    bins[bin] += 1;
                }
                // Mirrors the radius-histogram scan in
                // HoughCircleEstimateRadiusInvoker, including its inner-loop
                // index advancement.
                let mut j = n_bins - 1;
                while j > 0 {
                    if bins[j as usize] != 0 {
                        let upbin = j;
                        let mut cur_count = 0_i32;
                        while j >= 0 && j > upbin - n_bins_per_dr {
                            cur_count += bins[j as usize];
                            j -= 1;
                        }
                        let r_cur = ((upbin + j) as f32 / 2.0) / n_bins_per_dr as f32
                            * dp_effective
                            + min_radius_f;
                        if cur_count as f32 * best_radius >= max_count as f32 * r_cur
                            || (best_radius < f32::EPSILON && cur_count >= max_count)
                        {
                            best_radius = r_cur;
                            max_count = cur_count;
                        }
                    }
                    j -= 1;
                }
            }
        }
        if max_count > acc_threshold {
            estimated.push((center_x, center_y, best_radius, max_count));
        }
    }
    estimated.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| a.0.total_cmp(&b.0))
            .then_with(|| a.1.total_cmp(&b.1))
    });
    let min_dist2 = (min_distance as f32) * (min_distance as f32);
    let mut accepted: Vec<(f32, f32, f32)> = Vec::new();
    for (cx, cy, radius, _) in estimated {
        let separated = accepted.iter().all(|&(other_x, other_y, _)| {
            let ddx = cx - other_x;
            let ddy = cy - other_y;
            ddx * ddx + ddy * ddy >= min_dist2
        });
        if separated {
            accepted.push((cx, cy, radius));
        }
    }
    let circles = accepted
        .into_iter()
        .map(|(x, y, radius)| DetectedCircle {
            x: f64::from(x),
            y: f64::from(y),
            diameter: f64::from(radius) * 2.0,
        })
        .collect();
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::Circles(circles));
    Ok(())
}

struct OpenCvRng {
    state: u64,
}

impl OpenCvRng {
    fn new(state: u64) -> Self {
        Self {
            state: if state == 0 { 0xffff_ffff } else { state },
        }
    }

    fn next(&mut self) -> u32 {
        self.state = (self.state as u32 as u64)
            .wrapping_mul(4_164_903_690)
            .wrapping_add(self.state >> 32);
        self.state as u32
    }

    fn uniform(&mut self, low: i32, high: i32) -> i32 {
        if low == high {
            low
        } else {
            (self.next() % (high - low) as u32) as i32 + low
        }
    }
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
    let (width, height) = state.image.dimensions();
    let diagonal = ((width as f64) * (width as f64) + (height as f64) * (height as f64)).sqrt();
    let line_length = cv_round(diagonal * (min_line_length_percent / 100.0));
    let line_gap = cv_round(diagonal * (max_line_gap_percent / 100.0));
    let rho_f = rho_step as f32;
    let theta_f = theta_step as f32;
    let theta_bins = cv_round(std::f64::consts::PI / f64::from(theta_f));
    ensure!(
        (1..=4096).contains(&theta_bins),
        "theta resolution creates {theta_bins} Hough angle bins"
    );
    let numangle = theta_bins as usize;
    let numerator = ((width + height) as usize * 2 + 1) as f32;
    let numrho = cv_round(f64::from(numerator / rho_f)) as usize;
    ensure!(numrho > 0, "rho resolution creates no Hough distance bins");
    ensure!(
        numrho <= 20_000,
        "rho resolution creates {numrho} Hough distance bins"
    );
    let accumulator_len = numangle.saturating_mul(numrho);
    ensure!(
        accumulator_len <= 4_000_000,
        "Hough accumulator is too large ({numangle} x {numrho})"
    );
    let irho = 1.0_f32 / rho_f;
    let mut cos_table = vec![0.0_f32; numangle];
    let mut sin_table = vec![0.0_f32; numangle];
    for n in 0..numangle {
        let angle = n as f64 * f64::from(theta_f);
        cos_table[n] = (angle.cos() * f64::from(irho)) as f32;
        sin_table[n] = (angle.sin() * f64::from(irho)) as f32;
    }
    let (width_px, height_px) = (width as usize, height as usize);
    let mut mask = vec![false; width_px * height_px];
    let mut nzloc: Vec<(i32, i32)> = Vec::new();
    for (x, y, pixel) in state.image.enumerate_pixels() {
        if luminance(pixel.0) != 0 {
            mask[y as usize * width_px + x as usize] = true;
            nzloc.push((x as i32, y as i32));
        }
    }
    let mut accum = vec![0_i32; accumulator_len];
    let threshold_i32 = threshold.clamp(0, i64::from(i32::MAX)) as i32;
    let half_range = (numrho as i32 - 1) / 2;
    let mut rng = OpenCvRng::new(u64::MAX);
    let mut lines = Vec::new();
    let mut count = nzloc.len() as i32;
    let shift = 16_i32;
    while count > 0 {
        let idx = rng.uniform(0, count) as usize;
        let (j, i) = nzloc[idx];
        let last = (count - 1) as usize;
        nzloc[idx] = nzloc[last];
        count -= 1;
        if !mask[i as usize * width_px + j as usize] {
            continue;
        }
        let mut max_val = threshold_i32 - 1;
        let mut max_n = 0usize;
        for n in 0..numangle {
            let r =
                cv_round(f64::from(j as f32 * cos_table[n] + i as f32 * sin_table[n])) + half_range;
            if r < 0 || r >= numrho as i32 {
                continue;
            }
            let index = n * numrho + r as usize;
            accum[index] += 1;
            let val = accum[index];
            if max_val < val {
                max_val = val;
                max_n = n;
            }
        }
        if max_val < threshold_i32 {
            continue;
        }
        let a = -sin_table[max_n];
        let b = cos_table[max_n];
        let (x0, y0, dx0, dy0, xflag);
        if a.abs() > b.abs() {
            xflag = true;
            dx0 = if a > 0.0 { 1 } else { -1 };
            dy0 = cv_round(f64::from(b * 65536.0 / a.abs()));
            x0 = j;
            y0 = (i << shift) + (1 << (shift - 1));
        } else {
            xflag = false;
            dy0 = if b > 0.0 { 1 } else { -1 };
            dx0 = cv_round(f64::from(a * 65536.0 / b.abs()));
            x0 = (j << shift) + (1 << (shift - 1));
            y0 = i;
        }
        let mut line_end = [(0_i32, 0_i32); 2];
        for (k, end) in line_end.iter_mut().enumerate() {
            let mut gap = 0_i32;
            let mut x = x0;
            let mut y = y0;
            let mut dx = dx0;
            let mut dy = dy0;
            if k > 0 {
                dx = -dx;
                dy = -dy;
            }
            loop {
                let (j1, i1) = if xflag {
                    (x, y >> shift)
                } else {
                    (x >> shift, y)
                };
                if j1 < 0 || i1 < 0 || j1 >= width_px as i32 || i1 >= height_px as i32 {
                    break;
                }
                if mask[i1 as usize * width_px + j1 as usize] {
                    gap = 0;
                    *end = (j1, i1);
                } else {
                    gap += 1;
                    if gap > line_gap {
                        break;
                    }
                }
                x = x.wrapping_add(dx);
                y = y.wrapping_add(dy);
            }
        }
        let good_line = (line_end[1].0 - line_end[0].0).abs() >= line_length
            || (line_end[1].1 - line_end[0].1).abs() >= line_length;
        for (k, end) in line_end.iter().copied().enumerate() {
            let mut x = x0;
            let mut y = y0;
            let mut dx = dx0;
            let mut dy = dy0;
            if k > 0 {
                dx = -dx;
                dy = -dy;
            }
            loop {
                let (j1, i1) = if xflag {
                    (x, y >> shift)
                } else {
                    (x >> shift, y)
                };
                if j1 < 0 || i1 < 0 || j1 >= width_px as i32 || i1 >= height_px as i32 {
                    break;
                }
                let mask_index = i1 as usize * width_px + j1 as usize;
                if mask[mask_index] {
                    if good_line {
                        for n in 0..numangle {
                            let r = cv_round(f64::from(
                                j1 as f32 * cos_table[n] + i1 as f32 * sin_table[n],
                            )) + half_range;
                            if r >= 0 && r < numrho as i32 {
                                accum[n * numrho + r as usize] -= 1;
                            }
                        }
                    }
                    mask[mask_index] = false;
                }
                if i1 == end.1 && j1 == end.0 {
                    break;
                }
                x = x.wrapping_add(dx);
                y = y.wrapping_add(dy);
            }
        }
        if good_line {
            lines.push(DetectedLine {
                x1: f64::from(line_end[0].0),
                y1: f64::from(line_end[0].1),
                x2: f64::from(line_end[1].0),
                y2: f64::from(line_end[1].1),
            });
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

fn draw_score_text(image: &mut RgbImage, x: i64, y: i64, text: &str, color: [u8; 3]) {
    const GLYPHS: [[u8; 7]; 12] = [
        [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110,
        ],
        [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
    ];
    const SCALE: i64 = 2;
    let mut pen_x = x;
    for character in text.chars() {
        let glyph = match character {
            '0'..='9' => Some(GLYPHS[usize::from(character as u8 - b'0')]),
            '.' => Some(GLYPHS[10]),
            '-' => Some(GLYPHS[11]),
            _ => None,
        };
        if let Some(rows) = glyph {
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..5 {
                    if bits & (1 << (4 - column)) != 0 {
                        for sy in 0..SCALE {
                            for sx in 0..SCALE {
                                draw_mark(
                                    image,
                                    pen_x + column * SCALE + sx,
                                    y + row as i64 * SCALE + sy,
                                    1,
                                    color,
                                );
                            }
                        }
                    }
                }
            }
        }
        pen_x += 6 * SCALE;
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

fn image_capture(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let count = int_property_any(stage, &["count"])?.unwrap_or(1);
    ensure!(
        count >= 1,
        "ImageCapture count must be at least 1, got {count}"
    );
    ensure!(
        count == 1,
        "ImageCapture count {count} requires multiple captured frames; only one supplied frame is available"
    );
    state.image = state.captured_image.clone();
    state.format = ImageFormat::Color;
    Ok(())
}

fn require_stage_image(
    stage: &CvStage,
    state: &ExecutionState,
    name: &str,
) -> Result<(RgbImage, ImageFormat)> {
    state.stage_images.get(name).cloned().with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no image",
            stage.name
        )
    })
}

fn require_stage_result(
    stage: &CvStage,
    state: &ExecutionState,
    name: &str,
) -> Result<PipelineStageResult> {
    state.results.get(name).cloned().with_context(|| {
        format!(
            "stage {}: earlier stage {name:?} returned no result",
            stage.name
        )
    })
}

fn image_recall(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = stage_name_property_any(stage, &["imageStageName", "image-stage-name"])?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let (image, format) = require_stage_image(stage, state, stage_name.trim())?;
    state.image = image;
    state.format = format;
    Ok(())
}

fn add_images(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let first = stage_name_property_any(stage, &["firstStageName", "first-stage-name"])?
        .unwrap_or_default();
    let second = stage_name_property_any(stage, &["secondStageName", "second-stage-name"])?
        .unwrap_or_default();
    if first.trim().is_empty() || second.trim().is_empty() {
        return Ok(());
    }
    let first_scalar = number_property_any(stage, &["firstScalar", "first-scalar"])?.unwrap_or(1.0);
    let second_scalar =
        number_property_any(stage, &["secondScalar", "second-scalar"])?.unwrap_or(1.0);
    ensure!(first_scalar.is_finite(), "firstScalar must be finite");
    ensure!(first_scalar >= 0.0, "firstScalar < 0!");
    ensure!(second_scalar.is_finite(), "secondScalar must be finite");
    let (first_image, first_format) = require_stage_image(stage, state, first.trim())?;
    let (second_image, second_format) = require_stage_image(stage, state, second.trim())?;
    ensure!(
        first_image.dimensions() == second_image.dimensions(),
        "Add requires both images to have the same size"
    );
    let second_scale = second_scalar.abs();
    let add = second_scalar > 0.0;
    let (width, height) = first_image.dimensions();
    // Java's Add stage multiplies with `new Scalar(v)` only when the scalar is
    // not 1.0. OpenCV's single-value Scalar constructor sets only channel 0
    // (blue in BGR) and leaves the other channel multipliers at zero.
    let scaled = |pixel: [u8; 3], scalar: f64| -> [u8; 3] {
        let blue = (f64::from(pixel[2]) * scalar)
            .round_ties_even()
            .clamp(0.0, 255.0) as u8;
        [0, 0, blue]
    };
    let output = RgbImage::from_fn(width, height, |x, y| {
        let first_pixel = *first_image.get_pixel(x, y);
        let second_pixel = *second_image.get_pixel(x, y);
        let first_pixel = if first_scalar == 1.0 {
            first_pixel.0
        } else {
            scaled(first_pixel.0, first_scalar)
        };
        let second_pixel = if second_scalar == 1.0 {
            second_pixel.0
        } else {
            scaled(second_pixel.0, second_scale)
        };
        Rgb(std::array::from_fn(|channel| {
            let value = if add {
                i32::from(first_pixel[channel]) + i32::from(second_pixel[channel])
            } else {
                i32::from(first_pixel[channel]) - i32::from(second_pixel[channel])
            };
            value.clamp(0, 255) as u8
        }))
    });
    state.image = output;
    state.format = if first_format == ImageFormat::Gray && second_format == ImageFormat::Gray {
        ImageFormat::Gray
    } else {
        ImageFormat::Color
    };
    Ok(())
}

fn image_read(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let file = string_property_any(stage, &["file"])?.unwrap_or_default();
    let handle_as_captured =
        bool_property_any(stage, &["handleAsCaptured", "handle-as-captured"])?.unwrap_or(false);
    ensure!(
        !handle_as_captured,
        "ImageRead handleAsCaptured requires camera emulation, which is not supported"
    );
    let file = file.trim();
    if file.is_empty() || !Path::new(file).exists() {
        return Ok(());
    }
    let opened = image::open(file).with_context(|| format!("reading image {file:?}"))?;
    let explicit_gray =
        string_property_any(stage, &["colorSpace", "color-space"])?.as_deref() == Some("Gray");
    let gray = explicit_gray
        || matches!(
            opened.color(),
            image::ColorType::L8
                | image::ColorType::L16
                | image::ColorType::La8
                | image::ColorType::La16
        );
    let rgb = opened.to_rgb8();
    if rgb.width() == 0 || rgb.height() == 0 {
        return Ok(());
    }
    state.image = rgb;
    state.format = if gray {
        ImageFormat::Gray
    } else {
        ImageFormat::Color
    };
    Ok(())
}

fn image_write_debug(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let prefix = string_property_any(stage, &["prefix"])?.unwrap_or_else(|| "debug".to_owned());
    let suffix = string_property_any(stage, &["suffix"])?.unwrap_or_else(|| ".png".to_owned());
    let Some(directory) = state.context.debug_directory.clone() else {
        return Ok(());
    };
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("creating debug directory {}", directory.display()))?;
    let filename = format!("{prefix}{}{suffix}", state.completed_stages.len());
    let path = directory.join(filename);
    let (width, height) = state.image.dimensions();
    image::save_buffer(
        &path,
        state.image.as_raw(),
        width,
        height,
        image::ColorType::Rgb8,
    )
    .with_context(|| format!("writing debug image to {}", path.display()))?;
    Ok(())
}

fn template_extension(stage: &CvStage) -> Result<String> {
    let extension =
        string_property_any(stage, &["extension"])?.unwrap_or_else(|| ".png".to_owned());
    if extension.trim().is_empty() {
        Ok(".png".to_owned())
    } else {
        Ok(extension.trim().to_owned())
    }
}

fn template_prefix(stage: &CvStage) -> Result<String> {
    Ok(string_property_any(stage, &["prefix"])?.unwrap_or_default())
}

fn resolve_template_read_path(stage: &CvStage, state: &ExecutionState) -> Result<Option<PathBuf>> {
    let extension = template_extension(stage)?;
    let template_file =
        string_property_any(stage, &["templateFile", "template-file"])?.unwrap_or_default();
    let template_file = template_file.trim();
    if !template_file.is_empty() && template_file.ends_with(&extension) {
        return Ok(Some(PathBuf::from(template_file)));
    }
    let directory = if template_file.is_empty() {
        state
            .context
            .configuration_directory
            .clone()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("templates")
    } else {
        PathBuf::from(template_file)
    };
    let prefix = template_prefix(stage)?;
    if let Some(part_id) = state
        .context
        .part_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        let candidate = directory.join(format!("{prefix}{part_id}{extension}"));
        if candidate.exists() {
            return Ok(Some(candidate));
        }
    }
    if let Some(package_id) = state
        .context
        .package_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        let candidate = directory.join(format!("{prefix}{package_id}{extension}"));
        if candidate.exists() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn resolve_template_write_path(stage: &CvStage, state: &ExecutionState) -> Result<PathBuf> {
    let extension = template_extension(stage)?;
    let template_file =
        string_property_any(stage, &["templateFile", "template-file"])?.unwrap_or_default();
    let template_file = template_file.trim();
    let prefix = template_prefix(stage)?;
    if !template_file.is_empty() && template_file.ends_with(&extension) {
        let path = PathBuf::from(template_file);
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating template directory {}", parent.display()))?;
        }
        return Ok(path);
    }
    let directory = if template_file.is_empty() {
        state
            .context
            .configuration_directory
            .clone()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("templates")
            .join("new")
    } else {
        PathBuf::from(template_file)
    };
    let as_package = bool_property_any(stage, &["asPackage", "as-package"])?.unwrap_or(false);
    let id = if as_package {
        state.context.package_id.as_deref()
    } else {
        state.context.part_id.as_deref()
    }
    .map(str::trim)
    .filter(|id| !id.is_empty())
    .context("No feeder, part, or useable templateFile found. Cannot figure out part name.")?;
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("creating template directory {}", directory.display()))?;
    Ok(directory.join(format!("{prefix}{id}{extension}")))
}

fn read_part_template_image(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(path) = resolve_template_read_path(stage, state)? else {
        return Ok(());
    };
    if !path.exists() {
        return Ok(());
    }
    let opened =
        image::open(&path).with_context(|| format!("reading template image {}", path.display()))?;
    let explicit_gray =
        string_property_any(stage, &["colorSpace", "color-space"])?.as_deref() == Some("Gray");
    let gray = explicit_gray
        || matches!(
            opened.color(),
            image::ColorType::L8
                | image::ColorType::L16
                | image::ColorType::La8
                | image::ColorType::La16
        );
    let rgb = opened.to_rgb8();
    let (width, height) = rgb.dimensions();
    if width == 0 || height == 0 {
        return Ok(());
    }
    let model = DetectedRotatedRect {
        x: f64::from(width) / 2.0,
        y: f64::from(height) / 2.0,
        width: f64::from(width),
        height: f64::from(height),
        angle: 0.0,
    };
    state.image = rgb;
    state.format = if gray {
        ImageFormat::Gray
    } else {
        ImageFormat::Color
    };
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRect(model));
    Ok(())
}

fn write_part_template_image(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let path = resolve_template_write_path(stage, state)?;
    let (width, height) = state.image.dimensions();
    image::save_buffer(
        &path,
        state.image.as_raw(),
        width,
        height,
        image::ColorType::Rgb8,
    )
    .with_context(|| format!("writing template image to {}", path.display()))?;
    Ok(())
}

fn compose_result(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let image_name = stage_name_property_any(stage, &["imageStageName", "image-stage-name"])?
        .unwrap_or_default();
    if !image_name.trim().is_empty() {
        let (image, format) = require_stage_image(stage, state, image_name.trim())?;
        state.image = image;
        state.format = format;
    }
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    if !model_name.trim().is_empty() {
        let model = require_stage_result(stage, state, model_name.trim())?;
        state.results.insert(stage.name.clone(), model);
    }
    Ok(())
}

fn mask_model(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    ensure!(
        !model_name.trim().is_empty(),
        "Stage name for model must be specified."
    );
    let is_mask = bool_property_any(stage, &["isMask", "is-mask"])?.unwrap_or(false);
    let color = if stage.property_value("color").is_some() {
        color_property(stage, "color")?.unwrap_or(PipelineColor {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        })
    } else {
        PipelineColor {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        }
    };
    let model = require_stage_result(stage, state, model_name.trim())?;
    let (width, height) = state.image.dimensions();
    let mut mask_image = RgbImage::from_pixel(width, height, Rgb([0, 0, 0]));
    let white = [255, 255, 255];
    match &model {
        PipelineStageResult::RotatedRect(rect) => {
            fill_polygon(&mut mask_image, &rect.corners(), white);
        }
        PipelineStageResult::RotatedRects(rects) => {
            for rect in rects {
                fill_polygon(&mut mask_image, &rect.corners(), white);
            }
        }
        PipelineStageResult::Circles(circles) => {
            for circle in circles {
                let radius = (circle.diameter / 2.0).trunc().max(0.0) as i64;
                fill_circle(
                    &mut mask_image,
                    circle.x.round() as i64,
                    circle.y.round() as i64,
                    radius,
                    white,
                );
            }
        }
        PipelineStageResult::Contours(contours) => {
            for contour in contours {
                fill_polygon(&mut mask_image, &contour.points, white);
            }
        }
        _ => {}
    }
    let source = state.image.clone();
    let mut output = RgbImage::from_pixel(width, height, Rgb([color.r, color.g, color.b]));
    for (x, y, mask_pixel) in mask_image.enumerate_pixels() {
        let inside = mask_pixel.0[0] != 0;
        let keep = if is_mask { !inside } else { inside };
        if keep {
            *output.get_pixel_mut(x, y) = *source.get_pixel(x, y);
        }
    }
    state.image = output;
    state.results.insert(stage.name.clone(), model);
    Ok(())
}

fn closest_model(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    if model_name.trim().is_empty() {
        return Ok(());
    }
    let filter_name = stage_name_property_any(stage, &["filterStageName", "filter-stage-name"])?
        .unwrap_or_default();
    let tolerance = number_property_any(stage, &["tolerance"])?.unwrap_or(0.2);
    let scale = number_property_any(stage, &["scale"])?.unwrap_or(1.0);
    ensure!(
        tolerance.is_finite() && scale.is_finite(),
        "ClosestModel tolerance and scale must be finite"
    );
    let filter_rect = if filter_name.trim().is_empty() {
        None
    } else {
        match require_stage_result(stage, state, filter_name.trim())? {
            PipelineStageResult::RotatedRect(rect) => Some(rect),
            PipelineStageResult::RotatedRects(rects) => rects.first().copied(),
            _ => None,
        }
    };
    let candidates = match require_stage_result(stage, state, model_name.trim())? {
        PipelineStageResult::RotatedRect(rect) => vec![rect],
        PipelineStageResult::RotatedRects(rects) => rects,
        _ => return Ok(()),
    };
    let bounds = filter_rect.map(|rect| {
        let height = rect.width.max(rect.height);
        let width = rect.width.min(rect.height);
        (
            width * (1.0 - tolerance / 2.0) * scale,
            width * (1.0 + tolerance / 2.0) * scale,
            height * (1.0 - tolerance / 2.0) * scale,
            height * (1.0 + tolerance / 2.0) * scale,
        )
    });
    let center_x = f64::from(state.image.width()) / 2.0;
    let center_y = f64::from(state.image.height()) / 2.0;
    let mut distance = 10e8;
    let mut closest = None;
    for rect in candidates {
        let height = rect.width.max(rect.height);
        let width = rect.width.min(rect.height);
        if let Some((width_min, width_max, height_min, height_max)) = bounds {
            if height > height_max || height < height_min || width > width_max || width < width_min
            {
                continue;
            }
        }
        let dc = (center_x - rect.x).hypot(center_y - rect.y);
        if dc < distance {
            distance = dc;
            closest = Some(rect);
        }
    }
    if let Some(closest) = closest {
        state.results.insert(
            stage.name.clone(),
            PipelineStageResult::RotatedRects(vec![closest]),
        );
    }
    Ok(())
}

fn create_model_template_image(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    if model_name.trim().is_empty() {
        return Ok(());
    }
    let rect = match require_stage_result(stage, state, model_name.trim())? {
        PipelineStageResult::RotatedRect(rect) => rect,
        PipelineStageResult::RotatedRects(rects) => match rects.first() {
            Some(rect) => *rect,
            None => return Ok(()),
        },
        _ => return Ok(()),
    };
    let degrees = number_property_any(stage, &["degrees"])?.unwrap_or(0.0);
    let (image, rect) = template_stages::create_model_template_image(&state.image, rect, degrees)?;
    state.image = image;
    state
        .results
        .insert(stage.name.clone(), PipelineStageResult::RotatedRect(rect));
    Ok(())
}

fn match_template_stage(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(template_name) =
        stage_name_property_any(stage, &["templateStageName", "template-stage-name"])?
    else {
        return Ok(());
    };
    if template_name.trim().is_empty() {
        return Ok(());
    }
    let (template_image, _) = require_stage_image(stage, state, template_name.trim())?;
    let threshold = number_property_any(stage, &["threshold"])?.unwrap_or(0.7);
    let corr = number_property_any(stage, &["corr"])?.unwrap_or(0.85);
    let normalize = bool_property_any(stage, &["normalize"])?.unwrap_or(true);
    let max_distance = int_property_any(stage, &["maxDistance", "max-distance"])?.unwrap_or(10000);
    let scores = template_stages::match_template_scores(&state.image, &template_image)?;
    let range_min = threshold.max(corr * scores.max_val);
    let maxima = scores.local_maxima(range_min, scores.max_val);
    let center_x = f64::from(state.image.width()) / 2.0;
    let center_y = f64::from(state.image.height()) / 2.0;
    let mut matches = Vec::new();
    for (x, y) in maxima {
        let distance = (f64::from(x) - center_x).hypot(f64::from(y) - center_y);
        if distance < max_distance as f64 {
            let raw = scores.score(x, y).unwrap_or(0.0);
            let score = if normalize {
                if scores.max_val != 0.0 {
                    raw / scores.max_val
                } else {
                    raw
                }
            } else {
                raw
            };
            matches.push(TemplateMatch {
                x,
                y,
                width: template_image.width(),
                height: template_image.height(),
                score,
            });
        }
    }
    matches.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::TemplateMatches(matches),
    );
    Ok(())
}

fn match_part_template_stage(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let template_name =
        stage_name_property_any(stage, &["templateStageName", "template-stage-name"])?
            .unwrap_or_default();
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    if template_name.trim().is_empty() || model_name.trim().is_empty() {
        return Ok(());
    }
    let (template_image, _) = require_stage_image(stage, state, template_name.trim())?;
    let template_rect = state
        .results
        .get(template_name.trim())
        .and_then(|result| match result {
            PipelineStageResult::RotatedRect(rect) => Some(*rect),
            _ => None,
        });
    let candidate = match require_stage_result(stage, state, model_name.trim())? {
        PipelineStageResult::RotatedRect(rect) => rect,
        PipelineStageResult::RotatedRects(rects) => match rects.first() {
            Some(rect) => *rect,
            None => return Ok(()),
        },
        _ => return Ok(()),
    };
    let threshold = number_property_any(stage, &["threshold"])?.unwrap_or(0.4);
    let matches = template_stages::match_part_template(
        &state.image,
        &template_image,
        template_rect,
        &[candidate],
        threshold,
    )?;
    if matches.is_empty() {
        return Ok(());
    }
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::RotatedRects(matches),
    );
    Ok(())
}

fn match_parts_template_stage(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let template_name =
        stage_name_property_any(stage, &["templateStageName", "template-stage-name"])?
            .unwrap_or_default();
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    if template_name.trim().is_empty() || model_name.trim().is_empty() {
        return Ok(());
    }
    let (template_image, _) = require_stage_image(stage, state, template_name.trim())?;
    let template_rect = state
        .results
        .get(template_name.trim())
        .and_then(|result| match result {
            PipelineStageResult::RotatedRect(rect) => Some(*rect),
            _ => None,
        });
    let candidates = match require_stage_result(stage, state, model_name.trim())? {
        PipelineStageResult::RotatedRect(rect) => vec![rect],
        PipelineStageResult::RotatedRects(rects) => rects,
        _ => return Ok(()),
    };
    let threshold = number_property_any(stage, &["threshold"])?.unwrap_or(0.85);
    let matches = template_stages::match_parts_template(
        &state.image,
        &template_image,
        template_rect,
        &candidates,
        threshold,
    )?;
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::RotatedRects(matches),
    );
    Ok(())
}

fn filter_rects(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let Some(stage_name) = stage_name_property_any(
        stage,
        &["rotatedRectsStageName", "rotated-rects-stage-name"],
    )?
    else {
        return Ok(());
    };
    if stage_name.trim().is_empty() {
        return Ok(());
    }
    let model = require_stage_result(stage, state, stage_name.trim())?;
    let single = matches!(model, PipelineStageResult::RotatedRect(_));
    let rects = match model {
        PipelineStageResult::RotatedRect(rect) => vec![rect],
        PipelineStageResult::RotatedRects(rects) => rects,
        _ => bail!(
            "stage {}: earlier stage {:?} does not contain rotated rects",
            stage.name,
            stage_name.trim()
        ),
    };
    let width_max = number_property_any(stage, &["widthMax", "width-max"])?.unwrap_or(50.0);
    let width_min = number_property_any(stage, &["widthMin", "width-min"])?.unwrap_or(25.0);
    let length_max = number_property_any(stage, &["lengthMax", "length-max"])?.unwrap_or(50.0);
    let length_min = number_property_any(stage, &["lengthMin", "length-min"])?.unwrap_or(25.0);
    let aspect_max =
        number_property_any(stage, &["aspectRatioMax", "aspect-ratio-max"])?.unwrap_or(0.0);
    let aspect_min =
        number_property_any(stage, &["aspectRatioMin", "aspect-ratio-min"])?.unwrap_or(0.0);
    let _ = bool_property_any(stage, &["enableLogging", "enable-logging"])?;
    let mut wmax = width_max.max(width_min);
    let mut wmin = width_max.min(width_min);
    let mut lmax = length_max.max(length_min);
    let mut lmin = length_max.min(length_min);
    let armax = aspect_max.max(aspect_min);
    let armin = aspect_max.min(aspect_min);
    ensure!(
        !(armin == 0.0 && (wmax == 0.0 || lmax == 0.0)),
        "If width or length limits are 0, then both aspectRatioMax and aspectRatioMin must be non zero."
    );
    let size_type;
    if armax != 0.0 && wmax == 0.0 && lmax == 0.0 {
        size_type = 2;
    } else if lmax == 0.0 {
        lmax = wmax / armin;
        lmin = wmin / armax;
        size_type = 1;
    } else if wmax == 0.0 {
        wmax = lmax * armax;
        wmin = lmin * armin;
        size_type = 1;
    } else {
        size_type = 3;
    }
    let mut results = Vec::new();
    for rect in rects {
        let rw = rect.width.max(rect.height);
        let rl = rect.width.min(rect.height);
        let rar = rw / rl;
        if rar.is_nan() || rar.is_infinite() {
            continue;
        }
        let (rect_wmax, rect_wmin, rect_lmax, rect_lmin) = if size_type == 2 {
            (rl * armax, rl * armin, rl, rl)
        } else {
            (wmax, wmin, lmax, lmin)
        };
        let width_ok = rw >= rect_wmin && rw <= rect_wmax;
        let length_ok = rl >= rect_lmin && rl <= rect_lmax;
        let aspect_ok = rar >= armin && rar <= armax;
        if width_ok && length_ok && (size_type == 3 || aspect_ok) {
            results.push(rect);
        }
    }
    if results.is_empty() {
        return Ok(());
    }
    let output = if single {
        PipelineStageResult::RotatedRect(results[0])
    } else {
        PipelineStageResult::RotatedRects(results)
    };
    state.results.insert(stage.name.clone(), output);
    Ok(())
}

fn affine_warp(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let unit = string_property_any(stage, &["lengthUnit", "length-unit"])?
        .unwrap_or_else(|| "Millimeters".to_owned());
    let factor_mm = match unit.as_str() {
        "Millimeters" => 1.0,
        "Inches" => 25.4,
        "Microns" => 0.001,
        "Centimeters" => 10.0,
        "Mils" => 0.0254,
        other => bail!(
            "unknown lengthUnit {other:?}; expected Millimeters, Inches, Microns, Centimeters or Mils"
        ),
    };
    let upp = state
        .context
        .units_per_pixel_mm
        .context("AffineWarp requires units_per_pixel_mm context")?;
    ensure!(
        upp[0].is_finite() && upp[1].is_finite() && upp[0] > 0.0 && upp[1] > 0.0,
        "AffineWarp requires positive units_per_pixel_mm"
    );
    let x0 = number_property_any(stage, &["x0", "x-0"])?.unwrap_or(0.0) * factor_mm;
    let y0 = number_property_any(stage, &["y0", "y-0"])?.unwrap_or(0.0) * factor_mm;
    let x1 = number_property_any(stage, &["x1", "x-1"])?.unwrap_or(0.0) * factor_mm;
    let y1 = number_property_any(stage, &["y1", "y-1"])?.unwrap_or(0.0) * factor_mm;
    let x2 = number_property_any(stage, &["x2", "x-2"])?.unwrap_or(0.0) * factor_mm;
    let y2 = number_property_any(stage, &["y2", "y-2"])?.unwrap_or(0.0) * factor_mm;
    let scale = number_property_any(stage, &["scale"])?.unwrap_or(1.0);
    ensure!(
        scale.is_finite() && scale > 0.0,
        "AffineWarp scale must be positive"
    );
    let rectify = bool_property_any(stage, &["rectify"])?.unwrap_or(true);
    let w = (x1 - x0).hypot(y1 - y0);
    let mut h = (x2 - x0).hypot(y2 - y0);
    if w == 0.0 || h == 0.0 {
        return Ok(());
    }
    let (mut x2_effective, mut y2_effective) = (x2, y2);
    if rectify {
        let ux = (x1 - x0) / w;
        let uy = (y1 - y0) / w;
        let nx = -uy;
        let ny = ux;
        let hx = x2 - x0;
        let hy = y2 - y0;
        h = hx * nx + hy * ny;
        x2_effective = x0 + h * nx;
        y2_effective = y0 + h * ny;
    }
    let (width, height) = state.image.dimensions();
    let center_x = f64::from(width) / 2.0;
    let center_y = f64::from(height) / 2.0;
    let to_px = |x: f64, y: f64| -> (f64, f64) { (x / upp[0] + center_x, -y / upp[1] + center_y) };
    let p0 = to_px(x0, y0);
    let p1 = to_px(x1, y1);
    let p2 = to_px(x2_effective, y2_effective);
    let w_px = scale * w / upp[0];
    let h_px = scale * h.abs() / upp[1];
    ensure!(
        w_px.is_finite() && h_px.is_finite(),
        "AffineWarp produced non-finite dimensions"
    );
    let diagonal = (f64::from(width).powi(2) + f64::from(height).powi(2)).sqrt();
    ensure!(
        !(w_px > diagonal + 2.0 || h_px > diagonal + 2.0),
        "affineWarp must not generate an image that is larger than the original"
    );
    let (warped, transform) =
        template_stages::affine_warp_image(&state.image, p0, p1, p2, w_px, h_px)?;
    state.image = warped;
    state.results.insert(
        stage.name.clone(),
        PipelineStageResult::AffineTransform(transform),
    );
    Ok(())
}

fn affine_unwarp(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let warp_name =
        stage_name_property_any(stage, &["warpStageName", "warp-stage-name"])?.unwrap_or_default();
    if warp_name.trim().is_empty() {
        return Ok(());
    }
    let results_name = stage_name_property_any(stage, &["resultsStageName", "results-stage-name"])?
        .unwrap_or_default();
    let model = if results_name.trim().is_empty() {
        state
            .working_model
            .clone()
            .context("AffineUnwarp requires a working model")?
    } else {
        require_stage_result(stage, state, results_name.trim())?
    };
    let transform = match require_stage_result(stage, state, warp_name.trim())? {
        PipelineStageResult::AffineTransform(transform) => transform,
        _ => bail!(
            "stage {}: earlier stage {:?} is not an AffineWarp transform",
            stage.name,
            warp_name.trim()
        ),
    };
    let output = match model {
        PipelineStageResult::RotatedRect(rect) => PipelineStageResult::RotatedRect(
            template_stages::unwarp_rotated_rect(&transform, rect)?,
        ),
        PipelineStageResult::RotatedRects(rects) => {
            let mut output = Vec::with_capacity(rects.len());
            for rect in rects {
                output.push(template_stages::unwarp_rotated_rect(&transform, rect)?);
            }
            PipelineStageResult::RotatedRects(output)
        }
        PipelineStageResult::Circles(circles) => {
            let mut output = Vec::with_capacity(circles.len());
            for circle in circles {
                output.push(template_stages::unwarp_circle(&transform, circle)?);
            }
            PipelineStageResult::Circles(output)
        }
        PipelineStageResult::Points(points) => {
            let inverse = transform.inverse()?;
            PipelineStageResult::Points(
                points
                    .into_iter()
                    .map(|point| {
                        let (x, y) = inverse.apply(point.x, point.y);
                        ImagePoint { x, y }
                    })
                    .collect(),
            )
        }
        PipelineStageResult::Lines(lines) => {
            let inverse = transform.inverse()?;
            PipelineStageResult::Lines(
                lines
                    .into_iter()
                    .map(|line| {
                        let (x1, y1) = inverse.apply(line.x1, line.y1);
                        let (x2, y2) = inverse.apply(line.x2, line.y2);
                        DetectedLine { x1, y1, x2, y2 }
                    })
                    .collect(),
            )
        }
        PipelineStageResult::Contours(contours) => {
            let inverse = transform.inverse()?;
            PipelineStageResult::Contours(
                contours
                    .into_iter()
                    .map(|contour| {
                        let points: Vec<ImagePoint> = contour
                            .points
                            .into_iter()
                            .map(|point| {
                                let (x, y) = inverse.apply(point.x, point.y);
                                ImagePoint { x, y }
                            })
                            .collect();
                        let area = polygon_area(&points);
                        DetectedContour {
                            points,
                            area,
                            is_hole: contour.is_hole,
                        }
                    })
                    .collect(),
            )
        }
        PipelineStageResult::TemplateMatches(matches) => {
            let inverse = transform.inverse()?;
            let mut output = Vec::with_capacity(matches.len());
            for m in matches {
                let (mut x0, mut y0) = inverse.apply(f64::from(m.x), f64::from(m.y));
                let (mut x1, mut y1) = inverse.apply(
                    f64::from(m.x) + f64::from(m.width),
                    f64::from(m.y) + f64::from(m.height),
                );
                if x0 < x1 {
                    std::mem::swap(&mut x0, &mut x1);
                }
                if y0 < y1 {
                    std::mem::swap(&mut y0, &mut y1);
                }
                output.push(TemplateMatch {
                    x: x0.max(0.0).round() as u32,
                    y: y0.max(0.0).round() as u32,
                    width: (x1 - x0).max(0.0).round() as u32,
                    height: (y1 - y0).max(0.0).round() as u32,
                    score: m.score,
                });
            }
            PipelineStageResult::TemplateMatches(output)
        }
        _ => bail!("Unsupported model type."),
    };
    state.results.insert(stage.name.clone(), output);
    Ok(())
}

fn rotated_rect_property(
    rect: &DetectedRotatedRect,
    property: &str,
) -> Result<PipelineStageResult> {
    match property {
        "x" => Ok(PipelineStageResult::Number(rect.x)),
        "y" => Ok(PipelineStageResult::Number(rect.y)),
        "width" => Ok(PipelineStageResult::Number(rect.width)),
        "height" => Ok(PipelineStageResult::Number(rect.height)),
        "angle" => Ok(PipelineStageResult::Number(rect.angle)),
        "center" => Ok(PipelineStageResult::Point(ImagePoint {
            x: rect.x,
            y: rect.y,
        })),
        _ => bail!("Unknown RotatedRect property {property:?}"),
    }
}

fn circle_property(circle: &DetectedCircle, property: &str) -> Result<PipelineStageResult> {
    match property {
        "x" => Ok(PipelineStageResult::Number(circle.x)),
        "y" => Ok(PipelineStageResult::Number(circle.y)),
        "diameter" => Ok(PipelineStageResult::Number(circle.diameter)),
        "center" => Ok(PipelineStageResult::Point(ImagePoint {
            x: circle.x,
            y: circle.y,
        })),
        _ => bail!("Unknown Circle property {property:?}"),
    }
}

fn template_match_property(matched: &TemplateMatch, property: &str) -> Result<PipelineStageResult> {
    match property {
        "x" => Ok(PipelineStageResult::Number(f64::from(matched.x))),
        "y" => Ok(PipelineStageResult::Number(f64::from(matched.y))),
        "width" => Ok(PipelineStageResult::Number(f64::from(matched.width))),
        "height" => Ok(PipelineStageResult::Number(f64::from(matched.height))),
        "score" => Ok(PipelineStageResult::Number(matched.score)),
        _ => bail!("Unknown TemplateMatch property {property:?}"),
    }
}

fn ocr_property(
    model: &crate::vision::ocr::OcrModel,
    property: &str,
) -> Result<PipelineStageResult> {
    match property {
        "numChars" | "num_chars" => Ok(PipelineStageResult::Number(model.num_chars as f64)),
        "overallScore" | "overall_score" => Ok(PipelineStageResult::Number(model.overall_score)),
        "avgScore" | "avg_score" => Ok(PipelineStageResult::Number(model.avg_score())),
        _ => bail!("Unknown OcrModel property {property:?}"),
    }
}

fn read_model_property(stage: &CvStage, state: &mut ExecutionState) -> Result<()> {
    let model_name = stage_name_property_any(stage, &["modelStageName", "model-stage-name"])?
        .unwrap_or_default();
    ensure!(!model_name.trim().is_empty(), "modelStageName is required.");
    let property_name =
        string_property_any(stage, &["propertyName", "property-name"])?.unwrap_or_default();
    ensure!(
        !property_name.trim().is_empty(),
        "propertyName is required."
    );
    let model = require_stage_result(stage, state, model_name.trim())?;
    let property = property_name.trim();
    let output = match &model {
        PipelineStageResult::RotatedRect(rect) => rotated_rect_property(rect, property)?,
        PipelineStageResult::RotatedRects(rects) => match rects.as_slice() {
            [rect] => rotated_rect_property(rect, property)?,
            _ => bail!("Unsupported model property {property:?} for RotatedRects"),
        },
        PipelineStageResult::Circles(circles) => match circles.as_slice() {
            [circle] => circle_property(circle, property)?,
            _ => bail!("Unsupported model property {property:?} for Circles"),
        },
        PipelineStageResult::TemplateMatches(matches) => match matches.as_slice() {
            [matched] => template_match_property(matched, property)?,
            _ => bail!("Unsupported model property {property:?} for TemplateMatches"),
        },
        PipelineStageResult::Ocr(model) => ocr_property(model, property)?,
        _ => bail!("Unsupported model type."),
    };
    state.results.insert(stage.name.clone(), output);
    Ok(())
}

fn string_property(stage: &CvStage, name: &str) -> Result<Option<String>> {
    match stage.property_value(name) {
        None => Ok(None),
        Some(PipelineValue::String(value)) => Ok(Some(value.clone())),
        Some(PipelineValue::Integer(value)) => Ok(Some(value.to_string())),
        Some(PipelineValue::Number(value)) if value.is_finite() => Ok(Some(value.to_string())),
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
        Border::Reflect101 => reflect101_index(index, len),
    }
}

fn gaussian_kernel(size: usize) -> Vec<f64> {
    // OpenCV's sigma=0 kernels are fixed integer tables for sizes 3, 5, 7 and 9.
    match size {
        3 => return vec![0.25, 0.5, 0.25],
        5 => return vec![0.0625, 0.25, 0.375, 0.25, 0.0625],
        7 => {
            return vec![
                0.03125, 0.109375, 0.21875, 0.28125, 0.21875, 0.109375, 0.03125,
            ];
        }
        9 => {
            return vec![
                4.0 / 256.0,
                13.0 / 256.0,
                30.0 / 256.0,
                51.0 / 256.0,
                60.0 / 256.0,
                51.0 / 256.0,
                30.0 / 256.0,
                13.0 / 256.0,
                4.0 / 256.0,
            ];
        }
        _ => {}
    }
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
    // Java `FluentCv.indexedColor` uses integer arithmetic for the HSL input
    // and `HslColor` with float arithmetic; the resulting float components
    // are rounded by `java.awt.Color(float, float, float)`.
    let hue = ((index * 59) % 360) as f32;
    let saturation = ((index * index) % 100).max(80) as f32;
    let lightness = ((index * index) % 100).max(50) as f32;
    let h = (hue % 360.0) / 360.0;
    let s = saturation / 100.0;
    let l = lightness / 100.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        (l + s) - (s * l)
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |p: f32, q: f32, mut h: f32| {
        if h < 0.0 {
            h += 1.0;
        }
        if h > 1.0 {
            h -= 1.0;
        }
        if 6.0 * h < 1.0 {
            p + ((q - p) * 6.0 * h)
        } else if 2.0 * h < 1.0 {
            q
        } else if 3.0 * h < 2.0 {
            p + ((q - p) * 6.0 * ((2.0 / 3.0) - h))
        } else {
            p
        }
    };
    let r = hue_to_rgb(p, q, h + (1.0 / 3.0)).clamp(0.0, 1.0);
    let g = hue_to_rgb(p, q, h).clamp(0.0, 1.0);
    let b = hue_to_rgb(p, q, h - (1.0 / 3.0)).clamp(0.0, 1.0);
    [r, g, b].map(|value| ((value * 255.0 + 0.5).clamp(0.0, 255.0)) as u8)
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
