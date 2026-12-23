use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage};
use openpnp::vision::pipeline_exec::{PipelineStageResult, execute_pipeline, is_stage_executable};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn run(
    pipeline: &CvPipeline,
    image: RgbImage,
) -> openpnp::vision::pipeline_exec::PipelineExecutionOutput {
    execute_pipeline(pipeline, image).unwrap()
}

fn solid(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(width, height, Rgb(color))
}

fn fill_rect(image: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            image.put_pixel(x, y, Rgb(color));
        }
    }
}

fn fill_circle(image: &mut RgbImage, cx: f64, cy: f64, radius: f64, color: [u8; 3]) {
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let dx = f64::from(x) + 0.5 - cx;
        let dy = f64::from(y) + 0.5 - cy;
        if dx * dx + dy * dy <= radius * radius {
            *pixel = Rgb(color);
        }
    }
}

#[test]
fn find_contours_detects_components_and_simplifies_boundaries() {
    let mut image = solid(20, 12, [0, 0, 0]);
    fill_rect(&mut image, 3, 4, 8, 7, [255, 255, 255]);

    let mut pipeline = CvPipeline::new();
    pipeline
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let output = run(&pipeline, image.clone());
    assert_eq!(output.completed_stages, ["contours"]);
    assert_eq!(output.image, image);
    let result = output.result("contours").unwrap();
    let Some(PipelineStageResult::Contours(contours)) = Some(result) else {
        panic!("expected contour result");
    };
    assert_eq!(contours.len(), 1);
    let contour = &contours[0];
    assert!(!contour.is_hole);
    assert!(contour.points.len() > 4);
    assert_eq!(contour.bounding_box(), Some((3.0, 4.0, 8.0, 7.0)));
    assert!((contour.area - 15.0).abs() < 1e-9, "{}", contour.area);
    assert!(contour.perimeter() > 10.0);

    let mut simplified = CvPipeline::new();
    let mut find = stage("FindContours", "contours");
    find.set_string_property("approximationMethod", "Simple")
        .unwrap();
    simplified.add_stage(find).unwrap();
    let output = run(&simplified, image);
    let contour = &output.result("contours").unwrap().contours().unwrap()[0];
    assert_eq!(contour.points.len(), 4, "{:?}", contour.points);
    assert!((contour.area - 15.0).abs() < 1e-9);
}

#[test]
fn find_contours_reports_enclosed_holes_only_for_non_external_modes() {
    let mut image = solid(20, 12, [255, 255, 255]);
    fill_rect(&mut image, 5, 4, 10, 7, [0, 0, 0]);

    let mut external = CvPipeline::new();
    let mut find = stage("FindContours", "outer");
    find.set_string_property("retrievalMode", "External")
        .unwrap();
    external.add_stage(find).unwrap();
    let output = run(&external, image.clone());
    let contours = output.result("outer").unwrap().contours().unwrap();
    assert_eq!(contours.len(), 1);
    assert!(contours.iter().all(|contour| !contour.is_hole));

    let mut all = CvPipeline::new();
    all.add_stage(stage("FindContours", "all")).unwrap();
    let output = run(&all, image);
    let contours = output.result("all").unwrap().contours().unwrap();
    assert_eq!(contours.len(), 2);
    assert!(contours.iter().any(|contour| contour.is_hole));
    let hole = contours.iter().find(|contour| contour.is_hole).unwrap();
    assert_eq!(hole.bounding_box(), Some((5.0, 4.0, 10.0, 7.0)));
}

