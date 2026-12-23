//! Regression checks for the pure-Rust SimpleOcr stage port.

use std::{collections::HashMap, fs, path::Path};

use image::{Rgb, RgbImage};
use openpnp::model::{CvPipeline, CvStage, PipelineValue};
use openpnp::vision::{
    ocr::{
        self, BARCODE_PSEUDO_FONT, DEFAULT_ALPHABET, DEFAULT_FONT_NAME, OcrFont, OcrModel,
        consolidated_parts_alphabet, identify_detected_part,
    },
    pipeline::{
        StageExecutionSupport, StagePropertyType, execution_summary, stage_descriptor,
        validate_pipeline,
    },
    pipeline_exec::{
        PipelineContext, execute_pipeline, execute_pipeline_with_context, is_stage_executable,
    },
};

const TEST_FONT: &str = "Atkinson Hyperlegible Next";

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn ocr_pipeline(font_name: &str, font_size_pt: f64, draw_style: &str) -> CvPipeline {
    let mut pipeline = CvPipeline::new();
    let mut ocr_stage = stage("SimpleOcr", "OCR");
    ocr_stage.set_string_property("alphabet", "R12C4").unwrap();
    ocr_stage
        .set_string_property("fontName", font_name)
        .unwrap();
    ocr_stage
        .set_number_property("fontSizePt", font_size_pt)
        .unwrap();
    ocr_stage.set_number_property("threshold", 0.75).unwrap();
    ocr_stage
        .set_string_property("drawStyle", draw_style)
        .unwrap();
    pipeline.add_stage(ocr_stage).unwrap();
    pipeline
}

/// Units per pixel that make `scalePt * font_size_pt` equal `pixel_height`.
fn units_y_for_pixel_height(font_size_pt: f64, pixel_height: f64) -> f64 {
    (25.4 / 72.0) * font_size_pt / pixel_height
}

fn draw_text_image(
    pixel_height: u32,
    text: &str,
    width: u32,
    height: u32,
    x: i32,
    y_top: i32,
) -> RgbImage {
    let font = OcrFont::load(TEST_FONT, pixel_height).unwrap();
    let mut image = RgbImage::from_pixel(width, height, Rgb([255, 255, 255]));
    font.draw_text(&mut image, x, y_top + font.ascent(), text, [0, 0, 0], 1.0);
    image
}

fn ocr_result(output: &openpnp::vision::pipeline_exec::PipelineExecutionOutput) -> &OcrModel {
    output
        .result("OCR")
        .expect("missing OCR result")
        .ocr()
        .expect("OCR result is not an OCR model")
}

#[test]
fn simple_ocr_descriptor_keeps_java_defaults() {
    let descriptor = stage_descriptor("SimpleOcr").unwrap();
    assert_eq!(descriptor.execution, StageExecutionSupport::Ported);
    assert_eq!(
        descriptor.property("alphabet").unwrap().default,
        Some(PipelineValue::String(DEFAULT_ALPHABET.to_owned()))
    );
    assert_eq!(
        descriptor.property("fontName").unwrap().default,
        Some(PipelineValue::String(DEFAULT_FONT_NAME.to_owned()))
    );
    assert_eq!(
        descriptor.property("fontSizePt").unwrap().default,
        Some(PipelineValue::Number(7.0))
    );
    assert_eq!(
        descriptor.property("fontMaxPixelSize").unwrap().default,
        Some(PipelineValue::Integer(20))
    );
    assert_eq!(
        descriptor.property("autoDetectSize").unwrap().default,
        Some(PipelineValue::Boolean(false))
    );
    assert_eq!(
        descriptor.property("threshold").unwrap().default,
        Some(PipelineValue::Number(0.75))
    );
    assert_eq!(
        descriptor.property("drawStyle").unwrap().default,
        Some(PipelineValue::String("OverOriginalImage".to_owned()))
    );
    assert_eq!(
        descriptor.property("drawStyle").unwrap().value_type,
        StagePropertyType::Enum(&["None", "OverScaledImage", "OverOriginalImage"])
    );
    assert_eq!(
        descriptor.property("debug").unwrap().default,
        Some(PipelineValue::Boolean(false))
    );
    assert_eq!(
        descriptor.property("propertyName").unwrap().default,
        Some(PipelineValue::String("SimpleOcr".to_owned()))
    );
    assert!(is_stage_executable(
        "org.openpnp.vision.pipeline.stages.SimpleOcr"
    ));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !root
            .join("src/main/java/org/openpnp/vision/pipeline/stages/SimpleOcr.java")
            .exists()
    );
    assert!(
        !root
            .join("src/main/java/org/openpnp/util/OcrUtils.java")
            .exists()
    );
}

