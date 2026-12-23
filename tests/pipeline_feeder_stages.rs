use std::fs;

use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage};
use openpnp::vision::pipeline::{execution_summary, validate_pipeline};
use openpnp::vision::pipeline_exec::{
    PipelineContext, execute_pipeline, execute_pipeline_with_context,
};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn push<'a>(pipeline: &'a mut CvPipeline, class_name: &str, name: &str) -> &'a mut CvStage {
    pipeline.add_stage(stage(class_name, name)).unwrap();
    pipeline.stage_mut(name).unwrap()
}

fn fill_rect(image: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            image.put_pixel(x, y, Rgb(color));
        }
    }
}

fn save_png(directory: &std::path::Path, name: &str, image: &RgbImage) -> std::path::PathBuf {
    let path = directory.join(name);
    image.save(&path).unwrap();
    path
}

#[test]
fn image_capture_image_recall_and_add_match_feeder_pipeline_semantics() {
    let mut source = RgbImage::from_pixel(8, 4, Rgb([150, 150, 150]));
    fill_rect(&mut source, 1, 0, 2, 3, [80, 80, 80]);
    fill_rect(&mut source, 3, 0, 4, 3, [255, 255, 255]);

    let mut pipeline = CvPipeline::new();
    push(&mut pipeline, "ImageCapture", "capture");
    push(&mut pipeline, "ConvertColor", "gray")
        .set_string_property("conversion", "Bgr2Gray")
        .unwrap();
    let highlights = push(&mut pipeline, "Threshold", "highlights");
    highlights.set_integer_property("threshold", 200).unwrap();
    highlights.set_boolean_property("auto", false).unwrap();
    let recall = push(&mut pipeline, "ImageRecall", "recall");
    recall
        .set_string_property("imageStageName", "gray")
        .unwrap();
    let lowlights = push(&mut pipeline, "Threshold", "lowlights");
    lowlights.set_integer_property("threshold", 120).unwrap();
    lowlights.set_boolean_property("auto", false).unwrap();
    lowlights.set_boolean_property("invert", true).unwrap();
    let add = push(&mut pipeline, "Add", "combined");
    add.set_string_property("firstStageName", "highlights")
        .unwrap();
    add.set_string_property("secondStageName", "lowlights")
        .unwrap();

    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    assert_eq!(output.image.dimensions(), (8, 4));
    assert_eq!(output.image.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(output.image.get_pixel(1, 0).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(3, 0).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(5, 0).0, [0, 0, 0]);

    let mut recall_pipeline = CvPipeline::new();
    push(&mut recall_pipeline, "ImageCapture", "capture");
    push(&mut recall_pipeline, "Threshold", "mask")
        .set_integer_property("threshold", 200)
        .unwrap();
    let recall = push(&mut recall_pipeline, "ImageRecall", "recall");
    recall
        .set_string_property("imageStageName", "capture")
        .unwrap();
    let recalled = execute_pipeline(&recall_pipeline, source.clone()).unwrap();
    assert_eq!(recalled.image, source);

    let mut subtract = CvPipeline::new();
    push(&mut subtract, "ImageCapture", "capture");
    let add = push(&mut subtract, "Add", "subtract");
    add.set_string_property("firstStageName", "capture")
        .unwrap();
    add.set_string_property("secondStageName", "capture")
        .unwrap();
    add.set_number_property("secondScalar", -1.0).unwrap();
    let output = execute_pipeline(&subtract, source).unwrap();
    // Java's Add scales with `new Scalar(abs(value))`, which only scales the
    // OpenCV channel 0 (blue) and zeroes the other channel factors. Subtract
    // therefore only clears the blue channel.
    assert_eq!(output.image.get_pixel(0, 0).0, [150, 150, 0]);
    assert_eq!(output.image.get_pixel(1, 0).0, [80, 80, 0]);
    assert_eq!(output.image.get_pixel(3, 0).0, [255, 255, 0]);
    assert!(output.image.pixels().all(|pixel| pixel.0[2] == 0));

    let mut duplicate = CvPipeline::new();
    let capture = push(&mut duplicate, "ImageCapture", "capture");
    capture.set_integer_property("count", 2).unwrap();
    let error = execute_pipeline(&duplicate, RgbImage::new(2, 2)).unwrap_err();
    assert!(format!("{error:#}").contains("multiple captured frames"));

    let mut negative = CvPipeline::new();
    push(&mut negative, "ImageCapture", "capture");
    let add = push(&mut negative, "Add", "add");
    add.set_string_property("firstStageName", "capture")
        .unwrap();
    add.set_string_property("secondStageName", "capture")
        .unwrap();
    add.set_number_property("firstScalar", -0.5).unwrap();
    let error = execute_pipeline(&negative, RgbImage::new(2, 2)).unwrap_err();
    assert!(format!("{error:#}").contains("firstScalar < 0"));
}

#[test]
fn image_read_debug_write_and_part_templates_use_context_and_files() {
    let directory = tempfile::tempdir().unwrap();
    let source = RgbImage::from_fn(5, 3, |x, y| Rgb([(x * 40) as u8, (y * 70) as u8, 9]));
    let image_path = save_png(directory.path(), "source.png", &source);

    let mut pipeline = CvPipeline::new();
    let read = push(&mut pipeline, "ImageRead", "read");
    read.set_string_property("file", image_path.to_str().unwrap())
        .unwrap();
    let output = execute_pipeline(&pipeline, RgbImage::new(1, 1)).unwrap();
    assert_eq!(output.image, source);

    let mut missing = CvPipeline::new();
    let read = push(&mut missing, "ImageRead", "read");
    read.set_string_property(
        "file",
        directory.path().join("missing.png").to_str().unwrap(),
    )
    .unwrap();
    let untouched = RgbImage::from_pixel(2, 2, Rgb([1, 2, 3]));
    let output = execute_pipeline(&missing, untouched.clone()).unwrap();
    assert_eq!(output.image, untouched);

    let mut captured = CvPipeline::new();
    let read = push(&mut captured, "ImageRead", "read");
    read.set_string_property("file", image_path.to_str().unwrap())
        .unwrap();
    read.set_boolean_property("handleAsCaptured", true).unwrap();
    let error = execute_pipeline(&captured, RgbImage::new(1, 1)).unwrap_err();
    assert!(format!("{error:#}").contains("handleAsCaptured"));

    let mut debug = CvPipeline::new();
    let write = push(&mut debug, "ImageWriteDebug", "debug");
    write.set_string_property("prefix", "dbg_").unwrap();
    write.set_string_property("suffix", ".png").unwrap();
    let no_context = execute_pipeline(&debug, source.clone()).unwrap();
    assert_eq!(no_context.image, source);
    let debug_dir = directory.path().join("debug");
    let context = PipelineContext {
        debug_directory: Some(debug_dir.clone()),
        ..PipelineContext::default()
    };
    execute_pipeline_with_context(&debug, source.clone(), &context).unwrap();
    let entries: Vec<_> = fs::read_dir(&debug_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].starts_with("dbg_"));
    assert!(entries[0].ends_with(".png"));

    let template_dir = directory.path().join("config");
    let templates = template_dir.join("templates");
    fs::create_dir_all(&templates).unwrap();
    let template_image = RgbImage::from_pixel(4, 6, Rgb([200, 100, 50]));
    template_image.save(templates.join("top-P1.png")).unwrap();
    let template_context = PipelineContext {
        configuration_directory: Some(template_dir.clone()),
        part_id: Some("P1".to_owned()),
        package_id: Some("PKG1".to_owned()),
        ..PipelineContext::default()
    };
    let mut read_template = CvPipeline::new();
    let read = push(&mut read_template, "ReadPartTemplateImage", "template");
    read.set_string_property("templateFile", "").unwrap();
    read.set_string_property("extension", ".png").unwrap();
    read.set_string_property("prefix", "top-").unwrap();
    let output =
        execute_pipeline_with_context(&read_template, RgbImage::new(1, 1), &template_context)
            .unwrap();
    assert_eq!(output.image, template_image);
    let rect = output.result("template").unwrap().rotated_rect().unwrap();
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (2.0, 3.0, 4.0, 6.0)
    );

    let mut write_template = CvPipeline::new();
    let write = push(&mut write_template, "WritePartTemplateImage", "write");
    write.set_string_property("templateFile", "").unwrap();
    write.set_string_property("extension", ".png").unwrap();
    write.set_string_property("prefix", "top-").unwrap();
    write.set_boolean_property("asPackage", false).unwrap();
    execute_pipeline_with_context(&write_template, source.clone(), &template_context).unwrap();
    let written = image::open(template_dir.join("templates/new/top-P1.png"))
        .unwrap()
        .to_rgb8();
    assert_eq!(written, source);

    let mut package_template = CvPipeline::new();
    let write = push(&mut package_template, "WritePartTemplateImage", "write");
    write.set_string_property("templateFile", "").unwrap();
    write.set_string_property("prefix", "top-").unwrap();
    write.set_boolean_property("asPackage", true).unwrap();
    execute_pipeline_with_context(&package_template, source.clone(), &template_context).unwrap();
    assert!(template_dir.join("templates/new/top-PKG1.png").exists());

    let error = execute_pipeline(&write_template, source).unwrap_err();
    assert!(format!("{error:#}").contains("Cannot figure out part name"));
}

