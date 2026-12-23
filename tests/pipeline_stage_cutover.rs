//! Regression checks for vision pipeline stages moved from Java to Rust.
//!
//! The Java stage classes, catalogue entries and editor registrations are gone.
//! Saved pipeline XML keeps the legacy class names and runs through the Rust
//! catalog and executors.

use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{Rgb, RgbImage};
use openpnp::model::{
    CvPipeline, CvStage, PipelineAttribute, PipelineLocation, PipelineObject, PipelineValue,
};
use openpnp::vision::pipeline::{StageExecutionSupport, stage_descriptor, validate_pipeline};
use openpnp::vision::pipeline_exec::{
    PipelineContext, execute_pipeline, execute_pipeline_with_context, is_stage_executable,
};

const REMOVED_STAGE_JAVA: &[&str] = &[
    "src/main/java/org/openpnp/vision/pipeline/stages/ConvertModelToKeyPoints.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/DetectCircularSymmetry.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/DetectEdgesCanny.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/DrawEllipses.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/DrawKeyPoints.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/DrawTemplateMatches.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/FitEllipseContours.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/HistogramEqualizeAdaptive.java",
    "src/main/java/org/openpnp/vision/pipeline/stages/SimpleOcr.java",
];

const REMOVED_STAGE_CLASSES: &[&str] = &[
    "ConvertModelToKeyPoints",
    "DetectCircularSymmetry",
    "DetectEdgesCanny",
    "DrawEllipses",
    "DrawKeyPoints",
    "DrawTemplateMatches",
    "FitEllipseContours",
    "HistogramEqualizeAdaptive",
    "SimpleOcr",
];

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

fn pipeline_object(class_name: &str, values: &[(&str, &str)]) -> PipelineValue {
    let mut attributes = vec![PipelineAttribute {
        name: "class".to_owned(),
        value: class_name.to_owned(),
    }];
    attributes.extend(values.iter().map(|&(name, value)| PipelineAttribute {
        name: name.to_owned(),
        value: value.to_owned(),
    }));
    PipelineValue::Object(PipelineObject {
        attributes,
        text: None,
        children: Vec::new(),
    })
}

fn length_override(value: &str, units: &str) -> PipelineValue {
    pipeline_object(
        "org.openpnp.model.Length",
        &[("value", value), ("units", units)],
    )
}

fn point_override(x: &str, y: &str) -> PipelineValue {
    pipeline_object("org.openpnp.model.Point", &[("x", x), ("y", y)])
}

fn collect_java(directory: &Path, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_java(&path, output);
        } else if path.extension().and_then(|value| value.to_str()) == Some("java") {
            output.push(path);
        }
    }
}

/// Remove Java comments and string/char literals so resource keys, saved
/// pipeline XML strings and prose do not look like class references.
fn java_code_without_comments_or_literals(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' {
            match chars.peek().copied() {
                Some('/') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\n' {
                            output.push('\n');
                            break;
                        }
                    }
                }
                Some('*') => {
                    chars.next();
                    let mut previous = ' ';
                    for next in chars.by_ref() {
                        if previous == '*' && next == '/' {
                            break;
                        }
                        if next == '\n' {
                            output.push('\n');
                        }
                        previous = next;
                    }
                }
                _ => output.push(c),
            }
        } else if c == '"' || c == '\'' {
            let quote = c;
            loop {
                match chars.next() {
                    Some('\\') => {
                        chars.next();
                    }
                    Some(next) if next == quote => break,
                    Some('\n') => {
                        output.push('\n');
                        break;
                    }
                    Some(_) => {}
                    None => break,
                }
            }
        } else {
            output.push(c);
        }
    }
    output
}

fn contains_identifier(code: &str, identifier: &str) -> bool {
    code.split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .any(|token| token == identifier)
}

