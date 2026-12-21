use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage};
use openpnp::vision::pipeline_exec::{
    EXECUTABLE_STAGE_CLASSES, execute_pipeline, is_stage_executable,
};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn run(pipeline: &CvPipeline, image: RgbImage) -> RgbImage {
    execute_pipeline(pipeline, image).unwrap().image
}

fn solid(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(width, height, Rgb(color))
}

#[test]
fn converts_to_gray_and_thresholds_color_frames() {
    let mut image = RgbImage::new(3, 1);
    image.put_pixel(0, 0, Rgb([255, 0, 0]));
    image.put_pixel(1, 0, Rgb([0, 255, 0]));
    image.put_pixel(2, 0, Rgb([0, 0, 255]));

    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(stage("ConvertColor", "gray")).unwrap();
    let mut binary = stage("Threshold", "binary");
    binary.set_integer_property("threshold", 50).unwrap();
    pipeline.add_stage(binary).unwrap();

    let output = execute_pipeline(&pipeline, image.clone()).unwrap();
    assert_eq!(output.completed_stages, ["gray", "binary"]);
    assert!(output.skipped_stages.is_empty());
    assert_eq!(output.image.get_pixel(0, 0).0, [255, 255, 255]); // red luminance 76
    assert_eq!(output.image.get_pixel(1, 0).0, [255, 255, 255]); // green luminance 150
    assert_eq!(output.image.get_pixel(2, 0).0, [0, 0, 0]); // blue luminance 29

    // Otsu selects a threshold between the two flat populations.
    let mut bimodal = solid(4, 1, [10, 10, 10]);
    bimodal.put_pixel(2, 0, Rgb([240, 240, 240]));
    bimodal.put_pixel(3, 0, Rgb([240, 240, 240]));
    let mut otsu = CvPipeline::new();
    let mut threshold = stage("Threshold", "auto");
    threshold.set_boolean_property("auto", true).unwrap();
    otsu.add_stage(threshold).unwrap();
    let output = run(&otsu, bimodal);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(2, 0).0, [255, 255, 255]);

    let mut inverted = CvPipeline::new();
    inverted.add_stage(stage("ConvertColor", "gray")).unwrap();
    let mut threshold = stage("Threshold", "inverted");
    threshold.set_integer_property("threshold", 50).unwrap();
    threshold.set_boolean_property("invert", true).unwrap();
    inverted.add_stage(threshold).unwrap();
    let output = run(&inverted, image);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(2, 0).0, [255, 255, 255]);
}

#[test]
fn threshold_handles_extreme_values_and_large_odd_kernels() {
    let source = solid(2, 2, [10, 20, 30]);
    for (threshold, expected) in [(-1, [255, 255, 255]), (300, [0, 0, 0])] {
        let mut pipeline = CvPipeline::new();
        let mut binary = stage("Threshold", "binary");
        binary.set_integer_property("threshold", threshold).unwrap();
        pipeline.add_stage(binary).unwrap();
        assert_eq!(run(&pipeline, source.clone()), solid(2, 2, expected));
    }

    let small = solid(3, 3, [50, 60, 70]);
    let mut adaptive = CvPipeline::new();
    let mut stage_adaptive = stage("ThresholdAdaptive", "adaptive");
    stage_adaptive
        .set_integer_property("blockSize", 103)
        .unwrap();
    stage_adaptive.set_integer_property("cParm", 0).unwrap();
    adaptive.add_stage(stage_adaptive).unwrap();
    assert_eq!(run(&adaptive, small.clone()), solid(3, 3, [0, 0, 0]));

    let mut gaussian = CvPipeline::new();
    let mut stage_gaussian = stage("BlurGaussian", "blur");
    stage_gaussian
        .set_integer_property("kernelSize", 103)
        .unwrap();
    gaussian.add_stage(stage_gaussian).unwrap();
    assert_eq!(run(&gaussian, small.clone()), small);

    let mut median = CvPipeline::new();
    let mut stage_median = stage("BlurMedian", "median");
    stage_median.set_integer_property("kernelSize", 33).unwrap();
    median.add_stage(stage_median).unwrap();
    assert_eq!(run(&median, small.clone()), small);

    let mut invalid = CvPipeline::new();
    let mut stage_median = stage("BlurMedian", "median");
    stage_median.set_integer_property("kernelSize", 32).unwrap();
    invalid.add_stage(stage_median).unwrap();
    let error = execute_pipeline(&invalid, small).unwrap_err();
    assert!(format!("{error:#}").contains("kernelSize must be an odd integer"));
}