#[test]
fn filter_contours_keeps_area_matches_and_draw_contours_draws_closed_outline() {
    let mut image = solid(24, 12, [0, 0, 0]);
    fill_rect(&mut image, 2, 3, 5, 5, [255, 255, 255]);
    fill_rect(&mut image, 14, 3, 21, 9, [255, 255, 255]);

    let mut filtered = CvPipeline::new();
    filtered
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut filter = stage("FilterContours", "filtered");
    filter
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    filter.set_number_property("minArea", 20.0).unwrap();
    filter.set_number_property("maxArea", 100.0).unwrap();
    filtered.add_stage(filter).unwrap();
    let output = run(&filtered, image.clone());
    let contours = output.result("filtered").unwrap().contours().unwrap();
    assert_eq!(contours.len(), 1);
    assert_eq!(contours[0].bounding_box(), Some((14.0, 3.0, 21.0, 9.0)));

    let mut empty = filtered;
    empty
        .stage_mut("filtered")
        .unwrap()
        .set_number_property("minArea", 500.0)
        .unwrap();
    let output = run(&empty, image.clone());
    assert!(
        output
            .result("filtered")
            .unwrap()
            .contours()
            .unwrap()
            .is_empty()
    );

    let mut draw = CvPipeline::new();
    draw.add_stage(stage("FindContours", "contours")).unwrap();
    let mut fill = stage("SetColor", "fill");
    fill.set_color_property("color", [0, 0, 0, 255]).unwrap();
    draw.add_stage(fill).unwrap();
    let mut outline = stage("DrawContours", "draw");
    outline
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    outline
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    outline.set_integer_property("index", 0).unwrap();
    draw.add_stage(outline).unwrap();
    let output = run(&draw, image.clone());
    assert_eq!(output.image.get_pixel(2, 3).0, [0, 0, 0]);
    assert_eq!(output.image.get_pixel(14, 3).0, [255, 0, 0]);
    assert_eq!(output.image.get_pixel(21, 9).0, [255, 0, 0]);
    assert_eq!(output.image.get_pixel(17, 6).0, [0, 0, 0]);
    assert!(
        output
            .image
            .pixels()
            .all(|pixel| pixel.0 == [0, 0, 0] || pixel.0 == [255, 0, 0])
    );

    let mut out_of_range = draw;
    out_of_range
        .stage_mut("draw")
        .unwrap()
        .set_integer_property("index", 5)
        .unwrap();
    let error = execute_pipeline(&out_of_range, image).unwrap_err();
    assert!(format!("{error:#}").contains("out of range"));
}

#[test]
fn detect_circles_hough_and_draw_circles_use_stage_results() {
    let mut image = solid(41, 41, [0, 0, 0]);
    fill_circle(&mut image, 20.5, 20.5, 8.0, [255, 255, 255]);

    let mut detect = CvPipeline::new();
    let mut circles = stage("DetectCirclesHough", "circles");
    circles.set_integer_property("minDiameter", 12).unwrap();
    circles.set_integer_property("maxDiameter", 20).unwrap();
    circles.set_integer_property("minDistance", 5).unwrap();
    circles.set_number_property("param1", 20.0).unwrap();
    circles.set_number_property("param2", 5.0).unwrap();
    detect.add_stage(circles).unwrap();
    let output = run(&detect, image.clone());
    let found = output.result("circles").unwrap().circles().unwrap();
    assert!(!found.is_empty(), "expected a circle");
    let circle = found[0];
    assert!((circle.x - 20.5).abs() <= 1.5, "{circle:?}");
    assert!((circle.y - 20.5).abs() <= 1.5, "{circle:?}");
    assert!(
        (14.0..=18.0).contains(&circle.diameter),
        "unexpected diameter {circle:?}"
    );

    let mut draw = detect;
    let mut draw_circles = stage("DrawCircles", "draw");
    draw_circles
        .set_string_property("circlesStageName", "circles")
        .unwrap();
    draw_circles
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    draw_circles
        .set_color_property("centerColor", [0, 255, 0, 255])
        .unwrap();
    draw.add_stage(draw_circles).unwrap();
    let output = run(&draw, image.clone());
    let drawn = output.result("circles").unwrap().circles().unwrap()[0];
    let cx = drawn.x.round() as u32;
    let cy = drawn.y.round() as u32;
    assert_eq!(output.image.get_pixel(cx, cy).0, [0, 255, 0]);
    let red = output
        .image
        .pixels()
        .filter(|pixel| pixel.0 == [255, 0, 0])
        .count();
    assert!(red >= 20, "expected drawn red outline pixels, got {red}");

    let mut no_name = CvPipeline::new();
    no_name.add_stage(stage("DrawCircles", "draw")).unwrap();
    let output = run(&no_name, image.clone());
    assert_eq!(output.image, image);
}