#[test]
fn removed_stage_java_files_are_gone_and_not_referenced_in_java_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in REMOVED_STAGE_JAVA {
        assert!(!root.join(file).exists(), "{file} must be removed");
    }
    for class in REMOVED_STAGE_CLASSES {
        assert!(
            is_stage_executable(&format!("org.openpnp.vision.pipeline.stages.{class}")),
            "{class} must have a Rust executor"
        );
    }
    let mut sources = Vec::new();
    collect_java(&root.join("src/main/java"), &mut sources);
    collect_java(&root.join("src/test/java"), &mut sources);
    assert!(!sources.is_empty());
    for source in sources {
        let text = fs::read_to_string(&source).unwrap();
        let code = java_code_without_comments_or_literals(&text);
        for class in REMOVED_STAGE_CLASSES {
            assert!(
                !contains_identifier(&code, class),
                "{} still references removed stage {class}",
                source.display()
            );
        }
    }
}

#[test]
fn stock_pipelines_with_removed_stage_classes_stay_readable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cases: [(&str, &[&str]); 2] = [
        (
            "src/main/resources/org/openpnp/machine/reference/vision/ReferenceFiducialLocator-TemplatePipeline.xml",
            &[
                "ConvertModelToKeyPoints",
                "DrawKeyPoints",
                "DrawTemplateMatches",
            ],
        ),
        (
            "src/main/resources/org/openpnp/util/FeederVisionHelper-ColorKeyed-Pipeline.xml",
            &[
                "HistogramEqualizeAdaptive",
                "FitEllipseContours",
                "DrawEllipses",
                "SimpleOcr",
            ],
        ),
    ];
    for (file, expected) in cases {
        let xml = fs::read_to_string(root.join(file)).unwrap();
        let pipeline = CvPipeline::from_xml_str(&xml).unwrap();
        let report = validate_pipeline(&pipeline).unwrap();
        assert!(report.warnings.is_empty(), "{file}: {report:?}");
        assert!(report.known_stages >= expected.len(), "{file}: {report:?}");
        for class in expected {
            let stage = pipeline
                .stages
                .iter()
                .find(|stage| stage.class_name.ends_with(&format!(".{class}")))
                .unwrap_or_else(|| panic!("{file} should retain {class}"));
            assert!(
                is_stage_executable(&stage.class_name),
                "{file}: {class} must be recognized as executable"
            );
        }
        for unknown in &report.unknown_stages {
            assert!(
                unknown == "maxDistance" || unknown == "template",
                "{file}: cutover stage left unknown: {unknown}"
            );
        }
    }
}