#[test]
fn adaptive_threshold_uses_local_neighborhood_mean_and_gaussian() {
    let mut image = solid(3, 3, [0, 0, 0]);
    image.put_pixel(1, 1, Rgb([255, 255, 255]));

    for method in ["Mean", "Gaussian"] {
        let mut pipeline = CvPipeline::new();
        let mut adaptive = stage("ThresholdAdaptive", "adaptive");
        adaptive
            .set_string_property("adaptiveMethod", method)
            .unwrap();
        adaptive.set_integer_property("blockSize", 3).unwrap();
        adaptive.set_integer_property("cParm", 10).unwrap();
        pipeline.add_stage(adaptive).unwrap();
        let output = run(&pipeline, image.clone());
        assert_eq!(output.get_pixel(1, 1).0, [255, 255, 255], "{method} center");
        assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0], "{method} corner");
    }
}

#[test]
fn gaussian_and_median_blur_handle_edges_and_impulses() {
    let uniform = solid(3, 3, [50, 90, 130]);
    let mut pipeline = CvPipeline::new();
    let mut gaussian = stage("BlurGaussian", "blur");
    gaussian.set_integer_property("kernelSize", 3).unwrap();
    pipeline.add_stage(gaussian).unwrap();
    assert_eq!(run(&pipeline, uniform), solid(3, 3, [50, 90, 130]));

    let mut impulse = solid(3, 3, [0, 0, 0]);
    impulse.put_pixel(1, 1, Rgb([255, 0, 0]));
    let output = run(&pipeline, impulse.clone());
    let center = output.get_pixel(1, 1).0[0];
    let corner = output.get_pixel(0, 0).0[0];
    assert!((60..=75).contains(&center), "center {center}");
    assert!((5..=15).contains(&corner), "corner {corner}");

    let mut median = CvPipeline::new();
    let mut blur = stage("BlurMedian", "median");
    blur.set_integer_property("kernelSize", 3).unwrap();
    median.add_stage(blur).unwrap();
    assert_eq!(run(&median, impulse), solid(3, 3, [0, 0, 0]));
}

#[test]
fn mask_circle_and_polygon_apply_colors_and_inversion() {
    let white = solid(5, 5, [255, 255, 255]);
    let mut circle = CvPipeline::new();
    let mut mask = stage("MaskCircle", "circle");
    mask.set_integer_property("diameter", 2).unwrap();
    circle.add_stage(mask).unwrap();
    let output = run(&circle, white.clone());
    assert_eq!(output.get_pixel(2, 2).0, [255, 255, 255]);
    assert_eq!(output.get_pixel(1, 2).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);

    let mut inverted = CvPipeline::new();
    let mut mask = stage("MaskCircle", "circle");
    mask.set_integer_property("diameter", -2).unwrap();
    inverted.add_stage(mask).unwrap();
    let output = run(&inverted, white.clone());
    assert_eq!(output.get_pixel(2, 2).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(0, 0).0, [255, 255, 255]);

    let mut zero = CvPipeline::new();
    let mut mask = stage("MaskCircle", "circle");
    mask.set_integer_property("diameter", 0).unwrap();
    zero.add_stage(mask).unwrap();
    assert_eq!(run(&zero, white.clone()), solid(5, 5, [0, 0, 0]));

    let base = solid(5, 5, [10, 20, 30]);
    let mut polygon = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "polygon");
    mask.set_string_property("shapes", "2,2:1").unwrap();
    mask.set_color_property("color", [255, 0, 255, 255])
        .unwrap();
    polygon.add_stage(mask).unwrap();
    let output = run(&polygon, base.clone());
    assert_eq!(output.get_pixel(2, 2).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(1, 2).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(0, 0).0, [255, 0, 255]);

    let mut rectangle = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "rect");
    mask.set_string_property("shapes", "2,2:2,2").unwrap();
    rectangle.add_stage(mask).unwrap();
    let output = run(&rectangle, base.clone());
    assert_eq!(output.get_pixel(1, 1).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(3, 3).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);

    let mut triangle = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "poly");
    mask.set_string_property("shapes", "0,0:4,0:2,4").unwrap();
    mask.set_boolean_property("inverted", true).unwrap();
    triangle.add_stage(mask).unwrap();
    let output = run(&triangle, base);
    assert_eq!(output.get_pixel(2, 1).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(4, 4).0, [10, 20, 30]);
}