#[test]
fn mask_compose_closest_create_template_and_filter_rects_work_on_models() {
    let mut source = RgbImage::from_pixel(24, 24, Rgb([0, 0, 0]));
    fill_rect(&mut source, 9, 9, 14, 14, [255, 255, 255]);

    let mut pipeline = CvPipeline::new();
    push(&mut pipeline, "ImageCapture", "capture");
    let directory = tempfile::tempdir().unwrap();
    let template_path = directory.path().join("template.png");
    RgbImage::from_pixel(6, 6, Rgb([0, 0, 0]))
        .save(&template_path)
        .unwrap();
    let template = push(&mut pipeline, "ReadPartTemplateImage", "template");
    template
        .set_string_property("templateFile", template_path.to_str().unwrap())
        .unwrap();
    template.set_string_property("extension", ".png").unwrap();
    let recall = push(&mut pipeline, "ImageRecall", "source");
    recall
        .set_string_property("imageStageName", "capture")
        .unwrap();
    let threshold = push(&mut pipeline, "Threshold", "binary");
    threshold.set_integer_property("threshold", 127).unwrap();
    let contours = push(&mut pipeline, "FindContours", "contours");
    contours
        .set_string_property("retrievalMode", "External")
        .unwrap();
    contours
        .set_string_property("approximationMethod", "None")
        .unwrap();
    let rects = push(&mut pipeline, "MinAreaRectContours", "rects");
    rects
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    let mask = push(&mut pipeline, "MaskModel", "mask");
    mask.set_string_property("modelStageName", "contours")
        .unwrap();
    mask.set_boolean_property("isMask", false).unwrap();
    let compose = push(&mut pipeline, "ComposeResult", "compose");
    compose
        .set_string_property("imageStageName", "mask")
        .unwrap();
    compose
        .set_string_property("modelStageName", "rects")
        .unwrap();
    let filter = push(&mut pipeline, "FilterRects", "filtered");
    filter
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    filter.set_number_property("widthMin", 4.0).unwrap();
    filter.set_number_property("widthMax", 8.0).unwrap();
    filter.set_number_property("lengthMin", 4.0).unwrap();
    filter.set_number_property("lengthMax", 8.0).unwrap();
    filter.set_number_property("aspectRatioMin", 0.5).unwrap();
    filter.set_number_property("aspectRatioMax", 2.0).unwrap();
    let closest = push(&mut pipeline, "ClosestModel", "closest");
    closest
        .set_string_property("filterStageName", "template")
        .unwrap();
    closest
        .set_string_property("modelStageName", "rects")
        .unwrap();
    closest.set_number_property("tolerance", 0.5).unwrap();
    let create = push(&mut pipeline, "CreateModelTemplateImage", "created");
    create
        .set_string_property("modelStageName", "closest")
        .unwrap();
    create.set_number_property("degrees", 0.0).unwrap();

    let output = execute_pipeline(&pipeline, source).unwrap();
    assert!(output.result("contours").unwrap().contours().is_some());
    assert!(output.result("mask").unwrap().contours().is_some());
    assert_eq!(output.result("mask").unwrap().contours().unwrap().len(), 1);
    assert!(output.result("compose").unwrap().rotated_rects().is_some());
    let filtered = output.result("filtered").unwrap().rotated_rects().unwrap();
    assert_eq!(filtered.len(), 1);
    assert!(output.result("closest").unwrap().rotated_rects().is_some());
    assert_eq!(
        output
            .result("closest")
            .unwrap()
            .rotated_rects()
            .unwrap()
            .len(),
        1
    );
    assert!(output.result("created").unwrap().rotated_rect().is_some());
    assert!(output.image.width() < 24 && output.image.height() < 24);

    let mut inverted_source = RgbImage::from_pixel(24, 24, Rgb([10, 20, 30]));
    fill_rect(&mut inverted_source, 9, 9, 14, 14, [255, 255, 255]);
    let mut inverted = CvPipeline::new();
    push(&mut inverted, "ImageCapture", "capture");
    let threshold = push(&mut inverted, "Threshold", "binary");
    threshold.set_integer_property("threshold", 127).unwrap();
    push(&mut inverted, "FindContours", "contours")
        .set_string_property("retrievalMode", "External")
        .unwrap();
    push(&mut inverted, "ImageRecall", "source")
        .set_string_property("imageStageName", "capture")
        .unwrap();
    let mask = push(&mut inverted, "MaskModel", "mask");
    mask.set_string_property("modelStageName", "contours")
        .unwrap();
    mask.set_boolean_property("isMask", true).unwrap();
    let output = execute_pipeline(&inverted, inverted_source).unwrap();
    assert_eq!(output.image.get_pixel(0, 0).0, [10, 20, 30]);
    assert_eq!(output.image.get_pixel(10, 10).0, [0, 0, 0]);

    let mut invalid = CvPipeline::new();
    push(&mut invalid, "ImageCapture", "capture");
    let threshold = push(&mut invalid, "Threshold", "binary");
    threshold.set_integer_property("threshold", 127).unwrap();
    push(&mut invalid, "FindContours", "contours");
    push(&mut invalid, "MinAreaRectContours", "rects")
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    let filter = push(&mut invalid, "FilterRects", "filter");
    filter
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    filter.set_number_property("widthMin", 0.0).unwrap();
    filter.set_number_property("widthMax", 0.0).unwrap();
    filter.set_number_property("lengthMin", 0.0).unwrap();
    filter.set_number_property("lengthMax", 0.0).unwrap();
    let error = execute_pipeline(&invalid, RgbImage::new(4, 4)).unwrap_err();
    assert!(format!("{error:#}").contains("aspectRatio"));
}