#[test]
fn filled_contours_and_circles_fill_when_thickness_is_negative() {
    let mut image = solid(24, 12, [0, 0, 0]);
    fill_rect(&mut image, 4, 2, 10, 8, [255, 255, 255]);

    let mut contours = CvPipeline::new();
    contours
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut fill_black = stage("SetColor", "black");
    fill_black
        .set_color_property("color", [0, 0, 0, 255])
        .unwrap();
    contours.add_stage(fill_black).unwrap();
    let mut draw = stage("DrawContours", "draw");
    draw.set_string_property("contoursStageName", "contours")
        .unwrap();
    draw.set_color_property("color", [255, 0, 0, 255]).unwrap();
    draw.set_integer_property("thickness", -1).unwrap();
    contours.add_stage(draw).unwrap();
    let output = run(&contours, image.clone());
    for y in 2..=8 {
        for x in 4..=10 {
            assert_eq!(output.image.get_pixel(x, y).0, [255, 0, 0], "({x},{y})");
        }
    }
    assert_eq!(output.image.get_pixel(0, 0).0, [0, 0, 0]);

    let mut circle_image = solid(41, 41, [0, 0, 0]);
    fill_circle(&mut circle_image, 20.5, 20.5, 8.0, [255, 255, 255]);
    let mut circles = CvPipeline::new();
    let mut detect = stage("DetectCirclesHough", "circles");
    detect.set_integer_property("minDiameter", 12).unwrap();
    detect.set_integer_property("maxDiameter", 20).unwrap();
    detect.set_integer_property("minDistance", 5).unwrap();
    detect.set_number_property("param1", 20.0).unwrap();
    detect.set_number_property("param2", 5.0).unwrap();
    circles.add_stage(detect).unwrap();
    let mut draw_circles = stage("DrawCircles", "draw");
    draw_circles
        .set_string_property("circlesStageName", "circles")
        .unwrap();
    draw_circles
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    draw_circles
        .set_color_property("centerColor", [0, 255, 0, 255])
        .unwrap();
    draw_circles.set_integer_property("thickness", -1).unwrap();
    circles.add_stage(draw_circles).unwrap();
    let output = run(&circles, circle_image);
    let found = output.result("circles").unwrap().circles().unwrap();
    // DrawCircles paints every detected circle in order; use the last one so
    // later filled circles cannot cover its center mark.
    let last = *found.last().unwrap();
    let cx = last.x.round() as u32;
    let cy = last.y.round() as u32;
    assert_eq!(output.image.get_pixel(cx, cy).0, [0, 255, 0]);
    assert_eq!(output.image.get_pixel(cx, cy - 3).0, [255, 0, 0]);
    assert_eq!(output.image.get_pixel(0, 0).0, [0, 0, 0]);
}

#[test]
fn detect_lines_hough_finds_horizontal_and_vertical_lines() {
    let mut horizontal = solid(32, 32, [0, 0, 0]);
    fill_rect(&mut horizontal, 5, 10, 26, 10, [255, 255, 255]);
    let mut pipeline = CvPipeline::new();
    let mut lines = stage("DetectLinesHough", "lines");
    lines.set_number_property("rho", 1.0).unwrap();
    lines
        .set_number_property("theta", std::f64::consts::PI / 180.0)
        .unwrap();
    lines.set_integer_property("threshold", 10).unwrap();
    lines.set_number_property("minLineLength", 20.0).unwrap();
    lines.set_number_property("maxLineGap", 5.0).unwrap();
    pipeline.add_stage(lines).unwrap();
    let output = run(&pipeline, horizontal);
    let found = output.result("lines").unwrap().lines().unwrap();
    assert!(!found.is_empty(), "expected a horizontal line");
    let line = found
        .iter()
        .find(|line| line.length() >= 15.0 && (line.y1 - line.y2).abs() <= 1.0)
        .expect("horizontal line");
    assert!((line.y1 - 10.0).abs() <= 1.0, "{line:?}");
    assert!((line.x1 - line.x2).abs() >= 15.0, "{line:?}");

    let mut vertical = solid(32, 32, [0, 0, 0]);
    fill_rect(&mut vertical, 12, 4, 12, 27, [255, 255, 255]);
    let output = run(&pipeline, vertical);
    let found = output.result("lines").unwrap().lines().unwrap();
    let line = found
        .iter()
        .find(|line| line.length() >= 15.0 && (line.x1 - line.x2).abs() <= 1.0)
        .expect("vertical line");
    assert!((line.x1 - 12.0).abs() <= 1.0, "{line:?}");
}