#[test]
fn vision_feeder_pipelines_with_ocr_validate_and_execute() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in [
        "src/main/resources/org/openpnp/machine/reference/feeder/BlindsFeeder-DefaultPipeline.xml",
        "src/main/resources/org/openpnp/util/FeederVisionHelper-CircularSymmetry-Pipeline.xml",
        "src/main/resources/org/openpnp/util/FeederVisionHelper-ColorKeyed-Pipeline.xml",
    ] {
        let xml = fs::read_to_string(root.join(file)).unwrap();
        let pipeline = CvPipeline::from_xml_str(&xml).unwrap();
        let report = validate_pipeline(&pipeline).unwrap();
        assert!(
            report.unknown_stages.is_empty(),
            "{file}: unknown stages {:?}",
            report.unknown_stages
        );
        assert!(report.warnings.is_empty(), "{file}: {:?}", report.warnings);
        let summary = execution_summary(&pipeline);
        assert!(
            summary.is_fully_executable(),
            "{file}: {}",
            summary.describe()
        );
        let stage = pipeline
            .stages
            .iter()
            .find(|stage| stage.class_name.ends_with(".SimpleOcr"))
            .unwrap();
        assert!(is_stage_executable(&stage.class_name), "{file}");
    }
}

#[test]
fn recognizes_rendered_single_line_space_and_multiline_text() {
    let font_size_pt = 7.0;
    let pixel_height = 20.0;
    let units_y = units_y_for_pixel_height(font_size_pt, pixel_height);

    let image = draw_text_image(20, "R12", 140, 50, 10, 10);
    let pipeline = ocr_pipeline(TEST_FONT, font_size_pt, "None");
    let context = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, image.clone(), &context).unwrap();
    let model = ocr_result(&output);
    assert_eq!(model.text, "R12");
    assert_eq!(model.num_chars, 3);
    assert!(model.overall_score > 2.0, "{model:?}");
    assert!(model.avg_score() > 0.75, "{model:?}");
    // drawStyle None keeps the working image unchanged.
    assert_eq!(output.image, image);
    assert_eq!(output.completed_stages, ["OCR"]);

    let font = OcrFont::load(TEST_FONT, 20).unwrap();
    let mut multiline = RgbImage::from_pixel(220, 72, Rgb([255, 255, 255]));
    font.draw_text(
        &mut multiline,
        5,
        5 + font.ascent(),
        "R  12",
        [0, 0, 0],
        1.0,
    );
    font.draw_text(&mut multiline, 5, 37 + font.ascent(), "C4", [0, 0, 0], 1.0);
    let output = execute_pipeline_with_context(&pipeline, multiline, &context).unwrap();
    let model = ocr_result(&output);
    assert_eq!(model.text, "R 12\nC4");
    assert_eq!(model.num_chars, 5);
}

