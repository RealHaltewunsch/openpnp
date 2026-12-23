use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage};
use openpnp::vision::pipeline_exec::{execute_pipeline, is_stage_executable};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn run(pipeline: &CvPipeline, image: RgbImage) -> RgbImage {
    execute_pipeline(pipeline, image).unwrap().image
}

fn solid(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(width, height, Rgb(color))
}

fn rgb_row(pixels: &[[u8; 3]]) -> RgbImage {
    RgbImage::from_fn(pixels.len() as u32, 1, |x, _| Rgb(pixels[x as usize]))
}

fn edge_image() -> RgbImage {
    RgbImage::from_fn(4, 4, |x, _| {
        if x < 2 {
            Rgb([0, 0, 0])
        } else {
            Rgb([255, 255, 255])
        }
    })
}

#[test]
fn masks_hsv_ranges_with_wrap_binary_and_legacy_invert() {
    // MaskHsv reads the working image as HSV channels, like the Java stage.
    let colors = [[0, 255, 255], [85, 255, 255], [170, 255, 255]];
    let source = rgb_row(&colors);

    let mut wrapped = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hueMin", 160).unwrap();
    mask.set_integer_property("hueMax", 20).unwrap();
    mask.set_boolean_property("invert", false).unwrap();
    wrapped.add_stage(mask).unwrap();
    let output = run(&wrapped, source.clone());
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]); // red hue 0 is in wrapped range
    assert_eq!(output.get_pixel(1, 0).0, [85, 255, 255]); // green hue 85 is outside
    assert_eq!(output.get_pixel(2, 0).0, [0, 0, 0]); // blue hue 170 is in wrapped range

    let mut binary = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hueMin", 160).unwrap();
    mask.set_integer_property("hueMax", 20).unwrap();
    mask.set_boolean_property("invert", false).unwrap();
    mask.set_boolean_property("binaryMask", true).unwrap();
    binary.add_stage(mask).unwrap();
    let output = run(&binary, source.clone());
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(1, 0).0, [255, 255, 255]);
    assert_eq!(output.get_pixel(2, 0).0, [0, 0, 0]);

    let mut inverted = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hueMin", 160).unwrap();
    mask.set_integer_property("hueMax", 20).unwrap();
    mask.set_boolean_property("invert", true).unwrap();
    inverted.add_stage(mask).unwrap();
    let output = run(&inverted, source.clone());
    assert_eq!(output.get_pixel(0, 0).0, [0, 255, 255]);
    assert_eq!(output.get_pixel(1, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(2, 0).0, [170, 255, 255]);

    // Old-format stage without invert swaps an inverted hue range and sets invert.
    let mut legacy = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hue-min", 100).unwrap();
    mask.set_integer_property("hue-max", 20).unwrap();
    legacy.add_stage(mask).unwrap();
    let output = run(&legacy, source.clone());
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(1, 0).0, [85, 255, 255]);
    assert_eq!(output.get_pixel(2, 0).0, [0, 0, 0]);

    // Kebab-case XML properties are accepted and saturation/value limits apply.
    let mut saturated = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hue-min", 0).unwrap();
    mask.set_integer_property("hue-max", 255).unwrap();
    mask.set_integer_property("saturation-min", 200).unwrap();
    mask.set_integer_property("saturation-max", 255).unwrap();
    mask.set_integer_property("value-min", 0).unwrap();
    mask.set_integer_property("value-max", 255).unwrap();
    saturated.add_stage(mask).unwrap();
    let output = run(
        &saturated,
        rgb_row(&[[0, 255, 255], [85, 255, 255], [0, 0, 128], [0, 0, 255]]),
    );
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]); // saturated red masked
    assert_eq!(output.get_pixel(1, 0).0, [0, 0, 0]); // saturated green masked
    assert_eq!(output.get_pixel(2, 0).0, [0, 0, 128]); // gray saturation 0 kept
    assert_eq!(output.get_pixel(3, 0).0, [0, 0, 255]); // white saturation 0 kept
}

