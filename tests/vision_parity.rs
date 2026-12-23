//! Parity checks against reference fixtures generated with the original
//! Java/OpenCV pipeline stages.
//!
//! `tests/fixtures/vision-parity/cases.json` stores the saved pipeline XML,
//! input PNGs, Java/OpenCV expected PNGs and expected stage result models.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use image::{RgbImage, image_dimensions};
use openpnp::model::CvPipeline;
use openpnp::vision::pipeline_exec::{
    DetectedKeyPoint, DetectedLine, DetectedRotatedRect, PipelineContext, PipelineStageResult,
    execute_pipeline_with_context,
};
use serde::Deserialize;

const EXPECTED_CASE_COUNT: usize = 44;

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision-parity")
}

fn forward_slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    provenance: Provenance,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provenance {
    generated_by: String,
    java_version: String,
    opencv_version: String,
    stage_sources: String,
    notes: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    description: String,
    input: String,
    pipeline: String,
    #[serde(default)]
    expected_image: Option<String>,
    #[serde(default)]
    image_tolerance: Option<ImageTolerance>,
    #[serde(default)]
    results: BTreeMap<String, ExpectedResult>,
    #[serde(default)]
    units_per_pixel_mm: Option<[f64; 2]>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ImageTolerance {
    /// A pixel counts as mismatched when its largest RGB channel difference
    /// exceeds this value.
    max_channel_diff: u8,
    /// Maximum number of pixels above `max_channel_diff`.
    max_mismatched_pixels: usize,
    /// Maximum sum of per-pixel largest RGB channel differences.
    max_total_channel_diff: u64,
    ignore_rects: Vec<IgnoreRect>,
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IgnoreRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl IgnoreRect {
    fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ExpectedResult {
    Circles {
        items: Vec<ExpectedCircle>,
    },
    RotatedRects {
        items: Vec<ExpectedRect>,
    },
    KeyPoints {
        items: Vec<ExpectedKeyPoint>,
    },
    TemplateMatches {
        items: Vec<ExpectedTemplateMatch>,
    },
    Ocr {
        text: String,
        num_chars: u64,
        overall_score: f64,
    },
    RotatedRect {
        item: ExpectedRect,
    },
    Points {
        items: Vec<ExpectedPoint>,
    },
    Number {
        value: f64,
    },
    Lines {
        items: Vec<ExpectedLine>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedCircle {
    x: f64,
    y: f64,
    diameter: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    angle: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedKeyPoint {
    x: f64,
    y: f64,
    size: f64,
    angle: f64,
    response: f64,
    octave: i32,
    class_id: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedTemplateMatch {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    score: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedPoint {
    x: f64,
    y: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedLine {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

#[test]
fn rust_stages_match_java_opencv_reference_fixtures() {
    let fixtures = fixtures_dir();
    let manifest_text = fs::read_to_string(fixtures.join("cases.json"))
        .expect("read tests/fixtures/vision-parity/cases.json");
    let manifest: Manifest = serde_json::from_str(&manifest_text).expect("parse parity manifest");

    let validation_errors = validate_manifest(&fixtures, &manifest);
    assert!(
        validation_errors.is_empty(),
        "{} parity manifest error(s):\n{}",
        validation_errors.len(),
        validation_errors.join("\n")
    );

    let mut failures = Vec::new();
    for case in &manifest.cases {
        if let Err(errors) = run_case(&fixtures, case) {
            for error in errors {
                failures.push(format!("[{}] {error}", case.name));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} Java/OpenCV parity check(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn validate_manifest(fixtures: &Path, manifest: &Manifest) -> Vec<String> {
    let mut errors = Vec::new();
    let provenance = &manifest.provenance;
    for (field, value) in [
        ("generated_by", &provenance.generated_by),
        ("java_version", &provenance.java_version),
        ("opencv_version", &provenance.opencv_version),
        ("stage_sources", &provenance.stage_sources),
        ("notes", &provenance.notes),
    ] {
        if value.trim().is_empty() {
            errors.push(format!("provenance.{field} must not be empty"));
        }
    }
    if !provenance.generated_by.contains("Java/OpenCV") {
        errors.push("provenance.generated_by must state Java/OpenCV provenance".to_owned());
    }
    if manifest.cases.len() != EXPECTED_CASE_COUNT {
        errors.push(format!(
            "expected {EXPECTED_CASE_COUNT} parity cases, found {}",
            manifest.cases.len()
        ));
    }
    let mut names = HashSet::new();
    for case in &manifest.cases {
        if case.name.trim().is_empty() {
            errors.push("case name must not be empty".to_owned());
        } else if !names.insert(case.name.as_str()) {
            errors.push(format!("duplicate parity case {:?}", case.name));
        }
        if case.description.trim().is_empty() {
            errors.push(format!("[{}] description must not be empty", case.name));
        }
        if !fixtures.join(&case.input).is_file() {
            errors.push(format!(
                "[{}] input file does not exist: {}",
                case.name, case.input
            ));
        }
        match &case.expected_image {
            Some(expected_image) => {
                let expected_path = fixtures.join(expected_image);
                match image_dimensions(&expected_path) {
                    Ok((width, height)) => {
                        let default_tolerance = ImageTolerance::default();
                        let tolerance = case.image_tolerance.as_ref().unwrap_or(&default_tolerance);
                        validate_tolerance(&case.name, tolerance, width, height, &mut errors);
                    }
                    Err(error) => errors.push(format!(
                        "[{}] cannot read expected image {expected_image}: {error}",
                        case.name
                    )),
                }
            }
            None if case.image_tolerance.is_some() => errors.push(format!(
                "[{}] image_tolerance requires expected_image",
                case.name
            )),
            None => {}
        }
    }
    errors
}

fn validate_tolerance(
    case_name: &str,
    tolerance: &ImageTolerance,
    width: u32,
    height: u32,
    errors: &mut Vec<String>,
) {
    let nonzero_tolerance = tolerance.max_channel_diff > 0
        || tolerance.max_mismatched_pixels > 0
        || tolerance.max_total_channel_diff > 0
        || !tolerance.ignore_rects.is_empty();
    if nonzero_tolerance
        && tolerance
            .reason
            .as_deref()
            .is_none_or(|reason| reason.trim().is_empty())
    {
        errors.push(format!(
            "[{case_name}] non-zero image tolerance must include a documented reason"
        ));
    }
    if tolerance.max_channel_diff == u8::MAX {
        errors.push(format!(
            "[{case_name}] max_channel_diff must be below 255 (255 makes mismatches impossible)"
        ));
    }
    for (index, rect) in tolerance.ignore_rects.iter().enumerate() {
        if rect.width == 0 || rect.height == 0 {
            errors.push(format!(
                "[{case_name}] ignore rect {index} must have a positive size"
            ));
            continue;
        }
        let Some(right) = rect.x.checked_add(rect.width) else {
            errors.push(format!("[{case_name}] ignore rect {index} x overflows"));
            continue;
        };
        let Some(bottom) = rect.y.checked_add(rect.height) else {
            errors.push(format!("[{case_name}] ignore rect {index} y overflows"));
            continue;
        };
        if right > width || bottom > height {
            errors.push(format!(
                "[{case_name}] ignore rect {index} ({},{},{},{}) exceeds {width}x{height}",
                rect.x, rect.y, rect.width, rect.height
            ));
        }
    }
    let checked_pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            !tolerance
                .ignore_rects
                .iter()
                .any(|rect| rect.contains(x, y))
        })
        .count();
    if checked_pixels == 0 {
        errors.push(format!(
            "[{case_name}] ignore rects cover the whole expected image"
        ));
        return;
    }
    if tolerance.max_mismatched_pixels >= checked_pixels {
        errors.push(format!(
            "[{case_name}] max_mismatched_pixels {} must be below checked pixel count {checked_pixels}",
            tolerance.max_mismatched_pixels
        ));
    }
    let max_possible_total = u64::from(u8::MAX) * checked_pixels as u64;
    if tolerance.max_total_channel_diff >= max_possible_total {
        errors.push(format!(
            "[{case_name}] max_total_channel_diff {} must be below the maximum possible diff {max_possible_total}",
            tolerance.max_total_channel_diff
        ));
    }
}

fn run_case(fixtures: &Path, case: &Case) -> Result<(), Vec<String>> {
    let input_path = fixtures.join(&case.input);
    let input = image::open(&input_path)
        .map_err(|error| vec![format!("cannot read input image: {error}")])?
        .to_rgb8();
    let pipeline_xml = case
        .pipeline
        .replace("__FIXTURES__", &forward_slash(fixtures))
        .replace("__INPUT__", &forward_slash(&input_path));
    let pipeline = CvPipeline::from_xml_str(&pipeline_xml)
        .map_err(|error| vec![format!("pipeline XML: {error:#}")])?;
    let context = PipelineContext {
        units_per_pixel_mm: case.units_per_pixel_mm,
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, input, &context)
        .map_err(|error| vec![format!("pipeline execution: {error:#}")])?;

    let mut errors = Vec::new();
    if let Some(expected_image) = &case.expected_image {
        let expected_path = fixtures.join(expected_image);
        let default_tolerance = ImageTolerance::default();
        let tolerance = case.image_tolerance.as_ref().unwrap_or(&default_tolerance);
        if let Err(error) = compare_image(&expected_path, &output.image, tolerance) {
            errors.push(error);
        }
    }
    for (stage, expected) in &case.results {
        match output.result(stage.as_str()) {
            Some(actual) => errors.extend(compare_result(stage, expected, actual)),
            None => errors.push(format!(
                "stage {stage:?}: missing Rust result (completed stages: {:?})",
                output.completed_stages
            )),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn compare_image(
    expected_path: &Path,
    actual: &RgbImage,
    tolerance: &ImageTolerance,
) -> Result<(), String> {
    let expected = image::open(expected_path)
        .map_err(|error| format!("cannot read expected image: {error}"))?
        .to_rgb8();
    if expected.dimensions() != actual.dimensions() {
        return Err(format!(
            "image size differs: Java {:?}, Rust {:?}",
            expected.dimensions(),
            actual.dimensions()
        ));
    }
    let mut mismatched = 0usize;
    let mut total_diff = 0u64;
    let mut largest_diff = 0u8;
    let mut checked_pixels = 0usize;
    let mut mismatch_bbox: Option<(u32, u32, u32, u32)> = None;
    let mut examples = Vec::new();
    for (x, y, expected_pixel) in expected.enumerate_pixels() {
        if tolerance
            .ignore_rects
            .iter()
            .any(|rect| rect.contains(x, y))
        {
            continue;
        }
        checked_pixels += 1;
        let actual_pixel = actual.get_pixel(x, y);
        let pixel_diff = (0..3)
            .map(|channel| expected_pixel.0[channel].abs_diff(actual_pixel.0[channel]))
            .max()
            .unwrap_or(0);
        total_diff += u64::from(pixel_diff);
        largest_diff = largest_diff.max(pixel_diff);
        if pixel_diff > tolerance.max_channel_diff {
            mismatched += 1;
            mismatch_bbox = Some(match mismatch_bbox {
                Some((min_x, min_y, max_x, max_y)) => {
                    (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                }
                None => (x, y, x, y),
            });
            if examples.len() < 5 {
                examples.push(format!(
                    "({x},{y}) java={:?} rust={:?} diff={pixel_diff}",
                    expected_pixel.0, actual_pixel.0
                ));
            }
        }
    }
    let mut problems = Vec::new();
    if mismatched > tolerance.max_mismatched_pixels {
        problems.push(format!(
            "{mismatched} pixel(s) exceed channel tolerance {} (allowed {})",
            tolerance.max_channel_diff, tolerance.max_mismatched_pixels
        ));
    }
    if total_diff > tolerance.max_total_channel_diff {
        problems.push(format!(
            "total channel difference {total_diff} exceeds budget {}",
            tolerance.max_total_channel_diff
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        let bbox = mismatch_bbox.map_or_else(
            || "none".to_owned(),
            |(min_x, min_y, max_x, max_y)| format!("({min_x},{min_y})..=({max_x},{max_y})"),
        );
        Err(format!(
            "image differs: {}; checked {checked_pixels} pixel(s), mismatched {mismatched}, \
             total diff {total_diff}, largest channel diff {largest_diff}, mismatch bbox {bbox}; \
             examples: {}",
            problems.join("; "),
            examples.join(", ")
        ))
    }
}

fn compare_result(
    stage: &str,
    expected: &ExpectedResult,
    actual: &PipelineStageResult,
) -> Vec<String> {
    match expected {
        ExpectedResult::Circles { items } => match actual.circles() {
            Some(actual) => compare_circles(stage, items, actual),
            None => vec![format!("stage {stage:?}: expected circles, got {actual:?}")],
        },
        ExpectedResult::RotatedRects { items } => match actual.rotated_rects() {
            Some(actual) => compare_rotated_rects(stage, items, actual),
            None => vec![format!(
                "stage {stage:?}: expected rotated rects, got {actual:?}"
            )],
        },
        ExpectedResult::KeyPoints { items } => match actual.key_points() {
            Some(actual) => compare_key_points(stage, items, actual),
            None => vec![format!(
                "stage {stage:?}: expected key points, got {actual:?}"
            )],
        },
        ExpectedResult::TemplateMatches { items } => match actual.template_matches() {
            Some(actual) => compare_template_matches(stage, items, actual),
            None => vec![format!(
                "stage {stage:?}: expected template matches, got {actual:?}"
            )],
        },
        ExpectedResult::Ocr {
            text,
            num_chars,
            overall_score,
        } => match actual.ocr() {
            Some(actual) => compare_ocr(stage, text, *num_chars, *overall_score, actual),
            None => vec![format!(
                "stage {stage:?}: expected OCR model, got {actual:?}"
            )],
        },
        ExpectedResult::RotatedRect { item } => match actual.rotated_rect() {
            Some(actual) => compare_rotated_rects(
                stage,
                std::slice::from_ref(item),
                std::slice::from_ref(actual),
            ),
            None => vec![format!(
                "stage {stage:?}: expected rotated rect, got {actual:?}"
            )],
        },
        ExpectedResult::Points { items } => match actual.points() {
            Some(actual) => compare_points(stage, items, actual),
            None => vec![format!("stage {stage:?}: expected points, got {actual:?}")],
        },
        ExpectedResult::Number { value } => match actual.number() {
            Some(actual) => {
                const NUMBER_TOLERANCE: f64 = 1e-6;
                let mut errors = Vec::new();
                check_close(
                    &mut errors,
                    format!("stage {stage:?} number"),
                    *value,
                    actual,
                    NUMBER_TOLERANCE,
                );
                errors
            }
            None => vec![format!("stage {stage:?}: expected number, got {actual:?}")],
        },
        ExpectedResult::Lines { items } => match actual.lines() {
            Some(actual) => compare_lines(stage, items, actual),
            None => vec![format!("stage {stage:?}: expected lines, got {actual:?}")],
        },
    }
}

fn check_close(
    errors: &mut Vec<String>,
    label: String,
    expected: f64,
    actual: f64,
    tolerance: f64,
) {
    if (expected - actual).abs() > tolerance {
        errors.push(format!("{label}: Java {expected}, Rust {actual}"));
    }
}

fn nearest_unmatched<T>(
    x: f64,
    y: f64,
    actual: &[T],
    matched: &mut [bool],
    position: impl Fn(&T) -> (f64, f64),
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (actual_index, candidate) in actual.iter().enumerate() {
        if matched[actual_index] {
            continue;
        }
        let (candidate_x, candidate_y) = position(candidate);
        let distance = (x - candidate_x).abs().max((y - candidate_y).abs());
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((actual_index, distance));
        }
    }
    best.map(|(actual_index, _)| actual_index)
}

fn angle_difference_180(left: f64, right: f64) -> f64 {
    let difference = (left - right).rem_euclid(180.0);
    difference.min(180.0 - difference)
}

fn angle_difference_360(left: f64, right: f64) -> f64 {
    let difference = (left - right).rem_euclid(360.0);
    difference.min(360.0 - difference)
}

/// Direction of the major axis of an OpenCV `RotatedRect`: width runs along
/// `angle`, height runs along `angle + 90`.
fn major_axis_direction(width: f64, height: f64, angle: f64) -> f64 {
    if height > width { angle + 90.0 } else { angle }
}

fn compare_circles(
    stage: &str,
    items: &[ExpectedCircle],
    actual: &[openpnp::vision::pipeline_exec::DetectedCircle],
) -> Vec<String> {
    const POSITION_TOLERANCE: f64 = 0.01;
    const DIAMETER_TOLERANCE: f64 = 0.01;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: circle count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    for (index, (item, circle)) in items.iter().zip(actual).enumerate() {
        check_close(
            &mut errors,
            format!("stage {stage:?} circle {index} x"),
            item.x,
            circle.x,
            POSITION_TOLERANCE,
        );
        check_close(
            &mut errors,
            format!("stage {stage:?} circle {index} y"),
            item.y,
            circle.y,
            POSITION_TOLERANCE,
        );
        check_close(
            &mut errors,
            format!("stage {stage:?} circle {index} diameter"),
            item.diameter,
            circle.diameter,
            DIAMETER_TOLERANCE,
        );
    }
    errors
}

fn compare_rotated_rects(
    stage: &str,
    items: &[ExpectedRect],
    actual: &[DetectedRotatedRect],
) -> Vec<String> {
    const CENTER_TOLERANCE: f64 = 0.01;
    const SIZE_TOLERANCE: f64 = 0.01;
    const ANGLE_TOLERANCE: f64 = 0.01;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: rotated rect count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    let mut matched = vec![false; actual.len()];
    for (index, expected_rect) in items.iter().enumerate() {
        // Contour order differs between the OpenCV and Rust contour
        // implementations, so match each expected rectangle to the nearest
        // unmatched Rust rectangle by center.
        let Some(actual_index) = nearest_unmatched(
            expected_rect.x,
            expected_rect.y,
            actual,
            &mut matched,
            |rect| (rect.x, rect.y),
        ) else {
            errors.push(format!(
                "stage {stage:?} rect {index}: no unmatched Rust rectangle"
            ));
            continue;
        };
        matched[actual_index] = true;
        let rect = &actual[actual_index];
        if (expected_rect.x - rect.x)
            .abs()
            .max((expected_rect.y - rect.y).abs())
            > CENTER_TOLERANCE
        {
            errors.push(format!(
                "stage {stage:?} rect {index} center differs: Java ({}, {}), Rust ({}, {})",
                expected_rect.x, expected_rect.y, rect.x, rect.y
            ));
        }
        let expected_major = expected_rect.width.max(expected_rect.height);
        let expected_minor = expected_rect.width.min(expected_rect.height);
        let actual_major = rect.width.max(rect.height);
        let actual_minor = rect.width.min(rect.height);
        if (expected_major - actual_major).abs() > SIZE_TOLERANCE
            || (expected_minor - actual_minor).abs() > SIZE_TOLERANCE
        {
            errors.push(format!(
                "stage {stage:?} rect {index} size differs: Java {}x{} ({}x{}), Rust {}x{} ({}x{})",
                expected_rect.width,
                expected_rect.height,
                expected_major,
                expected_minor,
                rect.width,
                rect.height,
                actual_major,
                actual_minor
            ));
        }
        if (expected_major - expected_minor).abs() > 1e-6
            && (actual_major - actual_minor).abs() > 1e-6
        {
            let expected_direction = major_axis_direction(
                expected_rect.width,
                expected_rect.height,
                expected_rect.angle,
            );
            let actual_direction = major_axis_direction(rect.width, rect.height, rect.angle);
            let angle_diff = angle_difference_180(expected_direction, actual_direction);
            if angle_diff > ANGLE_TOLERANCE {
                errors.push(format!(
                    "stage {stage:?} rect {index} major axis angle differs: Java {} \
                     (w={}, h={}, angle={}), Rust {} (w={}, h={}, angle={}), diff={angle_diff}",
                    expected_direction.rem_euclid(180.0),
                    expected_rect.width,
                    expected_rect.height,
                    expected_rect.angle,
                    actual_direction.rem_euclid(180.0),
                    rect.width,
                    rect.height,
                    rect.angle
                ));
            }
        }
    }
    errors
}

fn compare_points(
    stage: &str,
    items: &[ExpectedPoint],
    actual: &[openpnp::vision::pipeline_exec::ImagePoint],
) -> Vec<String> {
    const COORDINATE_TOLERANCE: f64 = 0.01;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: point count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    let mut matched = vec![false; actual.len()];
    for (index, item) in items.iter().enumerate() {
        let Some(actual_index) = nearest_unmatched(item.x, item.y, actual, &mut matched, |point| {
            (point.x, point.y)
        }) else {
            errors.push(format!(
                "stage {stage:?} point {index}: no unmatched Rust point"
            ));
            continue;
        };
        matched[actual_index] = true;
        let point = &actual[actual_index];
        check_close(
            &mut errors,
            format!("stage {stage:?} point {index} x"),
            item.x,
            point.x,
            COORDINATE_TOLERANCE,
        );
        check_close(
            &mut errors,
            format!("stage {stage:?} point {index} y"),
            item.y,
            point.y,
            COORDINATE_TOLERANCE,
        );
    }
    errors
}

fn line_endpoint_distance(expected: &ExpectedLine, actual: &DetectedLine, swapped: bool) -> f64 {
    let (actual_x1, actual_y1, actual_x2, actual_y2) = if swapped {
        (actual.x2, actual.y2, actual.x1, actual.y1)
    } else {
        (actual.x1, actual.y1, actual.x2, actual.y2)
    };
    (expected.x1 - actual_x1)
        .abs()
        .max((expected.y1 - actual_y1).abs())
        .max((expected.x2 - actual_x2).abs())
        .max((expected.y2 - actual_y2).abs())
}

fn compare_lines(
    stage: &str,
    items: &[ExpectedLine],
    actual: &[openpnp::vision::pipeline_exec::DetectedLine],
) -> Vec<String> {
    const ENDPOINT_TOLERANCE: f64 = 0.01;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: line count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    let mut matched = vec![false; actual.len()];
    for (index, item) in items.iter().enumerate() {
        // Lines are unoriented: each expected segment may match an unmatched
        // Rust segment with either endpoint order, but matching is one-to-one.
        let mut best: Option<(usize, bool, f64)> = None;
        for (actual_index, candidate) in actual.iter().enumerate() {
            if matched[actual_index] {
                continue;
            }
            for swapped in [false, true] {
                let distance = line_endpoint_distance(item, candidate, swapped);
                if best.is_none_or(|(_, _, best_distance)| distance < best_distance) {
                    best = Some((actual_index, swapped, distance));
                }
            }
        }
        let Some((actual_index, swapped, _)) = best else {
            errors.push(format!(
                "stage {stage:?} line {index}: no unmatched Rust line"
            ));
            continue;
        };
        matched[actual_index] = true;
        let line = &actual[actual_index];
        let (actual_x1, actual_y1, actual_x2, actual_y2) = if swapped {
            (line.x2, line.y2, line.x1, line.y1)
        } else {
            (line.x1, line.y1, line.x2, line.y2)
        };
        for (name, expected, found) in [
            ("x1", item.x1, actual_x1),
            ("y1", item.y1, actual_y1),
            ("x2", item.x2, actual_x2),
            ("y2", item.y2, actual_y2),
        ] {
            check_close(
                &mut errors,
                format!("stage {stage:?} line {index} {name}"),
                expected,
                found,
                ENDPOINT_TOLERANCE,
            );
        }
    }
    errors
}

fn compare_key_points(
    stage: &str,
    items: &[ExpectedKeyPoint],
    actual: &[DetectedKeyPoint],
) -> Vec<String> {
    const COORDINATE_TOLERANCE: f64 = 0.01;
    const ANGLE_TOLERANCE: f64 = 0.01;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: key point count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    let mut matched = vec![false; actual.len()];
    for (index, item) in items.iter().enumerate() {
        let Some(actual_index) = nearest_unmatched(item.x, item.y, actual, &mut matched, |point| {
            (point.x, point.y)
        }) else {
            errors.push(format!(
                "stage {stage:?} key point {index}: no unmatched Rust key point"
            ));
            continue;
        };
        matched[actual_index] = true;
        let point = &actual[actual_index];
        for (name, expected, actual, tolerance) in [
            ("x", item.x, point.x, COORDINATE_TOLERANCE),
            ("y", item.y, point.y, COORDINATE_TOLERANCE),
            ("size", item.size, point.size, COORDINATE_TOLERANCE),
            (
                "response",
                item.response,
                point.response,
                COORDINATE_TOLERANCE,
            ),
        ] {
            check_close(
                &mut errors,
                format!("stage {stage:?} key point {index} {name}"),
                expected,
                actual,
                tolerance,
            );
        }
        // Java ConvertModelToKeyPoints copies RotatedRect.angle directly into
        // KeyPoint.angle. Compare the raw angle modulo one full turn only.
        if angle_difference_360(item.angle, point.angle) > ANGLE_TOLERANCE {
            errors.push(format!(
                "stage {stage:?} key point {index} angle: Java {}, Rust {}",
                item.angle, point.angle
            ));
        }
        if i64::from(point.octave) != i64::from(item.octave)
            || i64::from(point.class_id) != i64::from(item.class_id)
        {
            errors.push(format!(
                "stage {stage:?} key point {index} octave/class_id: Java {}/{}, Rust {}/{}",
                item.octave, item.class_id, point.octave, point.class_id
            ));
        }
    }
    errors
}

fn compare_template_matches(
    stage: &str,
    items: &[ExpectedTemplateMatch],
    actual: &[openpnp::vision::template_stages::TemplateMatch],
) -> Vec<String> {
    const POSITION_TOLERANCE: f64 = 0.01;
    const SCORE_TOLERANCE: f64 = 1e-4;
    let mut errors = Vec::new();
    if items.len() != actual.len() {
        errors.push(format!(
            "stage {stage:?}: template match count differs: Java {}, Rust {} ({actual:?})",
            items.len(),
            actual.len()
        ));
        return errors;
    }
    for (index, (item, found)) in items.iter().zip(actual).enumerate() {
        for (name, expected, actual) in [
            ("x", item.x, f64::from(found.x)),
            ("y", item.y, f64::from(found.y)),
            ("width", item.width, f64::from(found.width)),
            ("height", item.height, f64::from(found.height)),
            ("score", item.score, found.score),
        ] {
            let tolerance = if name == "score" {
                SCORE_TOLERANCE
            } else {
                POSITION_TOLERANCE
            };
            check_close(
                &mut errors,
                format!("stage {stage:?} template match {index} {name}"),
                expected,
                actual,
                tolerance,
            );
        }
    }
    errors
}

fn compare_ocr(
    stage: &str,
    expected_text: &str,
    expected_chars: u64,
    expected_score: f64,
    actual: &openpnp::vision::ocr::OcrModel,
) -> Vec<String> {
    // Observed Java/Rust delta is 0.0906 (3.15 vs 3.0594), caused by AWT vs
    // Rust font rasterization. Keep the bound close to the observed difference.
    const SCORE_TOLERANCE: f64 = 0.1;
    let mut errors = Vec::new();
    if expected_text != actual.text {
        errors.push(format!(
            "stage {stage:?} OCR text: Java {expected_text:?}, Rust {:?}",
            actual.text
        ));
    }
    if expected_chars != actual.num_chars as u64 {
        errors.push(format!(
            "stage {stage:?} OCR num_chars: Java {expected_chars}, Rust {}",
            actual.num_chars
        ));
    }
    check_close(
        &mut errors,
        format!("stage {stage:?} OCR overall_score"),
        expected_score,
        actual.overall_score,
        SCORE_TOLERANCE,
    );
    errors
}
