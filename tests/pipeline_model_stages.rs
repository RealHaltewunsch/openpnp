use std::time::{SystemTime, UNIX_EPOCH};

use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage};
use openpnp::vision::pipeline_exec::{
    PipelineExecutionOutput, execute_pipeline, is_stage_executable,
};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn run(pipeline: &CvPipeline, image: RgbImage) -> PipelineExecutionOutput {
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

fn two_rectangles() -> RgbImage {
    let mut image = solid(20, 12, [0, 0, 0]);
    fill_rect(&mut image, 2, 3, 11, 6, [255, 255, 255]);
    fill_rect(&mut image, 14, 2, 17, 8, [255, 255, 255]);
    image
}

#[test]
fn image_write_saves_working_image_and_rejects_empty_path() {
    let source = RgbImage::from_fn(3, 2, |x, y| Rgb([(x * 60) as u8, (y * 90) as u8, 7]));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "openpnp_pipeline_image_write_{}_{}.png",
        std::process::id(),
        unique
    ));

    let mut pipeline = CvPipeline::new();
    let mut write = stage("ImageWrite", "write");
    write
        .set_string_property("file", path.to_str().unwrap())
        .unwrap();
    pipeline.add_stage(write).unwrap();
    let output = run(&pipeline, source.clone());
    assert_eq!(output.image, source);
    let saved = image::open(&path).unwrap().to_rgb8();
    assert_eq!(saved, source);
    std::fs::remove_file(&path).unwrap();

    let mut missing = CvPipeline::new();
    missing.add_stage(stage("ImageWrite", "write")).unwrap();
    let error = execute_pipeline(&missing, source).unwrap_err();
    assert!(format!("{error:#}").contains("file path"));
}

#[test]
fn min_enclosing_circle_requires_gray_and_circles_threshold_pixels() {
    let mut source = solid(11, 11, [0, 0, 0]);
    fill_rect(&mut source, 4, 4, 6, 6, [255, 255, 255]);

    let mut pipeline = CvPipeline::new();
    let mut gray = stage("ConvertColor", "gray");
    gray.set_string_property("conversion", "Bgr2Gray").unwrap();
    pipeline.add_stage(gray).unwrap();
    let mut circle = stage("MinEnclosingCircle", "circle");
    circle.set_integer_property("thresholdMin", 200).unwrap();
    circle.set_integer_property("thresholdMax", 255).unwrap();
    pipeline.add_stage(circle).unwrap();
    let output = run(&pipeline, source.clone());
    let circles = output.result("circle").unwrap().circles().unwrap();
    assert_eq!(circles.len(), 1);
    assert!((circles[0].x - 5.0).abs() < 0.05, "{:?}", circles[0]);
    assert!((circles[0].y - 5.0).abs() < 0.05, "{:?}", circles[0]);
    assert!(
        (circles[0].diameter - (2.0 * 2.0_f64.sqrt())).abs() < 0.05,
        "{:?}",
        circles[0]
    );

    let mut colored = CvPipeline::new();
    colored
        .add_stage(stage("MinEnclosingCircle", "circle"))
        .unwrap();
    let error = execute_pipeline(&colored, source.clone()).unwrap_err();
    assert!(format!("{error:#}").contains("Grey"));

    let mut empty = CvPipeline::new();
    let mut gray = stage("ConvertColor", "gray");
    gray.set_string_property("conversion", "Bgr2Gray").unwrap();
    empty.add_stage(gray).unwrap();
    let mut circle = stage("MinEnclosingCircle", "circle");
    circle.set_integer_property("thresholdMin", 10).unwrap();
    circle.set_integer_property("thresholdMax", 20).unwrap();
    empty.add_stage(circle).unwrap();
    let output = run(&empty, source);
    assert!(output.result("circle").is_none());
}