#[test]
fn detector_and_drawing_stages_report_errors_and_stay_out_of_catalog_summary() {
    for class in [
        "org.openpnp.vision.pipeline.stages.FindContours",
        "org.openpnp.vision.pipeline.stages.FilterContours",
        "org.openpnp.vision.pipeline.stages.DrawContours",
        "org.openpnp.vision.pipeline.stages.DetectCirclesHough",
        "org.openpnp.vision.pipeline.stages.DrawCircles",
        "org.openpnp.vision.pipeline.stages.DetectLinesHough",
    ] {
        assert!(is_stage_executable(class), "{class}");
    }
    assert!(is_stage_executable(
        "org.openpnp.vision.pipeline.stages.DetectEdgesCanny"
    ));
    assert!(!is_stage_executable(
        "org.openpnp.vision.pipeline.stages.SimpleBlobDetector"
    ));

    let source = solid(8, 8, [0, 0, 0]);
    let mut shape = solid(10, 10, [0, 0, 0]);
    fill_rect(&mut shape, 2, 2, 7, 7, [255, 255, 255]);

    let mut flood = CvPipeline::new();
    let mut find = stage("FindContours", "contours");
    find.set_string_property("retrievalMode", "FloodFill")
        .unwrap();
    flood.add_stage(find).unwrap();
    let output = run(&flood, shape.clone());
    let contours = output.result("contours").unwrap().contours().unwrap();
    assert_eq!(contours.len(), 1);
    assert!((contours[0].area - 25.0).abs() < 1e-9);

    let mut approximation = CvPipeline::new();
    let mut find = stage("FindContours", "contours");
    find.set_string_property("approximationMethod", "Tc89L1")
        .unwrap();
    approximation.add_stage(find).unwrap();
    let output = run(&approximation, shape.clone());
    let contours = output.result("contours").unwrap().contours().unwrap();
    assert_eq!(contours.len(), 1);
    assert!(!contours[0].points.is_empty());
    assert!((contours[0].area - 25.0).abs() < 1e-9);

    let mut kcos = CvPipeline::new();
    let mut find = stage("FindContours", "contours");
    find.set_string_property("approximationMethod", "Tc89Kcos")
        .unwrap();
    kcos.add_stage(find).unwrap();
    let output = run(&kcos, shape);
    assert!(
        !output
            .result("contours")
            .unwrap()
            .contours()
            .unwrap()
            .is_empty()
    );

    let mut wrong_result = CvPipeline::new();
    wrong_result
        .add_stage(stage("Threshold", "binary"))
        .unwrap();
    let mut draw = stage("DrawContours", "draw");
    draw.set_string_property("contoursStageName", "binary")
        .unwrap();
    wrong_result.add_stage(draw).unwrap();
    let error = execute_pipeline(&wrong_result, source.clone()).unwrap_err();
    assert!(format!("{error:#}").contains("does not contain contours"));

    let mut wrong_circle = CvPipeline::new();
    wrong_circle
        .add_stage(stage("Threshold", "binary"))
        .unwrap();
    let mut draw = stage("DrawCircles", "draw");
    draw.set_string_property("circlesStageName", "binary")
        .unwrap();
    wrong_circle.add_stage(draw).unwrap();
    let error = execute_pipeline(&wrong_circle, source.clone()).unwrap_err();
    assert!(format!("{error:#}").contains("does not contain circles"));

    let mut huge_theta = CvPipeline::new();
    let mut lines = stage("DetectLinesHough", "lines");
    lines.set_number_property("theta", 0.0001).unwrap();
    lines.set_integer_property("threshold", 1).unwrap();
    huge_theta.add_stage(lines).unwrap();
    let error = execute_pipeline(&huge_theta, source).unwrap_err();
    assert!(format!("{error:#}").contains("Hough angle bins"));
}