#[test]
fn mask_rectangle_keeps_center_or_inverts() {
    let source = solid(5, 5, [10, 20, 30]);
    let mut pipeline = CvPipeline::new();
    let mut mask = stage("MaskRectangle", "mask");
    mask.set_integer_property("width", 3).unwrap();
    mask.set_integer_property("height", 3).unwrap();
    pipeline.add_stage(mask).unwrap();
    let output = run(&pipeline, source.clone());
    for y in 0..5 {
        for x in 0..5 {
            let expected = if (1..=3).contains(&x) && (1..=3).contains(&y) {
                [10, 20, 30]
            } else {
                [0, 0, 0]
            };
            assert_eq!(output.get_pixel(x, y).0, expected, "pixel ({x},{y})");
        }
    }

    let mut zero = CvPipeline::new();
    let mut mask = stage("MaskRectangle", "mask");
    mask.set_integer_property("width", 0).unwrap();
    mask.set_integer_property("height", 0).unwrap();
    zero.add_stage(mask).unwrap();
    assert_eq!(run(&zero, source.clone()), solid(5, 5, [0, 0, 0]));

    // Java inverts the mask when width * height is negative.
    let mut inverted = CvPipeline::new();
    let mut mask = stage("MaskRectangle", "mask");
    mask.set_integer_property("width", 3).unwrap();
    mask.set_integer_property("height", -3).unwrap();
    inverted.add_stage(mask).unwrap();
    let output = run(&inverted, source);
    assert_eq!(output.get_pixel(0, 0).0, [10, 20, 30]);
    assert_eq!(output.get_pixel(2, 2).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(4, 4).0, [10, 20, 30]);
}

#[test]
fn equalizes_selected_channels_and_gray_histograms() {
    let source = RgbImage::from_fn(4, 1, |x, _| {
        let red = [0u8, 30, 80, 255][x as usize];
        let green = [10u8, 20, 30, 40][x as usize];
        let blue = [50u8, 60, 70, 80][x as usize];
        Rgb([red, green, blue])
    });
    let mut pipeline = CvPipeline::new();
    let mut equalize = stage("HistogramEqualize", "equalize");
    equalize
        .set_string_property("channelsToEqualize", "First")
        .unwrap();
    pipeline.add_stage(equalize).unwrap();
    let output = run(&pipeline, source.clone());
    // Java selects OpenCV BGR channel 0 for "First", i.e. the blue channel.
    for (x, expected_blue) in [0u8, 85, 170, 255].into_iter().enumerate() {
        assert_eq!(
            output.get_pixel(x as u32, 0).0[0],
            source.get_pixel(x as u32, 0).0[0]
        );
        assert_eq!(
            output.get_pixel(x as u32, 0).0[1],
            source.get_pixel(x as u32, 0).0[1]
        );
        assert_eq!(output.get_pixel(x as u32, 0).0[2], expected_blue);
    }

    // The saved kebab-case XML property name selects the second channel only.
    let mut second = CvPipeline::new();
    let mut equalize = stage("HistogramEqualize", "equalize");
    equalize
        .set_string_property("channels-to-equalize", "Second")
        .unwrap();
    second.add_stage(equalize).unwrap();
    let output = run(&second, source.clone());
    assert_eq!(
        output.pixels().map(|pixel| pixel.0[0]).collect::<Vec<_>>(),
        [0, 30, 80, 255]
    );
    assert_eq!(
        output.pixels().map(|pixel| pixel.0[1]).collect::<Vec<_>>(),
        [0, 85, 170, 255]
    );
    assert_eq!(
        output.pixels().map(|pixel| pixel.0[2]).collect::<Vec<_>>(),
        [50, 60, 70, 80]
    );

    let mut gray = CvPipeline::new();
    gray.add_stage(stage("ConvertColor", "gray")).unwrap();
    gray.add_stage(stage("HistogramEqualize", "equalize"))
        .unwrap();
    let gray_source = rgb_row(&[[0, 0, 0], [30, 30, 30], [80, 80, 80], [255, 255, 255]]);
    let output = run(&gray, gray_source);
    for (x, expected) in [0u8, 85, 170, 255].into_iter().enumerate() {
        assert_eq!(
            output.get_pixel(x as u32, 0).0,
            [expected, expected, expected]
        );
    }
}