#[test]
fn set_color_normalize_and_center_mark_follow_saved_properties() {
    let mut fill = CvPipeline::new();
    let mut set = stage("SetColor", "fill");
    set.set_color_property("color", [10, 20, 30, 255]).unwrap();
    fill.add_stage(set).unwrap();
    assert_eq!(run(&fill, RgbImage::new(2, 2)), solid(2, 2, [10, 20, 30]));

    let mut normalize = CvPipeline::new();
    normalize
        .add_stage(stage("Normalize", "normalize"))
        .unwrap();
    let mut pixels = RgbImage::new(2, 1);
    pixels.put_pixel(0, 0, Rgb([1, 1, 2]));
    pixels.put_pixel(1, 0, Rgb([0, 0, 0]));
    let output = run(&normalize, pixels);
    assert_eq!(output.get_pixel(0, 0).0, [64, 64, 128]);
    assert_eq!(output.get_pixel(1, 0).0, [0, 0, 0]);

    let mut gray = CvPipeline::new();
    gray.add_stage(stage("ConvertColor", "gray")).unwrap();
    gray.add_stage(stage("Normalize", "normalize")).unwrap();
    let mut pixels = RgbImage::new(2, 1);
    pixels.put_pixel(0, 0, Rgb([0, 0, 0]));
    pixels.put_pixel(1, 0, Rgb([100, 200, 50]));
    let output = run(&gray, pixels);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(1, 0).0, [255, 255, 255]);

    let mut mark = CvPipeline::new();
    let mut center = stage("DrawImageCenter", "center");
    center
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    center.set_integer_property("size", 4).unwrap();
    center.set_integer_property("thickness", 1).unwrap();
    mark.add_stage(center).unwrap();
    let output = run(&mark, solid(5, 5, [0, 0, 0]));
    assert_eq!(output.get_pixel(2, 2).0, [255, 0, 0]);
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);

    let mut hidden = CvPipeline::new();
    let mut center = stage("DrawImageCenter", "center");
    center
        .set_boolean_property("showImageCenter", false)
        .unwrap();
    center
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    hidden.add_stage(center).unwrap();
    assert_eq!(run(&hidden, solid(5, 5, [0, 0, 0])), solid(5, 5, [0, 0, 0]));
}

#[test]
fn mask_polygon_skips_malformed_shapes_and_honors_negative_rectangles() {
    let base = solid(5, 5, [10, 20, 30]);
    let mut pipeline = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "polygon");
    mask.set_string_property("shapes", "bad; 2,2:1; 1,1:2,x")
        .unwrap();
    mask.set_color_property("color", [255, 0, 255, 255])
        .unwrap();
    pipeline.add_stage(mask).unwrap();
    let output = run(&pipeline, base.clone());
    assert_eq!(output.get_pixel(2, 2).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(1, 2).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(0, 0).0, [255, 0, 255]);

    let mut invalid_only = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "polygon");
    mask.set_string_property("shapes", "not-a-shape").unwrap();
    mask.set_color_property("color", [255, 0, 255, 255])
        .unwrap();
    invalid_only.add_stage(mask).unwrap();
    assert_eq!(run(&invalid_only, base.clone()), solid(5, 5, [255, 0, 255]));

    let mut negative = CvPipeline::new();
    let mut mask = stage("MaskPolygon", "polygon");
    mask.set_string_property("shapes", "2,2:-2,2").unwrap();
    mask.set_color_property("color", [255, 0, 255, 255])
        .unwrap();
    negative.add_stage(mask).unwrap();
    let output = run(&negative, base);
    for y in 1..=3 {
        for x in 1..=3 {
            assert_eq!(output.get_pixel(x, y).0, [10, 20, 30], "pixel ({x},{y})");
        }
    }
    assert_eq!(output.get_pixel(0, 0).0, [255, 0, 255]);
}