#[test]
fn min_area_rect_contours_select_dilate_convert_and_size_check() {
    let source = two_rectangles();
    let mut pipeline = CvPipeline::new();
    pipeline
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut rects = stage("MinAreaRectContours", "rects");
    rects
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    pipeline.add_stage(rects).unwrap();
    let mut first = stage("SelectSingleRect", "first");
    first
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    first.set_integer_property("position", 0).unwrap();
    pipeline.add_stage(first).unwrap();
    let mut last = stage("SelectSingleRect", "last");
    last.set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    last.set_integer_property("position", -1).unwrap();
    pipeline.add_stage(last).unwrap();
    let mut out_of_range = stage("SelectSingleRect", "oob");
    out_of_range
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    out_of_range.set_integer_property("position", 9).unwrap();
    pipeline.add_stage(out_of_range).unwrap();
    let mut grown = stage("DilateModel", "grown");
    grown
        .set_string_property("modelStageName", "rects")
        .unwrap();
    grown.set_integer_property("dilate", 2).unwrap();
    pipeline.add_stage(grown).unwrap();
    let mut shrunk = stage("DilateModel", "shrunk");
    shrunk
        .set_string_property("modelStageName", "first")
        .unwrap();
    shrunk.set_integer_property("dilate", -1).unwrap();
    pipeline.add_stage(shrunk).unwrap();
    let mut points = stage("ConvertModelToPoints", "centers");
    points
        .set_string_property("modelStageName", "rects")
        .unwrap();
    pipeline.add_stage(points).unwrap();

    let output = run(&pipeline, source.clone());
    let found = output.result("rects").unwrap().rotated_rects().unwrap();
    assert_eq!(found.len(), 2);
    let mut dims: Vec<(f64, f64)> = found
        .iter()
        .map(|rect| (rect.width.max(rect.height), rect.width.min(rect.height)))
        .collect();
    dims.sort_by(|a, b| b.0.total_cmp(&a.0));
    assert!((dims[0].0 - 9.0).abs() < 0.05, "{dims:?}");
    assert!((dims[0].1 - 3.0).abs() < 0.05, "{dims:?}");
    assert!((dims[1].0 - 6.0).abs() < 0.05, "{dims:?}");
    assert!((dims[1].1 - 3.0).abs() < 0.05, "{dims:?}");
    let centers: Vec<(f64, f64)> = found.iter().map(|rect| (rect.x, rect.y)).collect();
    assert!(
        centers
            .iter()
            .any(|(x, y)| (x - 6.5).abs() < 0.05 && (y - 4.5).abs() < 0.05),
        "{centers:?}"
    );
    assert!(
        centers
            .iter()
            .any(|(x, y)| (x - 15.5).abs() < 0.05 && (y - 5.0).abs() < 0.05),
        "{centers:?}"
    );

    assert_eq!(
        output.result("first").unwrap().rotated_rect(),
        Some(&found[0])
    );
    assert_eq!(
        output.result("last").unwrap().rotated_rect(),
        Some(&found[1])
    );
    assert!(output.result("oob").is_none());

    let grown = output.result("grown").unwrap().rotated_rects().unwrap();
    assert_eq!(grown.len(), 2);
    for (original, dilated) in found.iter().zip(grown) {
        assert!((dilated.width - original.width - 4.0).abs() < 1e-9);
        assert!((dilated.height - original.height - 4.0).abs() < 1e-9);
        assert!((dilated.x - original.x).abs() < 1e-9);
    }
    let shrunk = output.result("shrunk").unwrap().rotated_rect().unwrap();
    assert!((shrunk.width - found[0].width + 2.0).abs() < 1e-9);
    assert!((shrunk.height - found[0].height + 2.0).abs() < 1e-9);

    let converted = output.result("centers").unwrap().points().unwrap();
    assert_eq!(converted.len(), 2);
    for (point, rect) in converted.iter().zip(found) {
        assert!((point.x - rect.x).abs() < 1e-9);
        assert!((point.y - rect.y).abs() < 1e-9);
    }

    let first_rect = *output.result("first").unwrap().rotated_rect().unwrap();
    let mut sized = CvPipeline::new();
    sized.add_stage(stage("FindContours", "contours")).unwrap();
    let mut rects = stage("MinAreaRectContours", "rects");
    rects
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    sized.add_stage(rects).unwrap();
    let mut select = stage("SelectSingleRect", "select");
    select
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    sized.add_stage(select).unwrap();
    let mut check = stage("SizeCheck", "check");
    check.set_integer_property("tolerance", 1).unwrap();
    check
        .set_integer_property(
            "sizeW",
            first_rect.width.max(first_rect.height).round() as i64,
        )
        .unwrap();
    check
        .set_integer_property(
            "sizeH",
            first_rect.width.min(first_rect.height).round() as i64,
        )
        .unwrap();
    sized.add_stage(check).unwrap();
    let output = run(&sized, source.clone());
    assert_eq!(
        output.result("check").unwrap().rotated_rect(),
        Some(&first_rect)
    );

    sized
        .stage_mut("check")
        .unwrap()
        .set_integer_property("sizeW", 40)
        .unwrap();
    sized
        .stage_mut("check")
        .unwrap()
        .set_integer_property("sizeH", 40)
        .unwrap();
    let output = run(&sized, source);
    assert!(output.result("check").is_none());

    let mut bad_dilate = CvPipeline::new();
    bad_dilate
        .add_stage(stage("DilateModel", "dilate"))
        .unwrap();
    let error = execute_pipeline(&bad_dilate, two_rectangles()).unwrap_err();
    assert!(format!("{error:#}").contains("Stage name for model must be specified."));
}