#[test]
fn detects_edges_with_roberts_cross_and_laplacian() {
    let mut roberts = CvPipeline::new();
    roberts
        .add_stage(stage("DetectEdgesRobertsCross", "edges"))
        .unwrap();
    let output = run(&roberts, edge_image());
    for y in 0..4 {
        // OpenCV filter2D uses anchor (1, 1) for the 2x2 kernels, so the
        // step between columns 1 and 2 is reported in column 2.
        assert_eq!(output.get_pixel(0, y).0, [0, 0, 0]);
        assert_eq!(output.get_pixel(1, y).0, [0, 0, 0]);
        assert_eq!(output.get_pixel(2, y).0, [255, 255, 255]);
        assert_eq!(output.get_pixel(3, y).0, [0, 0, 0]);
    }

    let mut laplacian = CvPipeline::new();
    laplacian
        .add_stage(stage("DetectEdgesLaplacian", "edges"))
        .unwrap();
    let output = run(&laplacian, edge_image());
    for y in 0..4 {
        assert_eq!(output.get_pixel(0, y).0, [0, 0, 0]);
        assert_eq!(output.get_pixel(1, y).0, [255, 255, 255]);
        assert_eq!(output.get_pixel(2, y).0, [0, 0, 0]);
        assert_eq!(output.get_pixel(3, y).0, [0, 0, 0]);
    }

    assert_eq!(
        run(&roberts, solid(3, 3, [123, 45, 67])),
        solid(3, 3, [0, 0, 0])
    );
    assert_eq!(
        run(&laplacian, solid(3, 3, [123, 45, 67])),
        solid(3, 3, [0, 0, 0])
    );
    for class in [
        "org.openpnp.vision.pipeline.stages.MaskHsv",
        "org.openpnp.vision.pipeline.stages.MaskRectangle",
        "org.openpnp.vision.pipeline.stages.HistogramEqualize",
        "org.openpnp.vision.pipeline.stages.DetectEdgesRobertsCross",
        "org.openpnp.vision.pipeline.stages.DetectEdgesLaplacian",
    ] {
        assert!(is_stage_executable(class), "{class}");
    }
}

#[test]
fn masks_hsv_auto_adjusts_histogram_and_soft_edge_blends() {
    let source = rgb_row(&[[0, 255, 255], [0, 255, 255], [0, 255, 255], [85, 255, 255]]);

    let mut auto = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_boolean_property("auto", true).unwrap();
    mask.set_number_property("fractionToMask", 0.5).unwrap();
    auto.add_stage(mask).unwrap();
    let output = run(&auto, source.clone());
    for x in 0..3 {
        assert_eq!(output.get_pixel(x, 0).0, [0, 0, 0], "red {x}");
    }
    assert_eq!(output.get_pixel(3, 0).0, [85, 255, 255]);

    let soft_source = rgb_row(&[[0, 255, 255], [85, 255, 255]]);
    let mut binary = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hue-min", 0).unwrap();
    mask.set_integer_property("hue-max", 0).unwrap();
    mask.set_integer_property("soft-edge", 100).unwrap();
    mask.set_boolean_property("binaryMask", true).unwrap();
    binary.add_stage(mask).unwrap();
    let output = run(&binary, soft_source.clone());
    assert_eq!(output.get_pixel(0, 0).0, [0, 0, 0]);
    let edge = output.get_pixel(1, 0).0[0];
    assert!((240..=245).contains(&edge), "soft edge mask {edge}");

    let mut factor = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_integer_property("hue-min", 0).unwrap();
    mask.set_integer_property("hue-max", 0).unwrap();
    mask.set_integer_property("soft-edge", 100).unwrap();
    mask.set_number_property("softFactor", 0.5).unwrap();
    factor.add_stage(mask).unwrap();
    let output = run(&factor, soft_source);
    let red = output.get_pixel(0, 0).0;
    assert!((126..=128).contains(&red[1]), "dimmed red {red:?}");
    assert_eq!(red[0], 0);
    let green = output.get_pixel(1, 0).0;
    assert!((245..=250).contains(&green[2]), "soft green {green:?}");
}