#[test]
fn cutover_stage_catalog_entries_keep_java_defaults() {
    let canny = stage_descriptor("DetectEdgesCanny").unwrap();
    assert_eq!(canny.execution, StageExecutionSupport::Ported);
    assert_eq!(
        canny.property("threshold1").unwrap().default,
        Some(PipelineValue::Number(40.0))
    );
    assert_eq!(
        canny.property("threshold2").unwrap().default,
        Some(PipelineValue::Number(180.0))
    );

    let clahe = stage_descriptor("HistogramEqualizeAdaptive").unwrap();
    assert_eq!(clahe.execution, StageExecutionSupport::Ported);
    assert_eq!(
        clahe.property("channelsToEqualize").unwrap().default,
        Some(PipelineValue::String("All".to_owned()))
    );
    assert_eq!(
        clahe.property("clipLimit").unwrap().default,
        Some(PipelineValue::Number(2.0))
    );
    assert_eq!(
        clahe.property("numberOfTileRows").unwrap().default,
        Some(PipelineValue::Integer(10))
    );
    assert_eq!(
        clahe.property("numberOfTileCols").unwrap().default,
        Some(PipelineValue::Integer(16))
    );

    let ellipses = stage_descriptor("DrawEllipses").unwrap();
    assert_eq!(ellipses.execution, StageExecutionSupport::Ported);
    assert!(ellipses.property("ellipsesStageName").unwrap().required);
    assert!(ellipses.property("color").unwrap().default.is_none());
    assert_eq!(
        ellipses.property("thickness").unwrap().default,
        Some(PipelineValue::Integer(1))
    );

    let convert = stage_descriptor("ConvertModelToKeyPoints").unwrap();
    assert_eq!(convert.execution, StageExecutionSupport::Ported);
    assert_eq!(convert.property("modelStageName").unwrap().default, None);

    let draw_keys = stage_descriptor("DrawKeyPoints").unwrap();
    assert_eq!(draw_keys.execution, StageExecutionSupport::Ported);
    assert_eq!(
        draw_keys.property("keyPointsStageName").unwrap().default,
        None
    );

    let draw_matches = stage_descriptor("DrawTemplateMatches").unwrap();
    assert_eq!(draw_matches.execution, StageExecutionSupport::Ported);
    assert_eq!(
        draw_matches
            .property("templateMatchesStageName")
            .unwrap()
            .default,
        None
    );

    let fit = stage_descriptor("FitEllipseContours").unwrap();
    assert_eq!(fit.execution, StageExecutionSupport::Ported);

    let symmetry = stage_descriptor("DetectCircularSymmetry").unwrap();
    assert_eq!(symmetry.execution, StageExecutionSupport::Ported);
    for (name, expected) in [
        ("minDiameter", PipelineValue::Integer(10)),
        ("maxDiameter", PipelineValue::Integer(100)),
        ("maxDistance", PipelineValue::Integer(100)),
        ("searchWidth", PipelineValue::Integer(0)),
        ("searchHeight", PipelineValue::Integer(0)),
        ("maxTargetCount", PipelineValue::Integer(1)),
        ("minSymmetry", PipelineValue::Number(1.2)),
        ("corrSymmetry", PipelineValue::Number(0.0)),
        ("outerMargin", PipelineValue::Number(0.2)),
        ("innerMargin", PipelineValue::Number(0.4)),
        ("subSampling", PipelineValue::Integer(8)),
        ("superSampling", PipelineValue::Integer(1)),
        (
            "symmetryScore",
            PipelineValue::String("OverallVarianceVsRingVarianceSum".to_owned()),
        ),
        ("propertyName", PipelineValue::String(String::new())),
        ("diagnostics", PipelineValue::Boolean(false)),
        ("heatMap", PipelineValue::Boolean(false)),
    ] {
        assert_eq!(
            symmetry.property(name).unwrap().default.as_ref(),
            Some(&expected),
            "{name}"
        );
    }
}

#[test]
fn canny_stage_detects_square_edges_and_swaps_thresholds() {
    let mut source = RgbImage::from_pixel(16, 16, Rgb([0, 0, 0]));
    for y in 4..12 {
        for x in 4..12 {
            source.put_pixel(x, y, Rgb([255, 255, 255]));
        }
    }
    let mut pipeline = CvPipeline::new();
    pipeline
        .add_stage(stage("DetectEdgesCanny", "edges"))
        .unwrap();
    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    assert_eq!(output.image.get_pixel(3, 8).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(8, 3).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(11, 8).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(8, 11).0, [255, 255, 255]);
    assert_eq!(output.image.get_pixel(8, 8).0, [0, 0, 0]);
    assert_eq!(output.image.get_pixel(1, 1).0, [0, 0, 0]);

    let mut swapped_pipeline = CvPipeline::new();
    let mut swapped_stage = stage("DetectEdgesCanny", "edges");
    swapped_stage
        .set_number_property("threshold1", 180.0)
        .unwrap();
    swapped_stage
        .set_number_property("threshold2", 40.0)
        .unwrap();
    swapped_pipeline.add_stage(swapped_stage).unwrap();
    let swapped = execute_pipeline(&swapped_pipeline, source).unwrap();
    assert_eq!(swapped.image.as_raw(), output.image.as_raw());
}