#[test]
fn detect_circles_hough_matches_java_edge_parameters_and_validates_inputs() {
    let color = image::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/vision-parity/inputs/circles.png"),
    )
    .unwrap()
    .to_rgb8();
    let run_circles = |dp: f64,
                       param1: f64,
                       param2: f64,
                       min_diameter: i64,
                       max_diameter: i64,
                       min_distance: i64|
     -> Result<Vec<(f64, f64, f64)>, String> {
        let mut pipeline = CvPipeline::new();
        let mut gray = stage("ConvertColor", "gray");
        gray.set_string_property("conversion", "Bgr2Gray").unwrap();
        pipeline.add_stage(gray).unwrap();
        let mut detect = stage("DetectCirclesHough", "circles");
        detect.set_number_property("dp", dp).unwrap();
        detect.set_number_property("param1", param1).unwrap();
        detect.set_number_property("param2", param2).unwrap();
        detect
            .set_integer_property("minDiameter", min_diameter)
            .unwrap();
        detect
            .set_integer_property("maxDiameter", max_diameter)
            .unwrap();
        detect
            .set_integer_property("minDistance", min_distance)
            .unwrap();
        pipeline.add_stage(detect).unwrap();
        execute_pipeline(&pipeline, color.clone())
            .map(|output| {
                output
                    .result("circles")
                    .unwrap()
                    .circles()
                    .unwrap()
                    .iter()
                    .map(|circle| (circle.x, circle.y, circle.diameter))
                    .collect()
            })
            .map_err(|error| format!("{error:#}"))
    };
    let assert_near = |actual: &[(f64, f64, f64)], expected: &[(f64, f64, f64)]| {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (actual, expected) in actual.iter().zip(expected) {
            assert!(
                (actual.0 - expected.0).abs() < 1e-4
                    && (actual.1 - expected.1).abs() < 1e-4
                    && (actual.2 - expected.2).abs() < 1e-4,
                "{actual:?} != {expected:?}"
            );
        }
    };

    let default = run_circles(1.0, 80.0, 10.0, 20, 60, 20).unwrap();
    assert_near(&default, &[(41.5, 43.5, 40.4), (93.5, 87.5, 28.4)]);

    // OpenCV rounds param1=0.4 to a zero Canny high threshold; Canny swaps
    // the (1, 0) bounds to (0, 1).
    let sub_one_param1 = run_circles(1.0, 0.4, 10.0, 20, 60, 20).unwrap();
    assert_near(&sub_one_param1, &default);

    // param2=0.4 is positive, then rounds to accumulator threshold zero.
    let sub_one_param2 = run_circles(1.0, 80.0, 0.4, 20, 60, 20).unwrap();
    assert_eq!(sub_one_param2.len(), 20);

    let scaled = run_circles(1.5, 80.0, 10.0, 20, 60, 20).unwrap();
    assert_near(&scaled, &[(93.75, 87.75, 28.4), (42.75, 42.75, 39.2)]);

    // Equal minimum and maximum radii are widened like OpenCV's
    // maxRadius <= minRadius fallback.
    assert!(run_circles(1.0, 80.0, 10.0, 2, 2, 20).unwrap().is_empty());

    for (label, params, message) in [
        (
            "param1=0",
            (1.0, 0.0, 10.0, 20, 60, 20),
            "param1 and param2 must be finite and positive",
        ),
        (
            "param2=0",
            (1.0, 80.0, 0.0, 20, 60, 20),
            "param1 and param2 must be finite and positive",
        ),
        (
            "dp=0",
            (0.0, 80.0, 10.0, 20, 60, 20),
            "dp must be finite and positive",
        ),
        (
            "minDistance=0",
            (1.0, 80.0, 10.0, 20, 60, 0),
            "minDistance must be positive",
        ),
        (
            "minDiameter=0",
            (1.0, 80.0, 10.0, 0, 60, 20),
            "invalid diameter range",
        ),
        (
            "maxDiameter<minDiameter",
            (1.0, 80.0, 10.0, 30, 20, 20),
            "invalid diameter range",
        ),
    ] {
        let error = run_circles(params.0, params.1, params.2, params.3, params.4, params.5)
            .expect_err(label);
        assert!(error.contains(message), "{label}: {error}");
    }
}

#[test]
fn detect_lines_hough_matches_java_zero_threshold_and_zero_gap() {
    let input = image::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/vision-parity/inputs/lines_bw.png"),
    )
    .unwrap()
    .to_rgb8();
    let run_lines = |threshold: i64, min_length: f64, max_gap: f64| -> Vec<(i32, i32, i32, i32)> {
        let mut pipeline = CvPipeline::new();
        let mut gray = stage("ConvertColor", "gray");
        gray.set_string_property("conversion", "Bgr2Gray").unwrap();
        pipeline.add_stage(gray).unwrap();
        let mut binary = stage("Threshold", "binary");
        binary.set_integer_property("threshold", 127).unwrap();
        binary.set_boolean_property("auto", false).unwrap();
        binary.set_boolean_property("invert", false).unwrap();
        pipeline.add_stage(binary).unwrap();
        let mut lines = stage("DetectLinesHough", "lines");
        lines.set_number_property("rho", 1.0).unwrap();
        lines
            .set_number_property("theta", std::f64::consts::PI / 180.0)
            .unwrap();
        lines.set_integer_property("threshold", threshold).unwrap();
        lines
            .set_number_property("minLineLength", min_length)
            .unwrap();
        lines.set_number_property("maxLineGap", max_gap).unwrap();
        pipeline.add_stage(lines).unwrap();
        let output = run(&pipeline, input.clone());
        output
            .result("lines")
            .unwrap()
            .lines()
            .unwrap()
            .iter()
            .map(|line| {
                (
                    line.x1 as i32,
                    line.y1 as i32,
                    line.x2 as i32,
                    line.y2 as i32,
                )
            })
            .collect()
    };

    assert_eq!(run_lines(0, 30.0, 5.0), [(20, 76, 101, 24)]);
    assert!(run_lines(30, 30.0, 0.0).is_empty());
}