#[test]
fn template_matching_and_part_template_stages_execute_on_synthetic_images() {
    let directory = tempfile::tempdir().unwrap();
    let pattern = RgbImage::from_fn(4, 4, |x, y| Rgb([10 + x as u8 * 30, 20 + y as u8 * 50, 7]));
    let template_path = save_png(directory.path(), "template.png", &pattern);
    let mut target = RgbImage::from_pixel(16, 16, Rgb([0, 0, 0]));
    for y in 0..4 {
        for x in 0..4 {
            target.put_pixel(6 + x, 5 + y, *pattern.get_pixel(x, y));
        }
    }
    let mut pipeline = CvPipeline::new();
    push(&mut pipeline, "ImageCapture", "capture");
    let read = push(&mut pipeline, "ImageRead", "template");
    read.set_string_property("file", template_path.to_str().unwrap())
        .unwrap();
    let recall = push(&mut pipeline, "ImageRecall", "target");
    recall
        .set_string_property("imageStageName", "capture")
        .unwrap();
    let matches = push(&mut pipeline, "MatchTemplate", "matches");
    matches
        .set_string_property("templateStageName", "template")
        .unwrap();
    matches.set_number_property("threshold", 0.5).unwrap();
    matches.set_number_property("corr", 0.5).unwrap();
    let output = execute_pipeline(&pipeline, target).unwrap();
    let found = output
        .result("matches")
        .unwrap()
        .template_matches()
        .unwrap();
    assert!(!found.is_empty());
    assert_eq!((found[0].x, found[0].y), (6, 5));
    assert!(found[0].score > 0.95);

    let mut part_source = RgbImage::from_pixel(24, 24, Rgb([0, 0, 0]));
    let mut patch = RgbImage::new(6, 6);
    for y in 0..6 {
        for x in 0..6 {
            let value = 40 + ((x * 6 + y) * 5) as u8;
            patch.put_pixel(x, y, Rgb([value, value.saturating_sub(15), value / 2]));
            part_source.put_pixel(
                9 + x,
                9 + y,
                Rgb([value, value.saturating_sub(15), value / 2]),
            );
        }
    }
    let part_template_path = save_png(directory.path(), "part.png", &patch);

    for (class_name, name) in [
        ("MatchPartTemplate", "matched"),
        ("MatchPartsTemplate", "matched"),
    ] {
        let mut pipeline = CvPipeline::new();
        push(&mut pipeline, "ImageCapture", "capture");
        let read = push(&mut pipeline, "ImageRead", "template");
        read.set_string_property("file", part_template_path.to_str().unwrap())
            .unwrap();
        let recall = push(&mut pipeline, "ImageRecall", "target");
        recall
            .set_string_property("imageStageName", "capture")
            .unwrap();
        let threshold = push(&mut pipeline, "Threshold", "binary");
        threshold.set_integer_property("threshold", 0).unwrap();
        let contours = push(&mut pipeline, "FindContours", "contours");
        contours
            .set_string_property("retrievalMode", "External")
            .unwrap();
        contours
            .set_string_property("approximationMethod", "None")
            .unwrap();
        let rects = push(&mut pipeline, "MinAreaRectContours", "rects");
        rects
            .set_string_property("contoursStageName", "contours")
            .unwrap();
        let matcher = push(&mut pipeline, class_name, name);
        matcher
            .set_string_property("templateStageName", "template")
            .unwrap();
        matcher
            .set_string_property("modelStageName", "rects")
            .unwrap();
        matcher.set_number_property("threshold", 0.2).unwrap();
        let output = execute_pipeline(&pipeline, part_source.clone()).unwrap();
        let matched = output.result(name).unwrap().rotated_rects().unwrap();
        assert!(!matched.is_empty(), "{class_name} returned no match");
        assert!(matched[0].angle.is_finite(), "{class_name} angle");
    }

    let mut property_pipeline = CvPipeline::new();
    push(&mut property_pipeline, "ImageCapture", "capture");
    let threshold = push(&mut property_pipeline, "Threshold", "binary");
    threshold.set_integer_property("threshold", 0).unwrap();
    push(&mut property_pipeline, "FindContours", "contours");
    push(&mut property_pipeline, "MinAreaRectContours", "rects")
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    let property = push(&mut property_pipeline, "ReadModelProperty", "angle");
    property
        .set_string_property("modelStageName", "rects")
        .unwrap();
    property
        .set_string_property("propertyName", "angle")
        .unwrap();
    let center = push(&mut property_pipeline, "ReadModelProperty", "center");
    center
        .set_string_property("modelStageName", "rects")
        .unwrap();
    center
        .set_string_property("propertyName", "center")
        .unwrap();
    let output = execute_pipeline(&property_pipeline, part_source).unwrap();
    assert!(output.result("angle").unwrap().number().is_some());
    assert!(output.result("center").unwrap().point().is_some());
}