#[test]
fn adaptive_histogram_equalization_stage_changes_selected_channel_only() {
    let source = RgbImage::from_fn(32, 32, |x, y| {
        let value = (110 + (x * 3 + y * 2) % 20) as u8;
        Rgb([value, value, value])
    });
    let mut pipeline = CvPipeline::new();
    let mut clahe = stage("HistogramEqualizeAdaptive", "clahe");
    clahe
        .set_string_property("channelsToEqualize", "First")
        .unwrap();
    clahe.set_number_property("clipLimit", 2.0).unwrap();
    clahe.set_integer_property("numberOfTileRows", 2).unwrap();
    clahe.set_integer_property("numberOfTileCols", 2).unwrap();
    pipeline.add_stage(clahe).unwrap();
    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    assert_ne!(output.image.as_raw(), source.as_raw());
    // Java channel names follow BGR order, so "First" is the blue channel
    // (Rust RGB image channel index 2).
    assert!(
        source
            .pixels()
            .zip(output.image.pixels())
            .all(|(before, after)| before.0[0] == after.0[0] && before.0[1] == after.0[1])
    );
    assert!(
        source
            .pixels()
            .zip(output.image.pixels())
            .any(|(before, after)| before.0[2] != after.0[2])
    );

    let uniform = RgbImage::from_pixel(24, 24, Rgb([123, 80, 200]));
    let mut all = CvPipeline::new();
    all.add_stage(stage("HistogramEqualizeAdaptive", "clahe"))
        .unwrap();
    let output = execute_pipeline(&all, uniform).unwrap();
    let first = output.image.get_pixel(0, 0).0;
    assert!(output.image.pixels().all(|pixel| pixel.0 == first));
}

#[test]
fn ellipse_keypoint_and_template_stages_draw_onto_the_working_image() {
    let mut source = RgbImage::from_pixel(32, 32, Rgb([0, 0, 0]));
    for y in 8..24 {
        for x in 8..24 {
            source.put_pixel(x, y, Rgb([255, 255, 255]));
        }
    }
    let mut pipeline = CvPipeline::new();
    pipeline
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut fit = stage("FitEllipseContours", "ellipses");
    fit.set_string_property("contoursStageName", "contours")
        .unwrap();
    pipeline.add_stage(fit).unwrap();
    let mut convert = stage("ConvertModelToKeyPoints", "keys");
    convert
        .set_string_property("modelStageName", "ellipses")
        .unwrap();
    pipeline.add_stage(convert).unwrap();
    let mut draw_keys = stage("DrawKeyPoints", "draw_keys");
    draw_keys
        .set_string_property("keyPointsStageName", "keys")
        .unwrap();
    pipeline.add_stage(draw_keys).unwrap();
    let mut draw_ellipses = stage("DrawEllipses", "draw_ellipses");
    draw_ellipses
        .set_string_property("ellipsesStageName", "ellipses")
        .unwrap();
    draw_ellipses
        .set_color_property("color", [255, 0, 0, 255])
        .unwrap();
    pipeline.add_stage(draw_ellipses).unwrap();

    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    let rects = output.result("ellipses").unwrap().rotated_rects().unwrap();
    assert_eq!(rects.len(), 1);
    let rect = rects[0];
    assert!((rect.x - 15.5).abs() <= 2.0, "{rect:?}");
    assert!((rect.y - 15.5).abs() <= 2.0, "{rect:?}");
    assert!((12.0..=20.0).contains(&rect.width), "{rect:?}");
    assert!((12.0..=20.0).contains(&rect.height), "{rect:?}");
    let key_points = output.result("keys").unwrap().key_points().unwrap();
    assert_eq!(key_points.len(), 1);
    assert!((key_points[0].x - rect.x).abs() < 1e-9);
    assert!((key_points[0].y - rect.y).abs() < 1e-9);
    assert_eq!(
        output.result("draw_ellipses").unwrap().rotated_rects(),
        Some(rects)
    );
    assert!(
        output.image.pixels().any(|pixel| pixel.0 == [255, 0, 0]),
        "explicit ellipse color must be drawn"
    );
    assert_ne!(output.image.as_raw(), source.as_raw());

    // Template matches are drawn with a rectangle and score text.
    let directory = tempfile::tempdir().unwrap();
    let pattern = RgbImage::from_fn(4, 4, |x, y| Rgb([10 + x as u8 * 30, 20 + y as u8 * 50, 7]));
    let template_path = directory.path().join("template.png");
    pattern.save(&template_path).unwrap();
    let mut target = RgbImage::from_pixel(20, 20, Rgb([0, 0, 0]));
    for y in 0..4 {
        for x in 0..4 {
            target.put_pixel(7 + x, 6 + y, *pattern.get_pixel(x, y));
        }
    }
    let mut template_pipeline = CvPipeline::new();
    template_pipeline
        .add_stage(stage("ImageCapture", "capture"))
        .unwrap();
    let mut read = stage("ImageRead", "template");
    read.set_string_property("file", template_path.to_str().unwrap())
        .unwrap();
    template_pipeline.add_stage(read).unwrap();
    let mut recall = stage("ImageRecall", "target");
    recall
        .set_string_property("imageStageName", "capture")
        .unwrap();
    template_pipeline.add_stage(recall).unwrap();
    let mut matches = stage("MatchTemplate", "matches");
    matches
        .set_string_property("templateStageName", "template")
        .unwrap();
    matches.set_number_property("threshold", 0.5).unwrap();
    matches.set_number_property("corr", 0.5).unwrap();
    template_pipeline.add_stage(matches).unwrap();
    let mut draw_matches = stage("DrawTemplateMatches", "draw");
    draw_matches
        .set_string_property("templateMatchesStageName", "matches")
        .unwrap();
    template_pipeline.add_stage(draw_matches).unwrap();
    let output = execute_pipeline(&template_pipeline, target.clone()).unwrap();
    let found = output
        .result("matches")
        .unwrap()
        .template_matches()
        .unwrap();
    assert!(!found.is_empty());
    assert_eq!((found[0].x, found[0].y), (7, 6));
    assert_ne!(
        output.image.get_pixel(7, 6).0,
        target.get_pixel(7, 6).0,
        "match rectangle must overwrite the corner pixel"
    );
    assert_ne!(output.image.as_raw(), target.as_raw());
}

