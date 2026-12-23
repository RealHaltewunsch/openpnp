//! Parity checks against reference fixtures generated with the original
//! Java/OpenCV pipeline stages.
//!
//! `tests/fixtures/vision-parity/cases.json` stores the saved pipeline XML,
//! input PNGs, Java/OpenCV expected PNGs and expected stage result models.
//! Its `provenance` block records the Java and OpenCV versions and where the
//! original Java stage sources came from.

use std::{fs, path::Path};

use image::RgbImage;
use openpnp::model::CvPipeline;
use openpnp::vision::pipeline_exec::{
    DetectedKeyPoint, DetectedRotatedRect, PipelineContext, PipelineStageResult,
    execute_pipeline_with_context,
};
use serde_json::Value;

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision-parity")
}

fn forward_slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn number(value: &Value) -> f64 {
    value.as_f64().expect("expected JSON number")
}

fn angle_difference_180(left: f64, right: f64) -> f64 {
    let difference = (left - right).rem_euclid(180.0);
    difference.min(180.0 - difference)
}

fn angle_difference_90(left: f64, right: f64) -> f64 {
    let difference = (left - right).rem_euclid(90.0);
    difference.min(90.0 - difference)
}

/// Direction of the major axis of an OpenCV `RotatedRect`: width runs along
/// `angle`, height runs along `angle + 90`.
fn major_axis_direction(width: f64, height: f64, angle: f64) -> f64 {
    if height > width { angle + 90.0 } else { angle }
}

