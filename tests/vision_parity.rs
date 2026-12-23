//! Parity checks against reference fixtures generated with the original
//! Java/OpenCV pipeline stages.
//!
//! `tests/fixtures/vision-parity/cases.json` stores the saved pipeline XML,
//! input PNGs, Java/OpenCV expected PNGs and expected stage result models.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use image::{RgbImage, image_dimensions};
use openpnp::model::CvPipeline;
use openpnp::vision::pipeline_exec::{
    DetectedKeyPoint, DetectedLine, DetectedRotatedRect, PipelineContext, PipelineStageResult,
    execute_pipeline_with_context,
};
use serde::Deserialize;

const EXPECTED_CASE_COUNT: usize = 92;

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
    result_tolerance: ResultTolerance,
    #[serde(default)]
    results: BTreeMap<String, ExpectedResult>,
    #[serde(default)]
    units_per_pixel_mm: Option<[f64; 2]>,
    #[serde(default)]
    seed_files: BTreeMap<String, String>,
    #[serde(default)]
    context: Option<CaseContext>,
    #[serde(default)]
    output_files: Vec<ExpectedOutputFile>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CaseContext {
    configuration_directory: Option<String>,
    part_id: Option<String>,
    package_id: Option<String>,
    debug_directory: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedOutputFile {
    path: String,
    expected_image: String,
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

impl ImageTolerance {
    /// `max_channel_diff` is a standalone tolerance only when no pixels above
    /// the threshold are allowed. Otherwise it is only the classification
    /// threshold for the mismatched-pixel budget.
    fn channel_diff_is_standalone(&self) -> bool {
        self.max_mismatched_pixels == 0
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ResultTolerance {
    /// Maximum absolute difference for circle centers, point coordinates,
    /// line endpoints, key point coordinates/size/response, and template
    /// match positions/sizes.
    coordinate: f64,
    /// Maximum absolute difference for circle diameters.
    diameter: f64,
    /// Maximum absolute difference for rotated rectangle centers.
    center: f64,
    /// Maximum absolute difference for rotated rectangle width/height; also
    /// the threshold below which rectangle axes are treated as square.
    size: f64,
    /// Maximum absolute difference for rotated rectangle major-axis angles
    /// and key point angles.
    angle: f64,
    /// Maximum absolute difference for template match scores.
    template_score: f64,
    /// Maximum absolute difference for OCR overall scores.
    ocr_score: f64,
    /// Maximum absolute difference for numeric result values.
    number: f64,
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
        x >= self.x && x - self.x < self.width && y >= self.y && y - self.y < self.height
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

#[derive(Clone, Debug, PartialEq)]
struct DeviationMeasurement {
    scope: String,
    field: &'static str,
    measured: f64,
    tolerance: f64,
}

#[derive(Default)]
struct DeviationGuard {
    measurements: Vec<DeviationMeasurement>,
}

impl DeviationGuard {
    fn record(&mut self, scope: &str, field: &'static str, measured: f64, tolerance: f64) {
        self.measurements.push(DeviationMeasurement {
            scope: scope.to_owned(),
            field,
            measured,
            tolerance,
        });
    }

    fn record_if_tracked(
        &mut self,
        scope: &str,
        field: &'static str,
        measured: f64,
        tolerance: f64,
    ) {
        if tolerance != 0.0 || exceeds_tolerance(measured, tolerance) {
            self.record(scope, field, measured, tolerance);
        }
    }

    fn extend_prefixed(&mut self, prefix: &str, other: DeviationGuard) {
        for mut measurement in other.measurements {
            measurement.scope = format!("{prefix} {}", measurement.scope);
            self.measurements.push(measurement);
        }
    }

    fn report_lines(&self) -> Vec<String> {
        self.measurements
            .iter()
            .map(|measurement| {
                format!(
                    "{}: {} measured={} tolerance={}",
                    measurement.scope,
                    measurement.field,
                    measurement.measured,
                    measurement.tolerance
                )
            })
            .collect()
    }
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
    let mut deviations = DeviationGuard::default();
    for case in &manifest.cases {
        if let Err(errors) = run_case(&fixtures, case, &mut deviations) {
            for error in errors {
                failures.push(format!("[{}] {error}", case.name));
            }
        }
    }
    let report = deviations.report_lines();
    if report.is_empty() {
        eprintln!("Measured tolerance deviations: none");
    } else {
        eprintln!("Measured tolerance deviations:");
        for line in report {
            eprintln!("{line}");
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
        if let Some([x, y]) = case.units_per_pixel_mm {
            if !x.is_finite() || !y.is_finite() || x <= 0.0 || y <= 0.0 {
                errors.push(format!(
                    "[{}] units_per_pixel_mm must contain positive finite values",
                    case.name
                ));
            }
        }
        if validate_relative_path(&case.name, "input", &case.input, &mut errors)
            && !fixtures.join(&case.input).is_file()
        {
            errors.push(format!(
                "[{}] input file does not exist: {}",
                case.name, case.input
            ));
        }
        match &case.expected_image {
            Some(expected_image) => {
                if validate_relative_path(&case.name, "expected_image", expected_image, &mut errors)
                {
                    let expected_path = fixtures.join(expected_image);
                    match image_dimensions(&expected_path) {
                        Ok((width, height)) => {
                            let default_tolerance = ImageTolerance::default();
                            let tolerance =
                                case.image_tolerance.as_ref().unwrap_or(&default_tolerance);
                            validate_tolerance(&case.name, tolerance, width, height, &mut errors);
                        }
                        Err(error) => errors.push(format!(
                            "[{}] cannot read expected image {expected_image}: {error}",
                            case.name
                        )),
                    }
                }
            }
            None if case.image_tolerance.is_some() => errors.push(format!(
                "[{}] image_tolerance requires expected_image",
                case.name
            )),
            None => {}
        }
        validate_case_temp_fields(fixtures, case, &mut errors);
        validate_result_tolerance(case, &mut errors);
    }
    errors
}

fn validate_result_tolerance(case: &Case, errors: &mut Vec<String>) {
    let tolerance = &case.result_tolerance;
    let metrics = [
        ("coordinate", tolerance.coordinate),
        ("diameter", tolerance.diameter),
        ("center", tolerance.center),
        ("size", tolerance.size),
        ("angle", tolerance.angle),
        ("template_score", tolerance.template_score),
        ("ocr_score", tolerance.ocr_score),
        ("number", tolerance.number),
    ];
    let mut has_positive = false;
    for (field, value) in metrics {
        if !value.is_finite() || value < 0.0 {
            errors.push(format!(
                "[{}] result_tolerance.{field} must be finite and non-negative",
                case.name
            ));
        } else if value > 0.0 {
            has_positive = true;
        }
    }
    let reason = tolerance.reason.as_deref().map(str::trim);
    if reason.is_some_and(str::is_empty) {
        errors.push(format!(
            "[{}] result_tolerance.reason must not be empty when present",
            case.name
        ));
    }
    if has_positive && reason.is_none_or(str::is_empty) {
        errors.push(format!(
            "[{}] non-zero result_tolerance must include a documented reason",
            case.name
        ));
    }
    if tolerance.reason.is_some() && case.results.is_empty() {
        errors.push(format!("[{}] result_tolerance requires results", case.name));
    }

    struct Applicability {
        field: &'static str,
        value: f64,
        applies_to: fn(&ExpectedResult) -> bool,
        required: &'static str,
    }
    let applicability = [
        Applicability {
            field: "coordinate",
            value: tolerance.coordinate,
            applies_to: |result| {
                matches!(
                    result,
                    ExpectedResult::Circles { .. }
                        | ExpectedResult::KeyPoints { .. }
                        | ExpectedResult::TemplateMatches { .. }
                        | ExpectedResult::Points { .. }
                        | ExpectedResult::Lines { .. }
                )
            },
            required: "a circles, key_points, template_matches, points, or lines result",
        },
        Applicability {
            field: "diameter",
            value: tolerance.diameter,
            applies_to: |result| matches!(result, ExpectedResult::Circles { .. }),
            required: "a circles result",
        },
        Applicability {
            field: "center",
            value: tolerance.center,
            applies_to: |result| {
                matches!(
                    result,
                    ExpectedResult::RotatedRects { .. } | ExpectedResult::RotatedRect { .. }
                )
            },
            required: "a rotated_rect or rotated_rects result",
        },
        Applicability {
            field: "size",
            value: tolerance.size,
            applies_to: |result| {
                matches!(
                    result,
                    ExpectedResult::RotatedRects { .. } | ExpectedResult::RotatedRect { .. }
                )
            },
            required: "a rotated_rect or rotated_rects result",
        },
        Applicability {
            field: "angle",
            value: tolerance.angle,
            applies_to: |result| {
                matches!(
                    result,
                    ExpectedResult::RotatedRects { .. }
                        | ExpectedResult::RotatedRect { .. }
                        | ExpectedResult::KeyPoints { .. }
                )
            },
            required: "a rotated_rect, rotated_rects, or key_points result",
        },
        Applicability {
            field: "template_score",
            value: tolerance.template_score,
            applies_to: |result| matches!(result, ExpectedResult::TemplateMatches { .. }),
            required: "a template_matches result",
        },
        Applicability {
            field: "ocr_score",
            value: tolerance.ocr_score,
            applies_to: |result| matches!(result, ExpectedResult::Ocr { .. }),
            required: "an ocr result",
        },
        Applicability {
            field: "number",
            value: tolerance.number,
            applies_to: |result| matches!(result, ExpectedResult::Number { .. }),
            required: "a number result",
        },
    ];
    for rule in applicability {
        if rule.value > 0.0 && !case.results.values().any(rule.applies_to) {
            errors.push(format!(
                "[{}] result_tolerance.{} requires {}",
                case.name, rule.field, rule.required
            ));
        }
    }

    let has_rotated_rects = case.results.values().any(|result| {
        matches!(
            result,
            ExpectedResult::RotatedRects { .. } | ExpectedResult::RotatedRect { .. }
        )
    });
    let has_key_points = case
        .results
        .values()
        .any(|result| matches!(result, ExpectedResult::KeyPoints { .. }));
    let has_non_square_rotated_rect = case.results.values().any(|result| {
        let items = match result {
            ExpectedResult::RotatedRect { item } => std::slice::from_ref(item),
            ExpectedResult::RotatedRects { items } => items.as_slice(),
            _ => return false,
        };
        items.iter().any(|rect| {
            difference_exceeds(
                rect.width.max(rect.height),
                rect.width.min(rect.height),
                tolerance.size,
            )
        })
    });
    if tolerance.angle.is_finite() && tolerance.angle > 0.0 {
        if has_rotated_rects && tolerance.angle >= 90.0 {
            errors.push(format!(
                "[{}] result_tolerance.angle must be below 90 for rotated rect results",
                case.name
            ));
        }
        if has_key_points && tolerance.angle >= 180.0 {
            errors.push(format!(
                "[{}] result_tolerance.angle must be below 180 for key_points results",
                case.name
            ));
        }
        if has_rotated_rects && !has_key_points && !has_non_square_rotated_rect {
            errors.push(format!(
                "[{}] result_tolerance.angle requires a non-square rotated rect when no key_points result is present",
                case.name
            ));
        }
    }
}

fn validate_case_temp_fields(fixtures: &Path, case: &Case, errors: &mut Vec<String>) {
    for (destination, source) in &case.seed_files {
        validate_relative_path(
            &case.name,
            &format!("seed_files destination {destination:?}"),
            destination,
            errors,
        );
        if validate_relative_path(
            &case.name,
            &format!("seed_files source for {destination:?}"),
            source,
            errors,
        ) && !fixtures.join(source).is_file()
        {
            errors.push(format!(
                "[{}] seed source file does not exist: {}",
                case.name, source
            ));
        }
    }
    if let Some(context) = &case.context {
        if let Some(directory) = &context.configuration_directory {
            validate_relative_path(
                &case.name,
                "context.configuration_directory",
                directory,
                errors,
            );
        }
        if let Some(directory) = &context.debug_directory {
            validate_relative_path(&case.name, "context.debug_directory", directory, errors);
        }
    }
    for (index, output) in case.output_files.iter().enumerate() {
        validate_output_pattern(&case.name, index, &output.path, errors);
        let field = format!("output_files[{index}].expected_image");
        if validate_relative_path(&case.name, &field, &output.expected_image, errors) {
            let expected_path = fixtures.join(&output.expected_image);
            if let Err(error) = image_dimensions(&expected_path) {
                errors.push(format!(
                    "[{}] cannot read output expected image {}: {error}",
                    case.name, output.expected_image
                ));
            }
        }
    }
}

fn validate_relative_path(
    case_name: &str,
    field: &str,
    value: &str,
    errors: &mut Vec<String>,
) -> bool {
    if value.trim().is_empty() {
        errors.push(format!("[{case_name}] {field} must not be empty"));
        return false;
    }
    let path = Path::new(value);
    if path.is_absolute() {
        errors.push(format!(
            "[{case_name}] {field} must be a relative path: {value:?}"
        ));
        return false;
    }
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        errors.push(format!(
            "[{case_name}] {field} must not contain '.', '..', roots or prefixes: {value:?}"
        ));
        return false;
    }
    true
}

fn validate_output_pattern(case_name: &str, index: usize, pattern: &str, errors: &mut Vec<String>) {
    let field = format!("output_files[{index}].path");
    if !validate_relative_path(case_name, &field, pattern, errors) {
        return;
    }
    let wildcard_count = pattern.matches('*').count();
    if wildcard_count > 1 {
        errors.push(format!(
            "[{case_name}] {field} must contain at most one '*': {pattern:?}"
        ));
        return;
    }
    if wildcard_count == 0 {
        return;
    }
    let wildcard_in_file_name = Path::new(pattern)
        .file_name()
        .is_some_and(|name| name.to_string_lossy().contains('*'));
    if !wildcard_in_file_name {
        errors.push(format!(
            "[{case_name}] {field} wildcard must be in the final filename component: {pattern:?}"
        ));
    }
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

fn run_case(
    fixtures: &Path,
    case: &Case,
    deviations: &mut DeviationGuard,
) -> Result<(), Vec<String>> {
    let needs_temp = case.pipeline.contains("__TEMP__")
        || !case.seed_files.is_empty()
        || case.context.is_some()
        || !case.output_files.is_empty();
    let temp_dir = if needs_temp {
        Some(
            tempfile::tempdir()
                .map_err(|error| vec![format!("cannot create temp directory: {error}")])?,
        )
    } else {
        None
    };
    let temp_root = temp_dir.as_ref().map(|directory| directory.path());

    if let Some(root) = temp_root.filter(|_| !case.seed_files.is_empty()) {
        for (destination, source) in &case.seed_files {
            let source_path = fixtures.join(source);
            let destination_path = root.join(destination);
            if let Some(parent) = destination_path.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    vec![format!(
                        "cannot create seed directory {}: {error}",
                        parent.display()
                    )]
                })?;
            }
            fs::copy(&source_path, &destination_path).map_err(|error| {
                vec![format!(
                    "cannot copy seed file {} to {}: {error}",
                    source_path.display(),
                    destination_path.display()
                )]
            })?;
        }
    }

    let input_path = fixtures.join(&case.input);
    let input = image::open(&input_path)
        .map_err(|error| vec![format!("cannot read input image: {error}")])?
        .to_rgb8();
    let mut pipeline_xml = case
        .pipeline
        .replace("__FIXTURES__", &forward_slash(fixtures))
        .replace("__INPUT__", &forward_slash(&input_path));
    if let Some(root) = temp_root {
        pipeline_xml = pipeline_xml.replace("__TEMP__", &forward_slash(root));
    }
    let pipeline = CvPipeline::from_xml_str(&pipeline_xml)
        .map_err(|error| vec![format!("pipeline XML: {error:#}")])?;
    let context = PipelineContext {
        configuration_directory: case
            .context
            .as_ref()
            .and_then(|context| context.configuration_directory.as_deref())
            .and_then(|path| temp_root.map(|root| root.join(path))),
        part_id: case
            .context
            .as_ref()
            .and_then(|context| context.part_id.clone()),
        package_id: case
            .context
            .as_ref()
            .and_then(|context| context.package_id.clone()),
        debug_directory: case
            .context
            .as_ref()
            .and_then(|context| context.debug_directory.as_deref())
            .and_then(|path| temp_root.map(|root| root.join(path))),
        units_per_pixel_mm: case.units_per_pixel_mm,
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, input, &context)
        .map_err(|error| vec![format!("pipeline execution: {error:#}")])?;

    let mut errors = Vec::new();
    let mut case_deviations = DeviationGuard::default();
    if let Some(expected_image) = &case.expected_image {
        let expected_path = fixtures.join(expected_image);
        let default_tolerance = ImageTolerance::default();
        let tolerance = case.image_tolerance.as_ref().unwrap_or(&default_tolerance);
        if let Err(error) = compare_image(
            &expected_path,
            &output.image,
            tolerance,
            &mut case_deviations,
        ) {
            errors.push(error);
        }
    }
    for (stage, expected) in &case.results {
        match output.result(stage.as_str()) {
            Some(actual) => errors.extend(compare_result(
                stage,
                expected,
                actual,
                &case.result_tolerance,
                &mut case_deviations,
            )),
            None => errors.push(format!(
                "stage {stage:?}: missing Rust result (completed stages: {:?})",
                output.completed_stages
            )),
        }
    }
    for expected_output in &case.output_files {
        let Some(root) = temp_root else {
            errors.push(format!(
                "output file {:?}: no temporary directory was created",
                expected_output.path
            ));
            continue;
        };
        match resolve_output_file(root, &expected_output.path) {
            Ok(actual_path) => match image::open(&actual_path) {
                Ok(actual_image) => {
                    let actual = actual_image.to_rgb8();
                    let expected_path = fixtures.join(&expected_output.expected_image);
                    let tolerance = ImageTolerance::default();
                    if let Err(error) =
                        compare_image(&expected_path, &actual, &tolerance, &mut case_deviations)
                    {
                        errors.push(format!("output file {:?}: {error}", expected_output.path));
                    }
                }
                Err(error) => errors.push(format!(
                    "cannot read output image {}: {error}",
                    actual_path.display()
                )),
            },
            Err(error) => errors.push(format!("output file {:?}: {error}", expected_output.path)),
        }
    }
    errors.extend(missing_measurement_errors(case, &case_deviations));
    deviations.extend_prefixed(&case.name, case_deviations);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn missing_measurement_errors(case: &Case, deviations: &DeviationGuard) -> Vec<String> {
    let mut errors = Vec::new();
    let has_measurement = |field: &str| {
        deviations
            .measurements
            .iter()
            .any(|measurement| measurement.field == field)
    };
    for (field, tolerance) in [
        ("coordinate", case.result_tolerance.coordinate),
        ("diameter", case.result_tolerance.diameter),
        ("center", case.result_tolerance.center),
        ("size", case.result_tolerance.size),
        ("angle", case.result_tolerance.angle),
        ("template_score", case.result_tolerance.template_score),
        ("ocr_score", case.result_tolerance.ocr_score),
        ("number", case.result_tolerance.number),
    ] {
        if tolerance > 0.0 && !has_measurement(field) {
            errors.push(format!(
                "result_tolerance.{field} produced no measured comparison"
            ));
        }
    }
    if let Some(tolerance) = &case.image_tolerance {
        if tolerance.max_channel_diff > 0
            && tolerance.channel_diff_is_standalone()
            && !has_measurement("largest_channel_diff")
        {
            errors.push(
                "image_tolerance budget largest_channel_diff produced no measured comparison"
                    .to_owned(),
            );
        }
        for (field, tolerance) in [
            ("mismatched_pixels", tolerance.max_mismatched_pixels as f64),
            (
                "total_channel_diff",
                tolerance.max_total_channel_diff as f64,
            ),
        ] {
            if tolerance > 0.0 && !has_measurement(field) {
                errors.push(format!(
                    "image_tolerance budget {field} produced no measured comparison"
                ));
            }
        }
    }
    errors
}

fn resolve_output_file(temp_root: &Path, pattern: &str) -> Result<PathBuf, String> {
    if !pattern.contains('*') {
        let path = temp_root.join(pattern);
        if !path.is_file() {
            return Err(format!(
                "expected output file does not exist: {}",
                path.display()
            ));
        }
        return Ok(path);
    }
    let relative = Path::new(pattern);
    let file_name = relative
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid output pattern: {pattern:?}"))?;
    let (prefix, suffix) = file_name
        .split_once('*')
        .ok_or_else(|| format!("invalid output pattern: {pattern:?}"))?;
    let parent = relative
        .parent()
        .map(|parent| temp_root.join(parent))
        .unwrap_or_else(|| temp_root.to_path_buf());
    let entries = fs::read_dir(&parent)
        .map_err(|error| format!("cannot read output directory {}: {error}", parent.display()))?;
    let mut matches = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            format!("cannot read output directory {}: {error}", parent.display())
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let entry_name = entry.file_name();
        let Some(name) = entry_name.to_str() else {
            continue;
        };
        if name.len() >= prefix.len() + suffix.len()
            && name.starts_with(prefix)
            && name.ends_with(suffix)
        {
            matches.push(path);
        }
    }
    matches.sort();
    match matches.len() {
        0 => Err(format!(
            "no output file matches {pattern:?} in {}",
            parent.display()
        )),
        1 => Ok(matches.remove(0)),
        count => {
            let names = matches
                .iter()
                .filter_map(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "expected exactly one output file matching {pattern:?}, found {count}: {names}"
            ))
        }
    }
}

fn extend_bbox(bbox: Option<(u32, u32, u32, u32)>, x: u32, y: u32) -> Option<(u32, u32, u32, u32)> {
    Some(match bbox {
        Some((min_x, min_y, max_x, max_y)) => {
            (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
        }
        None => (x, y, x, y),
    })
}

fn compare_image(
    expected_path: &Path,
    actual: &RgbImage,
    tolerance: &ImageTolerance,
    deviations: &mut DeviationGuard,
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
    let mut mismatch_examples = Vec::new();
    let mut diff_bbox: Option<(u32, u32, u32, u32)> = None;
    let mut diff_examples = Vec::new();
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
        if pixel_diff > 0 {
            diff_bbox = extend_bbox(diff_bbox, x, y);
            let exceeds_channel = pixel_diff > tolerance.max_channel_diff;
            if exceeds_channel {
                mismatched += 1;
                mismatch_bbox = extend_bbox(mismatch_bbox, x, y);
            }
            if diff_examples.len() < 5 || (exceeds_channel && mismatch_examples.len() < 5) {
                let example = format!(
                    "({x},{y}) java={:?} rust={:?} diff={pixel_diff}",
                    expected_pixel.0, actual_pixel.0
                );
                if diff_examples.len() < 5 {
                    diff_examples.push(example.clone());
                }
                if exceeds_channel && mismatch_examples.len() < 5 {
                    mismatch_examples.push(example);
                }
            }
        }
    }
    // `max_channel_diff` is a standalone tolerance only when no mismatched
    // pixels are allowed. With a mismatch budget it is just the per-pixel
    // classification threshold, and a passing case can exceed it.
    if tolerance.channel_diff_is_standalone() {
        deviations.record_if_tracked(
            "image",
            "largest_channel_diff",
            f64::from(largest_diff),
            f64::from(tolerance.max_channel_diff),
        );
    }
    deviations.record_if_tracked(
        "image",
        "mismatched_pixels",
        mismatched as f64,
        tolerance.max_mismatched_pixels as f64,
    );
    deviations.record_if_tracked(
        "image",
        "total_channel_diff",
        total_diff as f64,
        tolerance.max_total_channel_diff as f64,
    );
    let mismatch_exceeded =
        exceeds_tolerance(mismatched as f64, tolerance.max_mismatched_pixels as f64);
    let mut problems = Vec::new();
    if mismatch_exceeded {
        problems.push(format!(
            "{mismatched} pixel(s) above channel threshold {} exceed mismatch budget {} (measured mismatched pixels {mismatched}, largest channel diff {largest_diff})",
            tolerance.max_channel_diff, tolerance.max_mismatched_pixels
        ));
    }
    if exceeds_tolerance(total_diff as f64, tolerance.max_total_channel_diff as f64) {
        problems.push(format!(
            "total channel difference {total_diff} exceeds budget {} (measured {total_diff}, tolerance {})",
            tolerance.max_total_channel_diff, tolerance.max_total_channel_diff
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        let (bbox_label, bbox, examples) = if mismatch_exceeded {
            ("mismatch bbox", mismatch_bbox, mismatch_examples)
        } else {
            ("nonzero diff bbox", diff_bbox, diff_examples)
        };
        let bbox = bbox.map_or_else(
            || "none".to_owned(),
            |(min_x, min_y, max_x, max_y)| format!("({min_x},{min_y})..=({max_x},{max_y})"),
        );
        Err(format!(
            "image differs: {}; checked {checked_pixels} pixel(s), mismatched {mismatched}, \
             total diff {total_diff}, largest channel diff {largest_diff}, {bbox_label} {bbox}; \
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
    match expected {
        ExpectedResult::Circles { items } => match actual.circles() {
            Some(actual) => compare_circles(stage, items, actual, tolerance, deviations),
            None => vec![format!("stage {stage:?}: expected circles, got {actual:?}")],
        },
        ExpectedResult::RotatedRects { items } => match actual.rotated_rects() {
            Some(actual) => compare_rotated_rects(stage, items, actual, tolerance, deviations),
            None => vec![format!(
                "stage {stage:?}: expected rotated rects, got {actual:?}"
            )],
        },
        ExpectedResult::KeyPoints { items } => match actual.key_points() {
            Some(actual) => compare_key_points(stage, items, actual, tolerance, deviations),
            None => vec![format!(
                "stage {stage:?}: expected key points, got {actual:?}"
            )],
        },
        ExpectedResult::TemplateMatches { items } => match actual.template_matches() {
            Some(actual) => compare_template_matches(stage, items, actual, tolerance, deviations),
            None => vec![format!(
                "stage {stage:?}: expected template matches, got {actual:?}"
            )],
        },
        ExpectedResult::Ocr {
            text,
            num_chars,
            overall_score,
        } => match actual.ocr() {
            Some(actual) => compare_ocr(
                stage,
                text,
                *num_chars,
                *overall_score,
                actual,
                tolerance,
                deviations,
            ),
            None => vec![format!(
                "stage {stage:?}: expected OCR model, got {actual:?}"
            )],
        },
        ExpectedResult::RotatedRect { item } => match actual.rotated_rect() {
            Some(actual) => compare_rotated_rects(
                stage,
                std::slice::from_ref(item),
                std::slice::from_ref(actual),
                tolerance,
                deviations,
            ),
            None => vec![format!(
                "stage {stage:?}: expected rotated rect, got {actual:?}"
            )],
        },
        ExpectedResult::Points { items } => match actual.points() {
            Some(actual) => compare_points(stage, items, actual, tolerance, deviations),
            None => vec![format!("stage {stage:?}: expected points, got {actual:?}")],
        },
        ExpectedResult::Number { value } => match actual.number() {
            Some(actual) => {
                let mut errors = Vec::new();
                check_close(
                    deviations,
                    &mut errors,
                    "number",
                    format!("stage {stage:?} number"),
                    *value,
                    actual,
                    tolerance.number,
                );
                errors
            }
            None => vec![format!("stage {stage:?}: expected number, got {actual:?}")],
        },
        ExpectedResult::Lines { items } => match actual.lines() {
            Some(actual) => compare_lines(stage, items, actual, tolerance, deviations),
            None => vec![format!("stage {stage:?}: expected lines, got {actual:?}")],
        },
    }
}

fn exceeds_tolerance(difference: f64, tolerance: f64) -> bool {
    !difference.is_finite() || !tolerance.is_finite() || tolerance < 0.0 || difference > tolerance
}

fn difference_exceeds(expected: f64, actual: f64, tolerance: f64) -> bool {
    exceeds_tolerance((expected - actual).abs(), tolerance)
}

fn check_close(
    deviations: &mut DeviationGuard,
    errors: &mut Vec<String>,
    field: &'static str,
    label: String,
    expected: f64,
    actual: f64,
    tolerance: f64,
) {
    let measured = (expected - actual).abs();
    deviations.record_if_tracked(&label, field, measured, tolerance);
    if exceeds_tolerance(measured, tolerance) {
        errors.push(format!(
            "{label}: Java {expected}, Rust {actual}, measured deviation {measured}, tolerance {tolerance}"
        ));
    }
}

fn combined_deviation(first: f64, second: f64) -> f64 {
    if first.is_nan() || second.is_nan() {
        f64::NAN
    } else if !first.is_finite() || !second.is_finite() {
        f64::INFINITY
    } else {
        first.max(second)
    }
}

fn nearest_unmatched<T>(
    x: f64,
    y: f64,
    actual: &[T],
    matched: &mut [bool],
    position: impl Fn(&T) -> (f64, f64),
) -> Option<usize> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (actual_index, candidate) in actual.iter().enumerate() {
        if matched[actual_index] {
            continue;
        }
        let (candidate_x, candidate_y) = position(candidate);
        if !candidate_x.is_finite() || !candidate_y.is_finite() {
            continue;
        }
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
            deviations,
            &mut errors,
            "coordinate",
            format!("stage {stage:?} circle {index} x"),
            item.x,
            circle.x,
            tolerance.coordinate,
        );
        check_close(
            deviations,
            &mut errors,
            "coordinate",
            format!("stage {stage:?} circle {index} y"),
            item.y,
            circle.y,
            tolerance.coordinate,
        );
        check_close(
            deviations,
            &mut errors,
            "diameter",
            format!("stage {stage:?} circle {index} diameter"),
            item.diameter,
            circle.diameter,
            tolerance.diameter,
        );
    }
    errors
}

fn compare_rotated_rects(
    stage: &str,
    items: &[ExpectedRect],
    actual: &[DetectedRotatedRect],
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
        let scope = format!("stage {stage:?} rect {index}");
        let center_deviation = combined_deviation(
            (expected_rect.x - rect.x).abs(),
            (expected_rect.y - rect.y).abs(),
        );
        deviations.record_if_tracked(&scope, "center", center_deviation, tolerance.center);
        if exceeds_tolerance(center_deviation, tolerance.center) {
            errors.push(format!(
                "{scope} center differs: Java ({}, {}), Rust ({}, {}), measured deviation {center_deviation}, tolerance {}",
                expected_rect.x, expected_rect.y, rect.x, rect.y, tolerance.center
            ));
        }
        let sizes_finite = expected_rect.width.is_finite()
            && expected_rect.height.is_finite()
            && rect.width.is_finite()
            && rect.height.is_finite();
        let expected_major = expected_rect.width.max(expected_rect.height);
        let expected_minor = expected_rect.width.min(expected_rect.height);
        let actual_major = rect.width.max(rect.height);
        let actual_minor = rect.width.min(rect.height);
        let size_deviation = if sizes_finite {
            combined_deviation(
                (expected_major - actual_major).abs(),
                (expected_minor - actual_minor).abs(),
            )
        } else {
            f64::NAN
        };
        deviations.record_if_tracked(&scope, "size", size_deviation, tolerance.size);
        if exceeds_tolerance(size_deviation, tolerance.size) {
            errors.push(format!(
                "{scope} size differs: Java {}x{} ({}x{}), Rust {}x{} ({}x{}), measured deviation {size_deviation}, tolerance {}",
                expected_rect.width,
                expected_rect.height,
                expected_major,
                expected_minor,
                rect.width,
                rect.height,
                actual_major,
                actual_minor,
                tolerance.size
            ));
        }
        if sizes_finite
            && difference_exceeds(expected_major, expected_minor, tolerance.size)
            && difference_exceeds(actual_major, actual_minor, tolerance.size)
        {
            let expected_direction = major_axis_direction(
                expected_rect.width,
                expected_rect.height,
                expected_rect.angle,
            );
            let actual_direction = major_axis_direction(rect.width, rect.height, rect.angle);
            let angle_diff = angle_difference_180(expected_direction, actual_direction);
            deviations.record_if_tracked(&scope, "angle", angle_diff, tolerance.angle);
            if exceeds_tolerance(angle_diff, tolerance.angle) {
                errors.push(format!(
                    "{scope} major axis angle differs: Java {} (w={}, h={}, angle={}), Rust {} (w={}, h={}, angle={}), measured deviation {angle_diff}, tolerance {}",
                    expected_direction.rem_euclid(180.0),
                    expected_rect.width,
                    expected_rect.height,
                    expected_rect.angle,
                    actual_direction.rem_euclid(180.0),
                    rect.width,
                    rect.height,
                    rect.angle,
                    tolerance.angle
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
            deviations,
            &mut errors,
            "coordinate",
            format!("stage {stage:?} point {index} x"),
            item.x,
            point.x,
            tolerance.coordinate,
        );
        check_close(
            deviations,
            &mut errors,
            "coordinate",
            format!("stage {stage:?} point {index} y"),
            item.y,
            point.y,
            tolerance.coordinate,
        );
    }
    errors
}

fn line_is_finite(line: &DetectedLine) -> bool {
    [line.x1, line.y1, line.x2, line.y2]
        .into_iter()
        .all(f64::is_finite)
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
            if matched[actual_index] || !line_is_finite(candidate) {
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
                deviations,
                &mut errors,
                "coordinate",
                format!("stage {stage:?} line {index} {name}"),
                expected,
                found,
                tolerance.coordinate,
            );
        }
    }
    errors
}

fn compare_key_points(
    stage: &str,
    items: &[ExpectedKeyPoint],
    actual: &[DetectedKeyPoint],
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
        for (name, expected, actual) in [
            ("x", item.x, point.x),
            ("y", item.y, point.y),
            ("size", item.size, point.size),
            ("response", item.response, point.response),
        ] {
            check_close(
                deviations,
                &mut errors,
                "coordinate",
                format!("stage {stage:?} key point {index} {name}"),
                expected,
                actual,
                tolerance.coordinate,
            );
        }
        // Java ConvertModelToKeyPoints copies RotatedRect.angle directly into
        // KeyPoint.angle. Compare the raw angle modulo one full turn only.
        let angle_diff = angle_difference_360(item.angle, point.angle);
        let scope = format!("stage {stage:?} key point {index} angle");
        deviations.record_if_tracked(&scope, "angle", angle_diff, tolerance.angle);
        if exceeds_tolerance(angle_diff, tolerance.angle) {
            errors.push(format!(
                "{scope}: Java {}, Rust {}, measured deviation {angle_diff}, tolerance {}",
                item.angle, point.angle, tolerance.angle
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
            let (field, field_tolerance) = if name == "score" {
                ("template_score", tolerance.template_score)
            } else {
                ("coordinate", tolerance.coordinate)
            };
            check_close(
                deviations,
                &mut errors,
                field,
                format!("stage {stage:?} template match {index} {name}"),
                expected,
                actual,
                field_tolerance,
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
    tolerance: &ResultTolerance,
    deviations: &mut DeviationGuard,
) -> Vec<String> {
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
        deviations,
        &mut errors,
        "ocr_score",
        format!("stage {stage:?} OCR overall_score"),
        expected_score,
        actual.overall_score,
        tolerance.ocr_score,
    );
    errors
}

#[test]
fn result_tolerance_validation_rejects_unusable_budgets_and_misapplied_fields() {
    fn case_with_tolerance(tolerance: &str, results: &str) -> Case {
        serde_json::from_str(&format!(
            r#"{{"name":"test","description":"test","input":"input.png","pipeline":"<cv-pipeline/>","result_tolerance":{tolerance},"results":{results}}}"#
        ))
        .expect("parse synthetic case")
    }

    let rotated_rect = r#"{"stage":{"kind":"rotated_rect","item":{"x":1.0,"y":2.0,"width":3.0,"height":4.0,"angle":5.0}}}"#;
    let key_points = r#"{"stage":{"kind":"key_points","items":[{"x":0.0,"y":0.0,"size":1.0,"angle":0.0,"response":0.0,"octave":0,"class_id":0}]}}"#;
    let errors_for = |tolerance: &str, results: &str| {
        let mut errors = Vec::new();
        validate_result_tolerance(&case_with_tolerance(tolerance, results), &mut errors);
        errors
    };

    let missing_reason = errors_for(r#"{"center":0.001}"#, rotated_rect);
    assert!(
        missing_reason
            .iter()
            .any(|error| error.contains("documented reason")),
        "{missing_reason:?}"
    );
    let empty_reason = errors_for(r#"{"reason":"   "}"#, rotated_rect);
    assert!(
        empty_reason
            .iter()
            .any(|error| error.contains("reason must not be empty")),
        "{empty_reason:?}"
    );
    let rect_angle = errors_for(r#"{"angle":90.0,"reason":"test"}"#, rotated_rect);
    assert!(
        rect_angle.iter().any(|error| error.contains("below 90")),
        "{rect_angle:?}"
    );
    let key_point_angle = errors_for(r#"{"angle":180.0,"reason":"test"}"#, key_points);
    assert!(
        key_point_angle
            .iter()
            .any(|error| error.contains("below 180")),
        "{key_point_angle:?}"
    );
    let misapplied = errors_for(r#"{"coordinate":0.001,"reason":"test"}"#, rotated_rect);
    assert!(
        misapplied
            .iter()
            .any(|error| error.contains("requires a circles")),
        "{misapplied:?}"
    );
    let valid = errors_for(
        r#"{"center":0.00002,"size":0.00001,"angle":0.000003,"reason":"measured"}"#,
        rotated_rect,
    );
    assert!(valid.is_empty(), "{valid:?}");
    let square_rect = r#"{"stage":{"kind":"rotated_rect","item":{"x":1.0,"y":2.0,"width":3.0,"height":3.0,"angle":5.0}}}"#;
    let square_angle = errors_for(r#"{"angle":0.000003,"reason":"measured"}"#, square_rect);
    assert!(
        square_angle
            .iter()
            .any(|error| error.contains("non-square rotated rect")),
        "{square_angle:?}"
    );

    let mut non_finite =
        case_with_tolerance(r#"{"center":0.00002,"reason":"measured"}"#, rotated_rect);
    non_finite.result_tolerance.center = f64::NAN;
    let mut non_finite_errors = Vec::new();
    validate_result_tolerance(&non_finite, &mut non_finite_errors);
    assert!(
        non_finite_errors
            .iter()
            .any(|error| error.contains("finite and non-negative")),
        "{non_finite_errors:?}"
    );
}

#[test]
fn result_comparison_rejects_non_finite_or_negative_tolerance() {
    assert!(exceeds_tolerance(0.0, f64::NAN));
    assert!(exceeds_tolerance(0.0, f64::INFINITY));
    assert!(exceeds_tolerance(0.0, -1.0));
    assert!(!exceeds_tolerance(0.5, 0.5));
    assert!(!exceeds_tolerance(0.5, 1.0));
    assert!(difference_exceeds(f64::INFINITY, f64::INFINITY, 1.0));
    assert!(difference_exceeds(1.0, 1.0, f64::NAN));
    assert!(!difference_exceeds(1.0, 1.5, 0.5));
    assert!(difference_exceeds(1.0, 1.5, 0.49));
}

#[test]
fn deviation_guard_reports_measured_offset_and_tolerance() {
    let expected = ExpectedResult::Number { value: 1.0 };
    let tolerance = ResultTolerance {
        number: 0.5,
        ..ResultTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    let errors = compare_result(
        "number",
        &expected,
        &PipelineStageResult::Number(1.25),
        &tolerance,
        &mut guard,
    );
    assert!(errors.is_empty(), "{errors:?}");
    let report = guard.report_lines().join("\n");
    assert!(report.contains("measured=0.25"), "{report}");
    assert!(report.contains("tolerance=0.5"), "{report}");

    let tolerance = ResultTolerance {
        number: 0.25,
        ..ResultTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    let errors = compare_result(
        "number",
        &expected,
        &PipelineStageResult::Number(1.5),
        &tolerance,
        &mut guard,
    );
    let error = errors.join("\n");
    assert!(error.contains("measured deviation 0.5"), "{error}");
    assert!(error.contains("tolerance 0.25"), "{error}");
    assert!(!guard.report_lines().is_empty());
}

#[test]
fn deviation_guard_reports_same_field_with_each_tolerance() {
    let mut guard = DeviationGuard::default();
    guard.record("image", "total_channel_diff", 1.0, 0.0);
    guard.record("image", "total_channel_diff", 2.0, 5.0);
    let report = guard.report_lines();
    assert_eq!(report.len(), 2, "{report:?}");
    assert!(
        report[0].contains("image: total_channel_diff measured=1 tolerance=0"),
        "{report:?}"
    );
    assert!(
        report[1].contains("image: total_channel_diff measured=2 tolerance=5"),
        "{report:?}"
    );
}

#[test]
fn image_tolerance_validation_requires_channel_diff_only_when_standalone() {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let expected_path = directory.path().join("expected.png");
    let expected = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    expected.save(&expected_path).expect("save expected image");
    let mut actual = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    actual.put_pixel(1, 1, image::Rgb([50, 0, 0]));
    let case_with_tolerance = |tolerance: &str| -> Case {
        serde_json::from_str(&format!(
            r#"{{"name":"test","description":"test","input":"input.png","pipeline":"<cv-pipeline/>","image_tolerance":{tolerance}}}"#
        ))
        .expect("parse synthetic image tolerance case")
    };

    let allowed_tolerance = ImageTolerance {
        max_channel_diff: 49,
        max_mismatched_pixels: 1,
        max_total_channel_diff: 50,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    compare_image(&expected_path, &actual, &allowed_tolerance, &mut guard)
        .expect("one pixel within the mismatch and total budgets must be accepted");
    let allowed_case = case_with_tolerance(
        r#"{"max_channel_diff":49,"max_mismatched_pixels":1,"max_total_channel_diff":50}"#,
    );
    let errors = missing_measurement_errors(&allowed_case, &guard);
    assert!(errors.is_empty(), "{errors:?}");

    let standalone_tolerance = ImageTolerance {
        max_channel_diff: 50,
        max_mismatched_pixels: 0,
        max_total_channel_diff: 50,
        ..ImageTolerance::default()
    };
    let standalone_case = case_with_tolerance(
        r#"{"max_channel_diff":50,"max_mismatched_pixels":0,"max_total_channel_diff":50}"#,
    );
    let mut guard = DeviationGuard::default();
    let errors = missing_measurement_errors(&standalone_case, &guard);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("largest_channel_diff produced no measured comparison")),
        "{errors:?}"
    );
    compare_image(&expected_path, &actual, &standalone_tolerance, &mut guard)
        .expect("the standalone channel tolerance must be accepted at the boundary");
    let errors = missing_measurement_errors(&standalone_case, &guard);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn deviation_guard_omits_channel_threshold_when_mismatches_are_allowed() {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let expected_path = directory.path().join("expected.png");
    let expected = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    expected.save(&expected_path).expect("save expected image");
    let mut actual = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    actual.put_pixel(1, 1, image::Rgb([50, 0, 0]));

    let tolerance = ImageTolerance {
        max_channel_diff: 49,
        max_mismatched_pixels: 1,
        max_total_channel_diff: 50,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    assert!(
        compare_image(&expected_path, &actual, &tolerance, &mut guard).is_ok(),
        "one mismatched pixel within the mismatch and total budgets must be accepted"
    );
    let report = guard.report_lines().join("\n");
    assert!(
        !report.contains("image: largest_channel_diff"),
        "a per-pixel threshold with an allowed mismatch budget must not be reported as a standalone tolerance: {report}"
    );
    assert!(
        report.contains("image: mismatched_pixels measured=1 tolerance=1"),
        "{report}"
    );
    assert!(
        report.contains("image: total_channel_diff measured=50 tolerance=50"),
        "{report}"
    );

    let standalone = ImageTolerance {
        max_channel_diff: 50,
        max_mismatched_pixels: 0,
        max_total_channel_diff: 50,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    assert!(
        compare_image(&expected_path, &actual, &standalone, &mut guard).is_ok(),
        "a difference equal to the standalone channel tolerance must be accepted"
    );
    let report = guard.report_lines().join("\n");
    assert!(
        report.contains("image: largest_channel_diff measured=50 tolerance=50"),
        "{report}"
    );
}

#[test]
fn deviation_guard_skips_zero_budget_images_and_records_exact_failures() {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let expected_path = directory.path().join("expected.png");
    let expected = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    expected.save(&expected_path).expect("save expected image");
    let mut actual = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    actual.put_pixel(1, 1, image::Rgb([50, 0, 0]));

    let ignored = ImageTolerance {
        ignore_rects: vec![IgnoreRect {
            x: 1,
            y: 1,
            width: 1,
            height: 1,
        }],
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    compare_image(&expected_path, &actual, &ignored, &mut guard)
        .expect("the only differing pixel is ignored");
    assert!(
        guard.report_lines().is_empty(),
        "zero-budget image comparisons must not emit zero-tolerance report lines: {:?}",
        guard.report_lines()
    );

    let mut guard = DeviationGuard::default();
    let error = compare_image(
        &expected_path,
        &actual,
        &ImageTolerance::default(),
        &mut guard,
    )
    .expect_err("a nonzero difference must fail an exact comparison");
    assert!(error.contains("image differs"), "{error}");
    let report = guard.report_lines().join("\n");
    for field in [
        "largest_channel_diff",
        "mismatched_pixels",
        "total_channel_diff",
    ] {
        assert!(
            report.contains(&format!("image: {field} measured=")),
            "{report}"
        );
    }
}

#[test]
fn comparator_rejects_images_over_tolerance() {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let expected_path = directory.path().join("expected.png");
    let expected = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    expected.save(&expected_path).expect("save expected image");
    let mut actual = RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
    actual.put_pixel(1, 1, image::Rgb([50, 0, 0]));

    let pixel_tolerance = ImageTolerance {
        max_channel_diff: 49,
        max_mismatched_pixels: 0,
        max_total_channel_diff: 1000,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    let error = compare_image(&expected_path, &actual, &pixel_tolerance, &mut guard)
        .expect_err("a pixel above max_channel_diff must be rejected");
    assert!(
        error.contains("1 pixel(s) above channel threshold 49 exceed mismatch budget 0"),
        "{error}"
    );
    assert!(!error.contains("channel tolerance 49"), "{error}");

    let total_tolerance = ImageTolerance {
        max_channel_diff: 50,
        max_mismatched_pixels: 4,
        max_total_channel_diff: 49,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    let error = compare_image(&expected_path, &actual, &total_tolerance, &mut guard)
        .expect_err("a total channel difference above budget must be rejected");
    assert!(
        error.contains("total channel difference 50 exceeds budget 49"),
        "{error}"
    );

    let subthreshold_tolerance = ImageTolerance {
        max_channel_diff: 60,
        max_mismatched_pixels: 0,
        max_total_channel_diff: 49,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    let error = compare_image(&expected_path, &actual, &subthreshold_tolerance, &mut guard)
        .expect_err("a sub-threshold total channel difference above budget must be rejected");
    assert!(
        error.contains("total channel difference 50 exceeds budget 49"),
        "{error}"
    );
    assert!(error.contains("nonzero diff bbox (1,1)..=(1,1)"), "{error}");
    assert!(
        error.contains("examples: (1,1) java=[0, 0, 0] rust=[50, 0, 0] diff=50"),
        "{error}"
    );

    let boundary_tolerance = ImageTolerance {
        max_channel_diff: 50,
        max_mismatched_pixels: 0,
        max_total_channel_diff: 50,
        ..ImageTolerance::default()
    };
    let mut guard = DeviationGuard::default();
    assert!(
        compare_image(&expected_path, &actual, &boundary_tolerance, &mut guard).is_ok(),
        "a difference equal to the tolerance limits must be accepted"
    );
    let report = guard.report_lines().join("\n");
    assert!(
        report.contains("total_channel_diff measured=50 tolerance=50"),
        "{report}"
    );
}

#[test]
fn comparator_rejects_shifted_results() {
    let expected = ExpectedResult::RotatedRect {
        item: ExpectedRect {
            x: 10.0,
            y: 20.0,
            width: 8.0,
            height: 4.0,
            angle: 15.0,
        },
    };
    let tolerance = ResultTolerance {
        center: 0.1,
        size: 0.01,
        angle: 0.01,
        ..ResultTolerance::default()
    };
    let base = DetectedRotatedRect {
        x: 10.0,
        y: 20.0,
        width: 8.0,
        height: 4.0,
        angle: 15.0,
    };
    let mut guard = DeviationGuard::default();
    let exact = compare_result(
        "rect",
        &expected,
        &PipelineStageResult::RotatedRect(base),
        &tolerance,
        &mut guard,
    );
    assert!(exact.is_empty(), "{exact:?}");

    for (name, shifted, expected_error) in [
        (
            "center",
            DetectedRotatedRect { x: 10.25, ..base },
            "center differs",
        ),
        (
            "size",
            DetectedRotatedRect {
                width: 8.05,
                ..base
            },
            "size differs",
        ),
        (
            "angle",
            DetectedRotatedRect {
                angle: 15.5,
                ..base
            },
            "major axis angle differs",
        ),
    ] {
        let mut guard = DeviationGuard::default();
        let errors = compare_result(
            "rect",
            &expected,
            &PipelineStageResult::RotatedRect(shifted),
            &tolerance,
            &mut guard,
        );
        assert!(
            errors.iter().any(|error| error.contains(expected_error)),
            "{name}: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("measured deviation") && error.contains("tolerance")),
            "{name}: {errors:?}"
        );
    }
}

#[test]
fn comparator_rejects_nan_and_infinite_values() {
    fn compare_number(expected: f64, actual: f64, tolerance: f64) -> Vec<String> {
        let expected = ExpectedResult::Number { value: expected };
        let actual = PipelineStageResult::Number(actual);
        let tolerance = ResultTolerance {
            number: tolerance,
            ..ResultTolerance::default()
        };
        let mut guard = DeviationGuard::default();
        compare_result("number", &expected, &actual, &tolerance, &mut guard)
    }

    assert!(compare_number(1.0, 1.0, 0.0).is_empty());
    for (name, expected, actual, tolerance) in [
        ("actual NaN", 1.0, f64::NAN, 1.0),
        ("actual infinity", 1.0, f64::INFINITY, 1.0),
        ("expected NaN", f64::NAN, 1.0, 1.0),
        ("expected infinity", f64::INFINITY, 1.0, 1.0),
        ("both infinity", f64::INFINITY, f64::INFINITY, 1.0),
        ("NaN tolerance", 1.0, 1.0, f64::NAN),
        ("infinite tolerance", 1.0, 1.0, f64::INFINITY),
    ] {
        let errors = compare_number(expected, actual, tolerance);
        assert!(!errors.is_empty(), "{name} must be rejected");
    }

    let expected = ExpectedResult::RotatedRect {
        item: ExpectedRect {
            x: 10.0,
            y: 20.0,
            width: 8.0,
            height: 4.0,
            angle: 15.0,
        },
    };
    let actual = PipelineStageResult::RotatedRect(DetectedRotatedRect {
        x: f64::NAN,
        y: 20.0,
        width: 8.0,
        height: 4.0,
        angle: 15.0,
    });
    let mut guard = DeviationGuard::default();
    let errors = compare_result(
        "rect",
        &expected,
        &actual,
        &ResultTolerance::default(),
        &mut guard,
    );
    assert!(
        !errors.is_empty(),
        "NaN result coordinates must be rejected"
    );
}

#[test]
fn comparator_rejects_missing_files() {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let actual = RgbImage::from_pixel(2, 2, image::Rgb([0, 0, 0]));
    let missing_expected = directory.path().join("missing-expected.png");
    let mut guard = DeviationGuard::default();
    let error = compare_image(
        &missing_expected,
        &actual,
        &ImageTolerance::default(),
        &mut guard,
    )
    .expect_err("a missing expected image must be rejected");
    assert!(error.contains("cannot read expected image"), "{error}");

    let error = resolve_output_file(directory.path(), "missing-output.png")
        .expect_err("a missing output file must be rejected");
    assert!(
        error.contains("expected output file does not exist"),
        "{error}"
    );
}