#[test]
fn circular_symmetry_stage_finds_disk_and_draws_diagnostics() {
    let source = RgbImage::from_fn(129, 129, |x, y| {
        if (f64::from(x) - 64.0).hypot(f64::from(y) - 64.0) <= 20.0 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    let mut pipeline = CvPipeline::new();
    let mut detect = stage("DetectCircularSymmetry", "circles");
    detect.set_integer_property("minDiameter", 10).unwrap();
    detect.set_integer_property("maxDiameter", 60).unwrap();
    detect.set_integer_property("maxDistance", 6).unwrap();
    detect.set_integer_property("subSampling", 4).unwrap();
    detect.set_boolean_property("diagnostics", true).unwrap();
    pipeline.add_stage(detect).unwrap();
    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    let circles = output.result("circles").unwrap().circles().unwrap();
    assert_eq!(circles.len(), 1, "{circles:?}");
    let found = circles[0];
    assert!((found.x - 64.5).abs() <= 2.0, "{found:?}");
    assert!((found.y - 64.5).abs() <= 2.0, "{found:?}");
    assert!(
        (34.0..=46.0).contains(&found.diameter),
        "expected diameter near 40, got {found:?}"
    );
    assert_ne!(
        output.image.as_raw(),
        source.as_raw(),
        "diagnostics must draw the match"
    );
}

#[test]
fn circular_symmetry_property_name_overrides_point_lengths_and_ranges() {
    let source = RgbImage::from_fn(200, 200, |x, y| {
        if (f64::from(x) - 150.0).hypot(f64::from(y) - 120.0) <= 12.0 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    let mut detect = stage("DetectCircularSymmetry", "circles");
    detect.set_integer_property("minDiameter", 120).unwrap();
    detect.set_integer_property("maxDiameter", 180).unwrap();
    detect.set_integer_property("maxDistance", 1).unwrap();
    detect.set_integer_property("searchWidth", 2).unwrap();
    detect.set_integer_property("searchHeight", 2).unwrap();
    detect.set_integer_property("subSampling", 4).unwrap();
    detect.set_number_property("innerMargin", 0.05).unwrap();
    detect.set_number_property("outerMargin", 0.05).unwrap();
    detect
        .set_string_property("propertyName", "Fiducial")
        .unwrap();

    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(detect).unwrap();

    // Units are 0.1 x 0.3 mm per pixel, average 0.2. The 4.8 mm length is
    // therefore a 24 px diameter (margins give 23..25 px), the 16 mm search
    // height is 80 px, and the Point keeps the search centered on the disk.
    let mut context = PipelineContext {
        units_per_pixel_mm: Some([0.1, 0.3]),
        ..Default::default()
    };
    context.properties.insert(
        "Fiducial.diameter".to_owned(),
        length_override("4.8", "Millimeters"),
    );
    context.properties.insert(
        "Fiducial.maxDistance".to_owned(),
        length_override("7.0", "Millimeters"),
    );
    context.properties.insert(
        "Fiducial.searchWidth".to_owned(),
        PipelineValue::Number(80.0),
    );
    context.properties.insert(
        "Fiducial.searchHeight".to_owned(),
        length_override("16.0", "Millimeters"),
    );
    context
        .properties
        .insert("Fiducial.center".to_owned(), point_override("135", "130"));
    let output = execute_pipeline_with_context(&pipeline, source.clone(), &context).unwrap();
    let circles = output.result("circles").unwrap().circles().unwrap();
    assert_eq!(circles.len(), 1, "{circles:?}");
    let found = circles[0];
    assert!((found.x - 150.5).abs() <= 2.0, "{found:?}");
    assert!((found.y - 120.5).abs() <= 2.0, "{found:?}");
    assert!(
        (21.0..=27.0).contains(&found.diameter),
        "Length diameter override should give the 24 px disk, got {found:?}"
    );

    // Integer overrides and a Location centered on the disk. With 0.1 x 0.3
    // mm per pixel, x=5 mm and y=-6 mm map to (150, 120) from the 200x200
    // image center; ignoring the override would leave the disk outside the
    // 30 px search range.
    let mut location_context = PipelineContext {
        units_per_pixel_mm: Some([0.1, 0.3]),
        ..Default::default()
    };
    location_context
        .properties
        .insert("Fiducial.diameter".to_owned(), PipelineValue::Number(24.0));
    location_context.properties.insert(
        "Fiducial.maxDistance".to_owned(),
        PipelineValue::Integer(30),
    );
    location_context.properties.insert(
        "Fiducial.searchWidth".to_owned(),
        PipelineValue::Integer(40),
    );
    location_context.properties.insert(
        "Fiducial.searchHeight".to_owned(),
        PipelineValue::Integer(40),
    );
    location_context.properties.insert(
        "Fiducial.center".to_owned(),
        PipelineValue::Location(PipelineLocation {
            units: Some("Millimeters".to_owned()),
            x: Some(5.0),
            y: Some(-6.0),
            z: None,
            rotation: None,
        }),
    );
    let output =
        execute_pipeline_with_context(&pipeline, source.clone(), &location_context).unwrap();
    let circles = output.result("circles").unwrap().circles().unwrap();
    assert_eq!(circles.len(), 1, "{circles:?}");
    let found = circles[0];
    assert!((found.x - 150.5).abs() <= 2.0, "{found:?}");
    assert!((found.y - 120.5).abs() <= 2.0, "{found:?}");
    assert!((21.0..=27.0).contains(&found.diameter), "got {found:?}");

    // Length overrides need camera units per pixel.
    let mut missing_camera = context.clone();
    missing_camera.units_per_pixel_mm = None;
    let error = execute_pipeline_with_context(&pipeline, source, &missing_camera).unwrap_err();
    assert!(format!("{error:#}").contains("units_per_pixel_mm"));
}

#[test]
fn circular_symmetry_heat_map_modifies_image_and_can_be_disabled() {
    let source = RgbImage::from_fn(129, 129, |x, y| {
        if (f64::from(x) - 64.0).hypot(f64::from(y) - 64.0) <= 20.0 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    let mut detect = stage("DetectCircularSymmetry", "circles");
    detect.set_integer_property("minDiameter", 10).unwrap();
    detect.set_integer_property("maxDiameter", 60).unwrap();
    detect.set_integer_property("maxDistance", 6).unwrap();
    detect.set_integer_property("subSampling", 4).unwrap();
    detect.set_boolean_property("diagnostics", false).unwrap();
    detect.set_boolean_property("heatMap", true).unwrap();
    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(detect).unwrap();
    let output = execute_pipeline(&pipeline, source.clone()).unwrap();
    let circles = output.result("circles").unwrap().circles().unwrap();
    assert_eq!(circles.len(), 1, "{circles:?}");
    assert_ne!(
        output.image.as_raw(),
        source.as_raw(),
        "heatMap must write the heat overlay even when diagnostics is false"
    );

    let mut plain = stage("DetectCircularSymmetry", "circles");
    plain.set_integer_property("minDiameter", 10).unwrap();
    plain.set_integer_property("maxDiameter", 60).unwrap();
    plain.set_integer_property("maxDistance", 6).unwrap();
    plain.set_integer_property("subSampling", 4).unwrap();
    let mut plain_pipeline = CvPipeline::new();
    plain_pipeline.add_stage(plain).unwrap();
    let output = execute_pipeline(&plain_pipeline, source.clone()).unwrap();
    assert_eq!(output.image.as_raw(), source.as_raw());
}

#[test]
fn circular_symmetry_fixture_respects_multi_target_search_window() {
    let input = image::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/vision-parity/inputs/circles.png"),
    )
    .unwrap()
    .to_rgb8();
    let find = |max_diameter: i64| {
        let mut detect = stage("DetectCircularSymmetry", "circles");
        detect.set_integer_property("minDiameter", 20).unwrap();
        detect
            .set_integer_property("maxDiameter", max_diameter)
            .unwrap();
        detect.set_integer_property("maxDistance", 100).unwrap();
        detect.set_integer_property("maxTargetCount", 2).unwrap();
        detect.set_integer_property("subSampling", 4).unwrap();
        detect
            .set_string_property("symmetryScore", "OverallVarianceVsRingVarianceSum")
            .unwrap();
        let mut pipeline = CvPipeline::new();
        pipeline.add_stage(detect).unwrap();
        let output = execute_pipeline(&pipeline, input.clone()).unwrap();
        output
            .result("circles")
            .unwrap()
            .circles()
            .unwrap()
            .to_vec()
    };

    // With maxDiameter 60 the second disk peak lies on the last score-map
    // row/column, which Java's local-maxima loop does not visit. Java 21 and
    // OpenCV 4.5.5 therefore return only the first disk for these fixture
    // parameters.
    let circles = find(60);
    assert_eq!(circles.len(), 1, "{circles:?}");
    assert!((circles[0].x - 41.5).abs() <= 0.01, "{:?}", circles[0]);
    assert!((circles[0].y - 43.5).abs() <= 0.01, "{:?}", circles[0]);
    assert!(
        (circles[0].diameter - 40.0).abs() <= 0.01,
        "{:?}",
        circles[0]
    );

    // Reducing maxDiameter widens the searchable score map enough to visit
    // both peaks; the same parameters return both disks in Java and Rust.
    let circles = find(48);
    assert_eq!(circles.len(), 2, "{circles:?}");
    for (expected_x, expected_y, expected_diameter) in [(93.5, 87.5, 28.0), (41.5, 43.5, 40.0)] {
        assert!(
            circles.iter().any(|circle| {
                (circle.x - expected_x).abs() <= 0.01
                    && (circle.y - expected_y).abs() <= 0.01
                    && (circle.diameter - expected_diameter).abs() <= 0.01
            }),
            "missing ({expected_x}, {expected_y}, {expected_diameter}) in {circles:?}"
        );
    }
}