#[test]
fn rust_stages_match_java_opencv_reference_fixtures() {
    let fixtures = fixtures_dir();
    let manifest_text = fs::read_to_string(fixtures.join("cases.json"))
        .expect("read tests/fixtures/vision-parity/cases.json");
    let manifest: Value = serde_json::from_str(&manifest_text).expect("parse parity manifest");
    let provenance = &manifest["provenance"];
    assert!(
        provenance["generated_by"]
            .as_str()
            .is_some_and(|text| text.contains("Java/OpenCV")),
        "fixture manifest must state its Java/OpenCV provenance"
    );
    assert!(provenance["java_version"].is_string());
    assert!(provenance["opencv_version"].is_string());

    let cases = manifest["cases"].as_array().expect("cases array");
    assert!(
        cases.len() >= 15,
        "expected reference cases for the ported stages, found {}",
        cases.len()
    );

    let mut failures = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("case name");
        if let Err(errors) = run_case(&fixtures, case) {
            for error in errors {
                failures.push(format!("[{name}] {error}"));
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

fn run_case(fixtures: &Path, case: &Value) -> Result<(), Vec<String>> {
    let input_rel = case["input"].as_str().expect("case input");
    let input_path = fixtures.join(input_rel);
    let input = image::open(&input_path)
        .map_err(|error| vec![format!("cannot read input image: {error}")])?
        .to_rgb8();
    let pipeline_xml = case["pipeline"]
        .as_str()
        .expect("case pipeline")
        .replace("__FIXTURES__", &forward_slash(fixtures))
        .replace("__INPUT__", &forward_slash(&input_path));
    let pipeline = CvPipeline::from_xml_str(&pipeline_xml)
        .map_err(|error| vec![format!("pipeline XML: {error:#}")])?;
    let mut context = PipelineContext::default();
    if let Some(pixels) = case.get("units_per_pixel_mm").and_then(Value::as_array) {
        assert_eq!(pixels.len(), 2, "units_per_pixel_mm must have two values");
        context.units_per_pixel_mm = Some([number(&pixels[0]), number(&pixels[1])]);
    }
    let output = execute_pipeline_with_context(&pipeline, input, &context)
        .map_err(|error| vec![format!("pipeline execution: {error:#}")])?;

    let mut errors = Vec::new();
    if let Some(expected_image) = case.get("expected_image").and_then(Value::as_str) {
        let expected_path = fixtures.join(expected_image);
        let tolerance = &case["image_tolerance"];
        if let Err(error) = compare_image(&expected_path, &output.image, tolerance) {
            errors.push(error);
        }
    }
    if let Some(results) = case.get("results").and_then(Value::as_object) {
        for (stage, expected) in results {
            match output.result(stage) {
                Some(actual) => errors.extend(compare_result(stage, expected, actual)),
                None => errors.push(format!(
                    "stage {stage:?}: missing Rust result (completed stages: {:?})",
                    output.completed_stages
                )),
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn compare_image(expected_path: &Path, actual: &RgbImage, tolerance: &Value) -> Result<(), String> {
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
    let max_channel_diff = tolerance
        .get("max_channel_diff")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u8;
    let max_mismatched_pixels = tolerance
        .get("max_mismatched_pixels")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    if (max_channel_diff > 0 || max_mismatched_pixels > 0)
        && tolerance.get("reason").and_then(Value::as_str).is_none()
    {
        return Err(
            "non-zero image tolerance must include a documented reason in the manifest".to_owned(),
        );
    }
    let ignore_rects: Vec<(u32, u32, u32, u32)> = tolerance
        .get("ignore_rects")
        .and_then(Value::as_array)
        .map(|rects| {
            rects
                .iter()
                .map(|rect| {
                    (
                        rect["x"].as_u64().expect("ignore rect x") as u32,
                        rect["y"].as_u64().expect("ignore rect y") as u32,
                        rect["width"].as_u64().expect("ignore rect width") as u32,
                        rect["height"].as_u64().expect("ignore rect height") as u32,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut mismatched = 0usize;
    let mut largest_diff = 0u8;
    let mut examples = Vec::new();
    for (x, y, expected_pixel) in expected.enumerate_pixels() {
        if ignore_rects
            .iter()
            .any(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
        {
            continue;
        }
        let actual_pixel = actual.get_pixel(x, y);
        let mut pixel_diff = 0u8;
        for channel in 0..3 {
            let difference = expected_pixel.0[channel].abs_diff(actual_pixel.0[channel]);
            if difference > pixel_diff {
                pixel_diff = difference;
            }
        }
        if pixel_diff > largest_diff {
            largest_diff = pixel_diff;
        }
        if pixel_diff > max_channel_diff {
            mismatched += 1;
            if examples.len() < 5 {
                examples.push(format!(
                    "({x},{y}) java={:?} rust={:?} diff={pixel_diff}",
                    expected_pixel.0, actual_pixel.0
                ));
            }
        }
    }
    if mismatched > max_mismatched_pixels {
        return Err(format!(
            "image differs in {mismatched} pixel(s) beyond channel tolerance {max_channel_diff} \
             (allowed {max_mismatched_pixels}); largest channel diff {largest_diff}; examples: {}",
            examples.join(", ")
        ));
    }
    Ok(())
}

fn compare_result(stage: &str, expected: &Value, actual: &PipelineStageResult) -> Vec<String> {
    match expected["kind"].as_str().expect("result kind") {
        "circles" => match actual.circles() {
            Some(actual) => compare_circles(stage, expected, actual),
            None => vec![format!("stage {stage:?}: expected circles, got {actual:?}")],
        },
        "rotated_rects" => match actual.rotated_rects() {
            Some(actual) => compare_rotated_rects(stage, expected, actual),
            None => vec![format!(
                "stage {stage:?}: expected rotated rects, got {actual:?}"
            )],
        },
        "key_points" => match actual.key_points() {
            Some(actual) => compare_key_points(stage, expected, actual),
            None => vec![format!(
                "stage {stage:?}: expected key points, got {actual:?}"
            )],
        },
        "template_matches" => match actual.template_matches() {
            Some(actual) => compare_template_matches(stage, expected, actual),
            None => vec![format!(
                "stage {stage:?}: expected template matches, got {actual:?}"
            )],
        },
        "ocr" => match actual.ocr() {
            Some(actual) => compare_ocr(stage, expected, actual),
            None => vec![format!(
                "stage {stage:?}: expected OCR model, got {actual:?}"
            )],
        },
        other => vec![format!(
            "stage {stage:?}: unknown expected result kind {other:?}"
        )],
    }
}

fn compare_circles(
    stage: &str,
    expected: &Value,
    actual: &[openpnp::vision::pipeline_exec::DetectedCircle],
) -> Vec<String> {
    const POSITION_TOLERANCE: f64 = 1.0;
    const DIAMETER_TOLERANCE: f64 = 1.0;
    let items = expected["items"].as_array().expect("circle items");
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
        for (name, expected_value, actual_value, tolerance) in [
            ("x", number(&item["x"]), circle.x, POSITION_TOLERANCE),
            ("y", number(&item["y"]), circle.y, POSITION_TOLERANCE),
            (
                "diameter",
                number(&item["diameter"]),
                circle.diameter,
                DIAMETER_TOLERANCE,
            ),
        ] {
            if (expected_value - actual_value).abs() > tolerance {
                errors.push(format!(
                    "stage {stage:?} circle {index} {name}: Java {expected_value}, Rust {actual_value}"
                ));
            }
        }
    }
    errors
}

fn compare_rotated_rects(
    stage: &str,
    expected: &Value,
    actual: &[DetectedRotatedRect],
) -> Vec<String> {
    const CENTER_TOLERANCE: f64 = 0.51;
    const SIZE_TOLERANCE: f64 = 0.51;
    const ANGLE_TOLERANCE: f64 = 1.0;
    let items = expected["items"].as_array().expect("rotated rect items");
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
    for (index, item) in items.iter().enumerate() {
        let expected_rect = DetectedRotatedRect {
            x: number(&item["x"]),
            y: number(&item["y"]),
            width: number(&item["width"]),
            height: number(&item["height"]),
            angle: number(&item["angle"]),
        };
        // Contour order differs between the OpenCV and Rust contour
        // implementations, so match each expected rectangle to the nearest
        // unmatched Rust rectangle by center.
        let mut best: Option<(usize, f64)> = None;
        for (actual_index, candidate) in actual.iter().enumerate() {
            if matched[actual_index] {
                continue;
            }
            let distance = (expected_rect.x - candidate.x)
                .abs()
                .max((expected_rect.y - candidate.y).abs());
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((actual_index, distance));
            }
        }
        let Some((actual_index, center_diff)) = best else {
            errors.push(format!(
                "stage {stage:?} rect {index}: no unmatched Rust rectangle"
            ));
            continue;
        };
        matched[actual_index] = true;
        let rect = &actual[actual_index];
        if center_diff > CENTER_TOLERANCE {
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

fn compare_key_points(stage: &str, expected: &Value, actual: &[DetectedKeyPoint]) -> Vec<String> {
    const COORDINATE_TOLERANCE: f64 = 0.01;
    const ANGLE_TOLERANCE: f64 = 1.0;
    let items = expected["items"].as_array().expect("key point items");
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
        let expected_x = number(&item["x"]);
        let expected_y = number(&item["y"]);
        let mut best: Option<(usize, f64)> = None;
        for (actual_index, candidate) in actual.iter().enumerate() {
            if matched[actual_index] {
                continue;
            }
            let distance = (expected_x - candidate.x)
                .abs()
                .max((expected_y - candidate.y).abs());
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((actual_index, distance));
            }
        }
        let Some((actual_index, _)) = best else {
            errors.push(format!(
                "stage {stage:?} key point {index}: no unmatched Rust key point"
            ));
            continue;
        };
        matched[actual_index] = true;
        let point = &actual[actual_index];
        let field_tolerance = |name: &str, expected: f64, actual: f64| {
            if (expected - actual).abs() > COORDINATE_TOLERANCE {
                Some(format!(
                    "stage {stage:?} key point {index} {name}: Java {expected}, Rust {actual}"
                ))
            } else {
                None
            }
        };
        for error in [
            field_tolerance("x", number(&item["x"]), point.x),
            field_tolerance("y", number(&item["y"]), point.y),
            field_tolerance("size", number(&item["size"]), point.size),
            field_tolerance("response", number(&item["response"]), point.response),
        ]
        .into_iter()
        .flatten()
        {
            errors.push(error);
        }
        // A key point converted from an OpenCV RotatedRect has a 90°
        // orientation ambiguity; drawKeypoints uses non-rich mode and does
        // not draw an orientation line for these zero-size key points.
        let expected_angle = number(&item["angle"]);
        if angle_difference_90(expected_angle, point.angle) > ANGLE_TOLERANCE {
            errors.push(format!(
                "stage {stage:?} key point {index} angle: Java {expected_angle}, Rust {}",
                point.angle
            ));
        }
        let expected_octave = item["octave"].as_i64().expect("key point octave");
        let expected_class = item["class_id"].as_i64().expect("key point class_id");
        if i64::from(point.octave) != expected_octave || i64::from(point.class_id) != expected_class
        {
            errors.push(format!(
                "stage {stage:?} key point {index} octave/class_id: Java {expected_octave}/{expected_class}, \
                 Rust {}/{}",
                point.octave, point.class_id
            ));
        }
    }
    errors
}

fn compare_template_matches(
    stage: &str,
    expected: &Value,
    actual: &[openpnp::vision::template_stages::TemplateMatch],
) -> Vec<String> {
    const POSITION_TOLERANCE: f64 = 0.01;
    const SCORE_TOLERANCE: f64 = 1e-4;
    let items = expected["items"].as_array().expect("template match items");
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
        for (name, expected_value, actual_value) in [
            ("x", number(&item["x"]), f64::from(found.x)),
            ("y", number(&item["y"]), f64::from(found.y)),
            ("width", number(&item["width"]), f64::from(found.width)),
            ("height", number(&item["height"]), f64::from(found.height)),
        ] {
            if (expected_value - actual_value).abs() > POSITION_TOLERANCE {
                errors.push(format!(
                    "stage {stage:?} template match {index} {name}: Java {expected_value}, Rust {actual_value}"
                ));
            }
        }
        let expected_score = number(&item["score"]);
        if (expected_score - found.score).abs() > SCORE_TOLERANCE {
            errors.push(format!(
                "stage {stage:?} template match {index} score: Java {expected_score}, Rust {}",
                found.score
            ));
        }
    }
    errors
}

fn compare_ocr(
    stage: &str,
    expected: &Value,
    actual: &openpnp::vision::ocr::OcrModel,
) -> Vec<String> {
    const SCORE_TOLERANCE: f64 = 0.5;
    let mut errors = Vec::new();
    let expected_text = expected["text"].as_str().expect("OCR text");
    if expected_text != actual.text {
        errors.push(format!(
            "stage {stage:?} OCR text: Java {expected_text:?}, Rust {:?}",
            actual.text
        ));
    }
    let expected_chars = expected["num_chars"].as_u64().expect("OCR num_chars");
    if expected_chars != actual.num_chars as u64 {
        errors.push(format!(
            "stage {stage:?} OCR num_chars: Java {expected_chars}, Rust {}",
            actual.num_chars
        ));
    }
    let expected_score = number(&expected["overall_score"]);
    if (expected_score - actual.overall_score).abs() > SCORE_TOLERANCE {
        errors.push(format!(
            "stage {stage:?} OCR overall_score: Java {expected_score}, Rust {}",
            actual.overall_score
        ));
    }
    errors
}