#[test]
fn pipeline_property_overrides_control_ocr() {
    let font_size_pt = 7.0;
    let units_y = units_y_for_pixel_height(font_size_pt, 20.0);
    let image = draw_text_image(20, "R12", 140, 50, 10, 10);
    let pipeline = ocr_pipeline(TEST_FONT, font_size_pt, "None");

    let empty_alphabet = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        properties: HashMap::from([(
            "SimpleOcr.alphabet".to_owned(),
            PipelineValue::String(String::new()),
        )]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, image.clone(), &empty_alphabet).unwrap();
    assert!(
        output.result("OCR").is_none(),
        "empty alphabet must disable the stage"
    );

    let empty_font = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        properties: HashMap::from([(
            "SimpleOcr.fontName".to_owned(),
            PipelineValue::String(String::new()),
        )]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, image, &empty_font).unwrap();
    assert!(output.result("OCR").is_none());

    // The image contains 30 px text while the stage scale gives 20 px at
    // 7 pt; a fontSizePt override of 10.5 pt selects 30 px.
    let larger = draw_text_image(30, "R12", 200, 60, 10, 10);
    let pipeline = ocr_pipeline(TEST_FONT, font_size_pt, "None");
    let base = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        ..PipelineContext::default()
    };
    let wrong_size = execute_pipeline_with_context(&pipeline, larger.clone(), &base).unwrap();
    assert_ne!(ocr_result(&wrong_size).text, "R12");
    let override_size = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        properties: HashMap::from([(
            "SimpleOcr.fontSizePt".to_owned(),
            PipelineValue::Number(10.5),
        )]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, larger, &override_size).unwrap();
    assert_eq!(ocr_result(&output).text, "R12");
}

#[test]
fn missing_units_barcode_and_debug_grounds_are_explicit() {
    let image = draw_text_image(20, "R1", 120, 50, 10, 10);
    let pipeline = ocr_pipeline(TEST_FONT, 7.0, "None");
    let error = execute_pipeline(&pipeline, image.clone()).unwrap_err();
    assert!(
        format!("{error:#}").contains("units_per_pixel_mm"),
        "{error:#}"
    );

    let barcode = ocr_pipeline(BARCODE_PSEUDO_FONT, 7.0, "None");
    let units_y = units_y_for_pixel_height(7.0, 20.0);
    let context = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        ..PipelineContext::default()
    };
    let error = execute_pipeline_with_context(&barcode, image.clone(), &context).unwrap_err();
    assert!(format!("{error:#}").contains("barcode"), "{error:#}");

    let directory = tempfile::tempdir().unwrap();
    let mut debug_pipeline = CvPipeline::new();
    let mut debug_stage = stage("SimpleOcr", "OCR");
    debug_stage.set_string_property("alphabet", "R1").unwrap();
    debug_stage
        .set_string_property("fontName", TEST_FONT)
        .unwrap();
    debug_stage.set_number_property("fontSizePt", 7.0).unwrap();
    debug_stage
        .set_string_property("drawStyle", "None")
        .unwrap();
    debug_stage.set_boolean_property("debug", true).unwrap();
    debug_pipeline.add_stage(debug_stage).unwrap();
    let debug_context = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        debug_directory: Some(directory.path().to_path_buf()),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&debug_pipeline, image, &debug_context).unwrap();
    assert_eq!(ocr_result(&output).text, "R1");
    let files: Vec<String> = fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        files.iter().any(|name| name == "character-R-.png"),
        "{files:?}"
    );
    assert!(
        files.iter().any(|name| name == "match-map-1-.png"),
        "{files:?}"
    );
}