#[test]
fn affine_warp_and_unwarp_round_trip_models_with_camera_scale_context() {
    let mut source = RgbImage::from_pixel(20, 20, Rgb([0, 0, 0]));
    fill_rect(&mut source, 8, 8, 11, 11, [255, 255, 255]);

    let mut pipeline = CvPipeline::new();
    push(&mut pipeline, "ImageCapture", "capture");
    let warp = push(&mut pipeline, "AffineWarp", "warp");
    warp.set_string_property("lengthUnit", "Millimeters")
        .unwrap();
    warp.set_number_property("x0", -5.0).unwrap();
    warp.set_number_property("y0", 5.0).unwrap();
    warp.set_number_property("x1", 5.0).unwrap();
    warp.set_number_property("y1", 5.0).unwrap();
    warp.set_number_property("x2", -5.0).unwrap();
    warp.set_number_property("y2", -5.0).unwrap();
    warp.set_boolean_property("rectify", true).unwrap();
    let threshold = push(&mut pipeline, "Threshold", "binary");
    threshold.set_integer_property("threshold", 127).unwrap();
    let contours = push(&mut pipeline, "FindContours", "contours");
    contours
        .set_string_property("retrievalMode", "External")
        .unwrap();
    contours
        .set_string_property("approximationMethod", "None")
        .unwrap();
    push(&mut pipeline, "MinAreaRectContours", "rects")
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    let unwarp = push(&mut pipeline, "AffineUnwarp", "unwarped");
    unwarp.set_string_property("warpStageName", "warp").unwrap();
    unwarp
        .set_string_property("resultsStageName", "rects")
        .unwrap();

    let context = PipelineContext {
        units_per_pixel_mm: Some([1.0, 1.0]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, source, &context).unwrap();
    assert!(output.result("warp").unwrap().affine_transform().is_some());
    assert_eq!(output.image.dimensions(), (10, 10));
    let unwarped = output.result("unwarped").unwrap().rotated_rects().unwrap();
    assert_eq!(unwarped.len(), 1);
    assert!((unwarped[0].x - 9.5).abs() <= 1.5, "{:?}", unwarped[0]);
    assert!((unwarped[0].y - 9.5).abs() <= 1.5, "{:?}", unwarped[0]);

    let mut missing_context = CvPipeline::new();
    push(&mut missing_context, "ImageCapture", "capture");
    let warp = push(&mut missing_context, "AffineWarp", "warp");
    warp.set_number_property("x0", -5.0).unwrap();
    warp.set_number_property("y0", 5.0).unwrap();
    warp.set_number_property("x1", 5.0).unwrap();
    warp.set_number_property("y1", 5.0).unwrap();
    warp.set_number_property("x2", -5.0).unwrap();
    warp.set_number_property("y2", -5.0).unwrap();
    let error = execute_pipeline(&missing_context, RgbImage::new(20, 20)).unwrap_err();
    assert!(format!("{error:#}").contains("units_per_pixel_mm"));
}

#[test]
fn feeder_default_pipelines_validate_and_report_executable_stages() {
    let root = env!("CARGO_MANIFEST_DIR");
    for file in [
        "ReferenceLoosePartFeeder-DefaultPipeline.xml",
        "AdvancedLoosePartFeeder-DefaultPipeline.xml",
        "AdvancedLoosePartFeeder-DefaultTrainingPipeline.xml",
        "HeapFeeder-Part-GREEN-Pipeline.xml",
        "HeapFeeder-Training-GREEN-Pipeline.xml",
        "HeapFeeder-DropBox-GREEN-Pipeline.xml",
        "HeapFeeder-DropBox-BLACK-Pipeline.xml",
        "HeapFeeder-DropBox-WHITE-Pipeline.xml",
    ] {
        let path = format!("{root}/src/main/resources/org/openpnp/machine/reference/feeder/{file}");
        let pipeline = CvPipeline::from_xml_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let report = validate_pipeline(&pipeline).unwrap();
        assert!(
            report.unknown_stages.is_empty(),
            "{file}: unknown stages {:?}",
            report.unknown_stages
        );
        let summary = execution_summary(&pipeline);
        assert!(
            summary.is_fully_executable(),
            "{file}: {}",
            summary.describe()
        );
    }

    let blinds_path = format!(
        "{root}/src/main/resources/org/openpnp/machine/reference/feeder/BlindsFeeder-DefaultPipeline.xml"
    );
    let blinds = CvPipeline::from_xml_str(&fs::read_to_string(blinds_path).unwrap()).unwrap();
    let blinds_summary = execution_summary(&blinds);
    assert!(
        blinds_summary.is_fully_executable(),
        "BlindsFeeder-DefaultPipeline.xml should be fully executable after the OCR port: {}",
        blinds_summary.describe()
    );

    // The circular symmetry stage is native now, so the reference strip
    // feeder pipeline is fully executable.
    let strip_path = format!(
        "{root}/src/main/resources/org/openpnp/machine/reference/feeder/ReferenceStripFeeder-DefaultPipeline.xml"
    );
    let strip = CvPipeline::from_xml_str(&fs::read_to_string(strip_path).unwrap()).unwrap();
    let strip_summary = execution_summary(&strip);
    assert!(
        strip_summary.is_fully_executable(),
        "ReferenceStripFeeder-DefaultPipeline.xml: {}",
        strip_summary.describe()
    );

    let loose_path = format!(
        "{root}/src/main/resources/org/openpnp/machine/reference/feeder/ReferenceLoosePartFeeder-DefaultPipeline.xml"
    );
    let loose = CvPipeline::from_xml_str(&fs::read_to_string(loose_path).unwrap()).unwrap();
    let mut source = RgbImage::from_pixel(80, 60, Rgb([150, 150, 150]));
    fill_rect(&mut source, 20, 20, 39, 39, [80, 80, 80]);
    fill_rect(&mut source, 10, 20, 19, 39, [255, 255, 255]);
    fill_rect(&mut source, 40, 20, 49, 39, [255, 255, 255]);
    let output = execute_pipeline(&loose, source).unwrap();
    let results = output
        .result("results")
        .expect("loose part pipeline results")
        .rotated_rects()
        .unwrap();
    assert!(!results.is_empty());
}

#[test]
fn histogram_equalize_selects_java_bgr_channels_on_rgb_images() {
    // Each channel has four distinct values, so equalizeHist maps its four
    // levels to 0, 85, 170 and 255 (CDF min=1, denominator=3).
    let source = RgbImage::from_fn(4, 1, |x, _| {
        Rgb([10 + x as u8 * 10, 100 + x as u8 * 10, 200 + x as u8 * 10])
    });
    let variants = [
        ("First", [false, false, true]),
        ("Second", [false, true, false]),
        ("Third", [true, false, false]),
        ("FirstAndSecond", [false, true, true]),
        ("FirstAndThird", [true, false, true]),
        ("SecondAndThird", [true, true, false]),
        ("All", [true, true, true]),
    ];
    for (selection, selected) in variants {
        let mut pipeline = CvPipeline::new();
        push(&mut pipeline, "ImageCapture", "capture");
        let equalize = push(&mut pipeline, "HistogramEqualize", "equalize");
        equalize
            .set_string_property("channelsToEqualize", selection)
            .unwrap();
        let output = execute_pipeline(&pipeline, source.clone()).unwrap();
        let mut expected = source.clone();
        let equalized = [0, 85, 170, 255];
        for x in 0..4u32 {
            for (channel, is_selected) in selected.iter().enumerate() {
                if *is_selected {
                    expected.get_pixel_mut(x, 0).0[channel] = equalized[x as usize];
                }
            }
        }
        assert_eq!(output.image, expected, "selection {selection}");
    }
}