#[test]
fn skips_disabled_new_stages_and_reports_invalid_properties() {
    let source = solid(2, 2, [10, 20, 30]);

    let mut disabled = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_boolean_property("auto", true).unwrap();
    mask.enabled = false;
    disabled.add_stage(mask).unwrap();
    let output = execute_pipeline(&disabled, source.clone()).unwrap();
    assert!(output.completed_stages.is_empty());
    assert_eq!(output.skipped_stages, ["mask"]);
    assert_eq!(output.image, source);

    let cases = [
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut mask = stage("MaskHsv", "mask");
                mask.set_integer_property("soft-edge", -1).unwrap();
                pipeline.add_stage(mask).unwrap();
                pipeline
            },
            "softEdge must not be negative",
        ),
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut mask = stage("MaskHsv", "mask");
                mask.set_integer_property("hue-min", 300).unwrap();
                pipeline.add_stage(mask).unwrap();
                pipeline
            },
            "hueMin must be between 0 and 255",
        ),
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut mask = stage("MaskHsv", "mask");
                mask.set_string_property("hueMin", "red").unwrap();
                pipeline.add_stage(mask).unwrap();
                pipeline
            },
            "must be an integer",
        ),
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut mask = stage("MaskHsv", "mask");
                mask.set_integer_property("propertyName", 1).unwrap();
                pipeline.add_stage(mask).unwrap();
                pipeline
            },
            "must be a string",
        ),
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut equalize = stage("HistogramEqualize", "equalize");
                equalize
                    .set_string_property("channelsToEqualize", "Fourth")
                    .unwrap();
                pipeline.add_stage(equalize).unwrap();
                pipeline
            },
            "channelsToEqualize",
        ),
        (
            {
                let mut pipeline = CvPipeline::new();
                let mut mask = stage("MaskRectangle", "mask");
                mask.set_string_property("width", "wide").unwrap();
                pipeline.add_stage(mask).unwrap();
                pipeline
            },
            "must be an integer",
        ),
    ];
    for (pipeline, expected) in cases {
        let error = execute_pipeline(&pipeline, source.clone()).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "expected {expected:?}, got {message}"
        );
    }
}

#[test]
fn min_area_rect_uses_opencv_raw_angle_representation() {
    let cases = [
        ("square", 2, 2, 9, 9, 7.0, 7.0, 90.0),
        ("wide", 2, 2, 15, 6, 13.0, 4.0, 0.0),
        ("tall", 2, 2, 6, 15, 13.0, 4.0, 90.0),
    ];
    for (label, x0, y0, x1, y1, expected_width, expected_height, expected_angle) in cases {
        let mut source = solid(20, 20, [0, 0, 0]);
        for y in y0..=y1 {
            for x in x0..=x1 {
                source.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        let mut pipeline = CvPipeline::new();
        pipeline
            .add_stage(stage("FindContours", "contours"))
            .unwrap();
        let mut rects = stage("MinAreaRectContours", "rects");
        rects
            .set_string_property("contoursStageName", "contours")
            .unwrap();
        pipeline.add_stage(rects).unwrap();
        let mut keypoints = stage("ConvertModelToKeyPoints", "keypoints");
        keypoints
            .set_string_property("modelStageName", "rects")
            .unwrap();
        pipeline.add_stage(keypoints).unwrap();

        let output = execute_pipeline(&pipeline, source).unwrap();
        let rect = &output.result("rects").unwrap().rotated_rects().unwrap()[0];
        assert_eq!(
            (rect.width, rect.height, rect.angle),
            (expected_width, expected_height, expected_angle),
            "{label}: {rect:?}"
        );
        let keypoint = &output.result("keypoints").unwrap().key_points().unwrap()[0];
        assert_eq!(keypoint.angle, expected_angle, "{label}: {keypoint:?}");
    }
}