#[test]
fn converts_circles_to_points_and_orients_and_draws_rotated_rects() {
    let mut circle_image = solid(11, 11, [0, 0, 0]);
    fill_rect(&mut circle_image, 4, 4, 6, 6, [255, 255, 255]);
    let mut circles = CvPipeline::new();
    let mut gray = stage("ConvertColor", "gray");
    gray.set_string_property("conversion", "Bgr2Gray").unwrap();
    circles.add_stage(gray).unwrap();
    let mut enclosing = stage("MinEnclosingCircle", "circle");
    enclosing.set_integer_property("thresholdMin", 200).unwrap();
    enclosing.set_integer_property("thresholdMax", 255).unwrap();
    circles.add_stage(enclosing).unwrap();
    let mut points = stage("ConvertModelToPoints", "points");
    points
        .set_string_property("modelStageName", "circle")
        .unwrap();
    circles.add_stage(points).unwrap();
    let output = run(&circles, circle_image);
    let found_circle = output.result("circle").unwrap().circles().unwrap()[0];
    let found_points = output.result("points").unwrap().points().unwrap();
    assert_eq!(found_points.len(), 1);
    assert!((found_points[0].x - found_circle.x).abs() < 1e-9);
    assert!((found_points[0].y - found_circle.y).abs() < 1e-9);

    let source = two_rectangles();
    let mut oriented = CvPipeline::new();
    oriented
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut rects = stage("MinAreaRectContours", "rects");
    rects
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    oriented.add_stage(rects).unwrap();
    for name in ["landscape", "portrait"] {
        let mut orient = stage("OrientRotatedRects", name);
        orient
            .set_string_property("rotatedRectsStageName", "rects")
            .unwrap();
        orient
            .set_string_property(
                "orientation",
                if name == "landscape" {
                    "Landscape"
                } else {
                    "Portrait"
                },
            )
            .unwrap();
        oriented.add_stage(orient).unwrap();
    }
    let mut snap = stage("OrientRotatedRects", "snap");
    snap.set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    snap.set_string_property("orientation", "SnapToAngle")
        .unwrap();
    snap.set_integer_property("snapAngle", 90).unwrap();
    oriented.add_stage(snap).unwrap();
    let mut draw = stage("DrawRotatedRects", "draw");
    draw.set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    draw.set_color_property("color", [255, 0, 0, 255]).unwrap();
    draw.set_integer_property("thickness", 1).unwrap();
    draw.set_boolean_property("drawRectCenter", true).unwrap();
    draw.set_integer_property("rectCenterRadius", 1).unwrap();
    draw.set_boolean_property("showOrientation", true).unwrap();
    oriented.add_stage(draw).unwrap();

    let output = run(&oriented, source);
    let landscape = output.result("landscape").unwrap().rotated_rects().unwrap();
    assert_eq!(landscape.len(), 2);
    assert!(landscape.iter().all(|rect| rect.width >= rect.height));
    let portrait = output.result("portrait").unwrap().rotated_rects().unwrap();
    assert_eq!(portrait.len(), 2);
    assert!(portrait.iter().all(|rect| rect.height >= rect.width));
    let snapped = output.result("snap").unwrap().rotated_rects().unwrap();
    assert_eq!(snapped.len(), 2);
    assert!(snapped.iter().all(|rect| rect.angle.is_finite()));
    let drawn = output.result("draw").unwrap().rotated_rects().unwrap();
    assert_eq!(drawn.len(), 2);
    let red = output
        .image
        .pixels()
        .filter(|pixel| pixel.0 == [255, 0, 0])
        .count();
    assert!(
        red > 10,
        "expected drawn rotated rectangles, got {red} red pixels"
    );

    let mut missing = CvPipeline::new();
    missing
        .add_stage(stage("DrawRotatedRects", "draw"))
        .unwrap();
    let error = execute_pipeline(&missing, two_rectangles()).unwrap_err();
    assert!(format!("{error:#}").contains("rotatedRectsStageName must be specified."));

    for class in [
        "org.openpnp.vision.pipeline.stages.ImageWrite",
        "org.openpnp.vision.pipeline.stages.MinEnclosingCircle",
        "org.openpnp.vision.pipeline.stages.MinAreaRectContours",
        "org.openpnp.vision.pipeline.stages.ConvertModelToPoints",
        "org.openpnp.vision.pipeline.stages.DilateModel",
        "org.openpnp.vision.pipeline.stages.SelectSingleRect",
        "org.openpnp.vision.pipeline.stages.SizeCheck",
        "org.openpnp.vision.pipeline.stages.OrientRotatedRects",
        "org.openpnp.vision.pipeline.stages.DrawRotatedRects",
    ] {
        assert!(is_stage_executable(class), "{class}");
    }
}