#[test]
fn draw_image_center_handles_negative_size_and_even_thickness() {
    let mut positive = CvPipeline::new();
    let mut center = stage("DrawImageCenter", "center");
    center.set_integer_property("size", 4).unwrap();
    center.set_integer_property("thickness", 1).unwrap();
    center
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    positive.add_stage(center).unwrap();
    let output = run(&positive, solid(5, 5, [0, 0, 0]));
    for x in 0..5 {
        assert_eq!(output.get_pixel(x, 2).0, [255, 0, 0]);
    }

    let mut negative = CvPipeline::new();
    let mut center = stage("DrawImageCenter", "center");
    center.set_integer_property("size", -4).unwrap();
    center.set_integer_property("thickness", 1).unwrap();
    center
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    negative.add_stage(center).unwrap();
    assert_eq!(run(&negative, solid(5, 5, [0, 0, 0])), output);

    let mut even = CvPipeline::new();
    let mut center = stage("DrawImageCenter", "center");
    center.set_integer_property("size", 4).unwrap();
    center.set_integer_property("thickness", 2).unwrap();
    center
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    even.add_stage(center).unwrap();
    let output = run(&even, solid(5, 5, [0, 0, 0]));
    let red = output
        .pixels()
        .filter(|pixel| pixel.0 == [255, 0, 0])
        .count();
    let single = run(&positive, solid(5, 5, [0, 0, 0]))
        .pixels()
        .filter(|pixel| pixel.0 == [255, 0, 0])
        .count();
    assert!(red > single, "thickness 2 should draw a wider mark");
}

#[test]
fn rotate_disabled_stages_and_error_paths_are_explicit() {
    let mut rotated = CvPipeline::new();
    let mut rotate = stage("Rotate", "rotate");
    rotate.set_number_property("degrees", 90.0).unwrap();
    rotated.add_stage(rotate).unwrap();
    let source = RgbImage::from_fn(3, 1, |x, _| Rgb([(x * 100) as u8, 0, 0]));
    let output = run(&rotated, source.clone());
    assert!(output.width() >= 2 && output.height() >= 3);
    assert!(!output.as_raw().is_empty());

    let mut zero = CvPipeline::new();
    let mut rotate = stage("Rotate", "rotate");
    rotate.set_number_property("degrees", 0.0).unwrap();
    zero.add_stage(rotate).unwrap();
    assert_eq!(run(&zero, source.clone()), source);

    let mut disabled = CvPipeline::new();
    disabled
        .add_stage(stage(
            "org.openpnp.vision.pipeline.stages.ScriptRun",
            "script",
        ))
        .unwrap();
    disabled.stage_mut("script").unwrap().enabled = false;
    let output = execute_pipeline(&disabled, source.clone()).unwrap();
    assert!(output.completed_stages.is_empty());
    assert_eq!(output.skipped_stages, ["script"]);
    assert_eq!(output.image, source);

    let mut unsupported = CvPipeline::new();
    unsupported
        .add_stage(stage(
            "org.openpnp.vision.pipeline.stages.ScriptRun",
            "script",
        ))
        .unwrap();
    let error = execute_pipeline(&unsupported, source.clone()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("ScriptRun"), "{message}");
    assert!(message.contains("not ported"), "{message}");

    let mut unknown = CvPipeline::new();
    unknown
        .add_stage(stage("example.CustomStage", "custom"))
        .unwrap();
    let error = execute_pipeline(&unknown, source.clone()).unwrap_err();
    assert!(format!("{error:#}").contains("unknown stage class"));

    let mut bad_kernel = CvPipeline::new();
    let mut blur = stage("BlurGaussian", "blur");
    blur.set_integer_property("kernelSize", 4).unwrap();
    bad_kernel.add_stage(blur).unwrap();
    let error = execute_pipeline(&bad_kernel, source.clone()).unwrap_err();
    assert!(format!("{error:#}").contains("kernelSize must be an odd integer"));

    let mut bad_conversion = CvPipeline::new();
    let mut convert = stage("ConvertColor", "hsv");
    convert
        .set_string_property("conversion", "Bgr2Hsv")
        .unwrap();
    bad_conversion.add_stage(convert).unwrap();
    let error = execute_pipeline(&bad_conversion, source).unwrap_err();
    assert!(format!("{error:#}").contains("Bgr2Hsv"));
    assert!(format!("{error:#}").contains("not ported"));

    assert!(
        EXECUTABLE_STAGE_CLASSES
            .iter()
            .all(|class| is_stage_executable(class))
    );
    assert!(!is_stage_executable(
        "org.openpnp.vision.pipeline.stages.DetectEdgesCanny"
    ));
}