#[test]
fn draw_styles_and_automatic_rescale_change_the_output_image() {
    let font_size_pt = 7.0;
    let units_y = units_y_for_pixel_height(font_size_pt, 20.0);
    let image = draw_text_image(20, "R12", 140, 50, 10, 10);
    let context = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        ..PipelineContext::default()
    };

    for style in ["OverOriginalImage", "OverScaledImage"] {
        let pipeline = ocr_pipeline(TEST_FONT, font_size_pt, style);
        let output = execute_pipeline_with_context(&pipeline, image.clone(), &context).unwrap();
        assert_eq!(ocr_result(&output).text, "R12");
        assert_eq!(output.image.dimensions(), image.dimensions());
        assert_ne!(output.image, image, "{style} must draw the match overlay");
    }

    // 60 px text at 0.75x... the stage sees 60 px and fontMaxPixelSize 20
    // triggers a 1/3 rescale before matching the 20 px template.
    let large = draw_text_image(60, "R12", 320, 100, 20, 10);
    let large_units = units_y_for_pixel_height(font_size_pt, 60.0);
    let large_context = PipelineContext {
        units_per_pixel_mm: Some([large_units, large_units]),
        ..PipelineContext::default()
    };
    let none = ocr_pipeline(TEST_FONT, font_size_pt, "None");
    let output = execute_pipeline_with_context(&none, large.clone(), &large_context).unwrap();
    assert_eq!(ocr_result(&output).text, "R12");
    assert_eq!(output.image.dimensions(), (107, 33));

    let original = ocr_pipeline(TEST_FONT, font_size_pt, "OverOriginalImage");
    let output = execute_pipeline_with_context(&original, large.clone(), &large_context).unwrap();
    assert_eq!(ocr_result(&output).text, "R12");
    assert_eq!(output.image.dimensions(), large.dimensions());
    assert_ne!(output.image, large);

    let scaled = ocr_pipeline(TEST_FONT, font_size_pt, "OverScaledImage");
    let output = execute_pipeline_with_context(&scaled, large, &large_context).unwrap();
    assert_eq!(ocr_result(&output).text, "R12");
    assert_eq!(output.image.dimensions(), (107, 33));
}

#[test]
fn auto_detect_size_finds_text_rendered_larger_than_configured() {
    let font_size_pt = 7.0;
    let units_y = units_y_for_pixel_height(font_size_pt, 20.0);
    let image = draw_text_image(28, "R12", 120, 55, 10, 10);
    let mut pipeline = CvPipeline::new();
    let mut ocr_stage = stage("SimpleOcr", "OCR");
    ocr_stage.set_string_property("alphabet", "R12").unwrap();
    ocr_stage
        .set_string_property("fontName", TEST_FONT)
        .unwrap();
    ocr_stage
        .set_number_property("fontSizePt", font_size_pt)
        .unwrap();
    ocr_stage
        .set_boolean_property("autoDetectSize", true)
        .unwrap();
    ocr_stage.set_string_property("drawStyle", "None").unwrap();
    pipeline.add_stage(ocr_stage).unwrap();
    let context = PipelineContext {
        units_per_pixel_mm: Some([units_y, units_y]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, image, &context).unwrap();
    assert_eq!(ocr_result(&output).text, "R12");
}

#[test]
fn ocr_utils_helpers_and_text_renderer_work() {
    let rendered = ocr::render_text(TEST_FONT, 20, "R12", [0, 0, 0], [255, 255, 255]).unwrap();
    // OcrFont uses the Java AWT em scale: 20 px em has ascent 20 + descent 6.
    assert_eq!(rendered.dimensions().1, 26);
    assert!(
        rendered
            .pixels()
            .any(|pixel| pixel.0 == [0, 0, 0] || pixel.0[0] < 128)
    );

    assert_eq!(consolidated_parts_alphabet(["P 1", "R2"], "AB A"), "ABP1R2");
    let parts = vec!["R-100".to_owned(), "C-200".to_owned(), "X-100".to_owned()];
    let model = OcrModel::new("C-200\nignored", 7, 5.6);
    assert_eq!(
        identify_detected_part(&model, &parts, "F1").unwrap(),
        "C-200"
    );
    let ambiguous = OcrModel::new("100", 3, 2.4);
    let error = identify_detected_part(&ambiguous, &parts, "F1").unwrap_err();
    assert!(format!("{error:#}").contains("matches multiple parts"));
    let partial = OcrModel::new("200", 3, 2.4);
    assert_eq!(
        identify_detected_part(&partial, &parts, "F1").unwrap(),
        "C-200"
    );
    let missing = OcrModel::new("999", 3, 2.0);
    let error = identify_detected_part(&missing, &parts, "F1").unwrap_err();
    assert!(format!("{error:#}").contains("999"));
}
