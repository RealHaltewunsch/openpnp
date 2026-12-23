use openpnp::model::{CvPipeline, CvStage, PipelineColor, PipelinePropertyKind, PipelineValue};
use openpnp::vision::pipeline::{
    StageExecutionSupport, StagePropertyType, apply_pipeline_defaults, apply_stage_defaults,
    execution_summary, pipeline_execution_summary, stage_catalog, stage_descriptor,
    validate_pipeline,
};

fn stage(class_name: &str, name: &str) -> CvStage {
    CvStage::new(class_name, name).unwrap()
}

#[test]
fn catalog_lists_core_stages_and_properties() {
    let catalog = stage_catalog();
    assert!(catalog.len() >= 25);
    let names: Vec<_> = catalog.iter().map(|stage| stage.short_name()).collect();
    for expected in [
        "ConvertColor",
        "Threshold",
        "ThresholdAdaptive",
        "BlurGaussian",
        "BlurMedian",
        "MaskCircle",
        "MaskPolygon",
        "MaskHsv",
        "DetectEdgesCanny",
        "DetectCirclesHough",
        "DrawCircles",
        "DrawContours",
        "DrawEllipses",
        "DrawRotatedRects",
        "FindContours",
        "FilterContours",
        "MinAreaRect",
        "ImageWriteDebug",
        "ScriptRun",
    ] {
        assert!(names.contains(&expected), "missing stage {expected}");
    }

    let converted = stage_descriptor("org.openpnp.vision.pipeline.stages.ConvertColor").unwrap();
    assert_eq!(converted.short_name(), "ConvertColor");
    assert_eq!(converted.category, Some("Color Space"));
    let conversion = converted.property("conversion").unwrap();
    assert_eq!(
        conversion.value_type,
        StagePropertyType::Enum(&[
            "Bgr2Gray",
            "Rgb2Gray",
            "Gray2Bgr",
            "Gray2Rgb",
            "Bgr2Hls",
            "Hls2Bgr",
            "Bgr2HlsFull",
            "Hls2BgrFull",
            "Bgr2Hsv",
            "Hsv2Bgr",
            "Bgr2HsvFull",
            "Hsv2BgrFull",
        ])
    );
    assert_eq!(
        conversion.default,
        Some(PipelineValue::String("Bgr2Gray".to_owned()))
    );
    assert_eq!(
        stage_descriptor("BlurGaussian").unwrap().short_name(),
        "BlurGaussian"
    );
    assert!(stage_descriptor("example.UnknownStage").is_none());

    let mask = stage_descriptor("MaskHsv").unwrap();
    let invert = mask.property("invert").unwrap();
    assert_eq!(invert.value_type, StagePropertyType::Boolean);
    assert_eq!(invert.default, None);
    assert_eq!(
        mask.property("auto").unwrap().default,
        Some(PipelineValue::Boolean(false))
    );
    assert_eq!(
        mask.property("hueMin").unwrap().default,
        Some(PipelineValue::Integer(31))
    );

    let draw = stage_descriptor("DrawContours").unwrap();
    assert!(draw.reference_property_required("contoursStageName"));

    for ported in [
        "ConvertColor",
        "BlurGaussian",
        "MaskCircle",
        "MaskHsv",
        "FindContours",
        "FilterContours",
        "ImageWrite",
        "DrawRotatedRects",
        "SelectSingleRect",
        "MinEnclosingCircle",
        "ConvertModelToPoints",
        "DilateModel",
        "OrientRotatedRects",
        "SizeCheck",
        "MinAreaRectContours",
    ] {
        let descriptor = stage_descriptor(ported).unwrap();
        assert_eq!(
            descriptor.execution,
            StageExecutionSupport::Ported,
            "{ported} should be ported"
        );
    }
}

trait ReferenceCheck {
    fn reference_property_required(&self, name: &str) -> bool;
}

impl ReferenceCheck for openpnp::vision::pipeline::StageDescriptor {
    fn reference_property_required(&self, name: &str) -> bool {
        self.references
            .iter()
            .any(|reference| reference.property == name && reference.required)
    }
}

#[test]
fn applies_java_defaults_to_known_stages_and_touches_nothing_else() {
    let mut blur = stage("org.openpnp.vision.pipeline.stages.BlurGaussian", "blur");
    assert!(apply_stage_defaults(&mut blur).unwrap());
    assert!(!apply_stage_defaults(&mut blur).unwrap());
    assert_eq!(blur.integer_property("kernelSize"), Some(3));
    assert_eq!(blur.string_property("propertyName"), Some("BlurGaussian"));
    assert_eq!(
        blur.property("kernelSize").unwrap().kind,
        PipelinePropertyKind::Attribute
    );

    let mut polygon = stage("MaskPolygon", "polygon");
    assert!(apply_stage_defaults(&mut polygon).unwrap());
    assert_eq!(
        polygon.color_property("color"),
        Some(&PipelineColor {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        })
    );
    assert_eq!(polygon.boolean_property("inverted"), Some(false));
    assert!(polygon.property("shapes").is_none());

    let mut find = stage("FindContours", "contours");
    find.set_string_property("retrievalMode", "Tree").unwrap();
    assert!(apply_stage_defaults(&mut find).unwrap());
    assert_eq!(find.string_property("retrievalMode"), Some("Tree"));
    assert_eq!(find.string_property("approximationMethod"), Some("None"));

    let mut custom = stage("example.CustomStage", "custom");
    custom.set_string_property("future", "value").unwrap();
    assert!(!apply_stage_defaults(&mut custom).unwrap());
    assert_eq!(custom.string_property("future"), Some("value"));

    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(stage("ConvertColor", "gray")).unwrap();
    pipeline.add_stage(stage("Threshold", "binary")).unwrap();
    pipeline
        .add_stage(stage("example.CustomStage", "custom"))
        .unwrap();
    assert_eq!(apply_pipeline_defaults(&mut pipeline).unwrap(), 2);
    assert_eq!(
        pipeline
            .stage("gray")
            .unwrap()
            .string_property("conversion"),
        Some("Bgr2Gray")
    );
    assert_eq!(
        pipeline
            .stage("binary")
            .unwrap()
            .integer_property("threshold"),
        Some(100)
    );
    assert_eq!(apply_pipeline_defaults(&mut pipeline).unwrap(), 0);
}

#[test]
fn validates_known_pipelines_tolerates_unknown_classes_and_warns_unknown_properties() {
    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(stage("ConvertColor", "gray")).unwrap();
    pipeline
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    pipeline.add_stage(stage("DrawContours", "draw")).unwrap();
    pipeline
        .stage_mut("draw")
        .unwrap()
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    pipeline
        .add_stage(stage("example.FutureStage", "future"))
        .unwrap();
    pipeline
        .stage_mut("draw")
        .unwrap()
        .set_integer_property("futureThickness", 4)
        .unwrap();

    let report = validate_pipeline(&pipeline).unwrap();
    assert_eq!(report.known_stages, 3);
    assert_eq!(report.unknown_stages, ["future"]);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("futureThickness"));
}

#[test]
fn rejects_invalid_property_values_references_and_enums() {
    let mut invalid_enum = CvPipeline::new();
    let mut convert = stage("ConvertColor", "gray");
    convert
        .set_string_property("conversion", "Bgr2Cmyk")
        .unwrap();
    invalid_enum.add_stage(convert).unwrap();
    let error = validate_pipeline(&invalid_enum).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("conversion"));
    assert!(message.contains("expected one of"));
    assert!(message.contains("Bgr2Gray"));

    let mut wrong_type = CvPipeline::new();
    let mut threshold = stage("Threshold", "binary");
    threshold.set_string_property("threshold", "high").unwrap();
    wrong_type.add_stage(threshold).unwrap();
    let error = validate_pipeline(&wrong_type).unwrap_err();
    assert!(format!("{error:#}").contains("wrong value type"));

    let mut bad_kernel = CvPipeline::new();
    let mut blur = stage("BlurGaussian", "blur");
    blur.set_integer_property("kernelSize", 4).unwrap();
    bad_kernel.add_stage(blur).unwrap();
    let error = validate_pipeline(&bad_kernel).unwrap_err();
    assert!(format!("{error:#}").contains("kernelSize must be an odd integer >= 3"));

    let mut bad_range = CvPipeline::new();
    let mut mask = stage("MaskHsv", "mask");
    mask.set_number_property("fractionToMask", 1.5).unwrap();
    bad_range.add_stage(mask).unwrap();
    let error = validate_pipeline(&bad_range).unwrap_err();
    assert!(format!("{error:#}").contains("fractionToMask"));

    let mut bad_circles = CvPipeline::new();
    let mut circles = stage("DetectCirclesHough", "circles");
    circles.set_integer_property("minDiameter", 30).unwrap();
    circles.set_integer_property("maxDiameter", 20).unwrap();
    bad_circles.add_stage(circles).unwrap();
    let error = validate_pipeline(&bad_circles).unwrap_err();
    assert!(format!("{error:#}").contains("maxDiameter 20 must be at least minDiameter 30"));

    for property in ["dp", "param1", "param2"] {
        for value in [0.0, -1.0] {
            let mut invalid_hough = CvPipeline::new();
            let mut circles = stage("DetectCirclesHough", "circles");
            circles.set_number_property(property, value).unwrap();
            invalid_hough.add_stage(circles).unwrap();
            let error = validate_pipeline(&invalid_hough).unwrap_err();
            let message = format!("{error:#}");
            assert!(
                message.contains(property) && message.contains("must be positive"),
                "{property}={value}: {message}"
            );
        }
    }
    let mut positive_hough = CvPipeline::new();
    let mut circles = stage("DetectCirclesHough", "circles");
    circles.set_number_property("param1", 0.4).unwrap();
    circles.set_number_property("param2", 0.4).unwrap();
    positive_hough.add_stage(circles).unwrap();
    assert!(validate_pipeline(&positive_hough).is_ok());

    let mut missing_reference = CvPipeline::new();
    missing_reference
        .add_stage(stage("DrawContours", "draw"))
        .unwrap();
    let error = validate_pipeline(&missing_reference).unwrap_err();
    assert!(format!("{error:#}").contains("requires property \"contoursStageName\""));

    let mut forward_reference = CvPipeline::new();
    let mut draw = stage("DrawContours", "draw");
    draw.set_string_property("contoursStageName", "contours")
        .unwrap();
    forward_reference.add_stage(draw).unwrap();
    forward_reference
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let error = validate_pipeline(&forward_reference).unwrap_err();
    assert!(format!("{error:#}").contains("not an earlier stage"));

    let mut missing_shapes = CvPipeline::new();
    missing_shapes
        .add_stage(stage("MaskPolygon", "mask"))
        .unwrap();
    let error = validate_pipeline(&missing_shapes).unwrap_err();
    assert!(format!("{error:#}").contains("requires property \"shapes\""));
}

#[test]
fn summarizes_unsupported_execution_and_reports_ported_catalog_stages() {
    let mut pipeline = CvPipeline::new();
    pipeline
        .add_stage(stage("DetectFixedCirclesHough", "fixed"))
        .unwrap();
    pipeline.add_stage(stage("ScriptRun", "script")).unwrap();
    pipeline
        .add_stage(stage("example.CustomStage", "custom"))
        .unwrap();

    let summary = execution_summary(&pipeline);
    assert_eq!(summary.total_stages, 3);
    assert_eq!(summary.executable_stages, 0);
    assert!(!summary.is_fully_executable());
    assert_eq!(summary.unknown_stages, ["custom"]);
    assert_eq!(summary.unsupported_stages.len(), 3);
    assert_eq!(
        summary.unsupported_stages[0].support,
        StageExecutionSupport::RequiresOpenCv
    );
    assert_eq!(
        summary.unsupported_stages[1].support,
        StageExecutionSupport::RequiresScripting
    );
    assert!(
        summary.unsupported_stages[2]
            .reason
            .contains("unknown stage class")
    );

    let text = pipeline_execution_summary(&pipeline);
    assert!(text.contains("3 of 3 stage(s) cannot execute in Rust"));
    assert!(text.contains("fixed (DetectFixedCirclesHough)"));
    assert!(text.contains("OpenCV"));
    assert!(text.contains("scripting engine"));
    assert!(text.contains("custom"));

    let empty = CvPipeline::new();
    let summary = execution_summary(&empty);
    assert!(summary.is_fully_executable());
    assert_eq!(summary.describe(), "pipeline has no stages");

    let ported: Vec<_> = stage_catalog()
        .iter()
        .filter(|descriptor| descriptor.is_executable())
        .map(|descriptor| descriptor.short_name())
        .collect();
    for expected in [
        "Threshold",
        "ThresholdAdaptive",
        "BlurMedian",
        "MaskPolygon",
        "MaskRectangle",
        "DetectEdgesLaplacian",
        "DetectEdgesRobertsCross",
        "DetectCirclesHough",
        "DetectLinesHough",
        "DrawCircles",
        "DrawContours",
        "DrawImageCenter",
        "HistogramEqualize",
        "Rotate",
        "Normalize",
        "SetColor",
        "ConvertColor",
        "BlurGaussian",
        "MaskCircle",
        "MaskHsv",
        "FindContours",
        "FilterContours",
        "ImageWrite",
        "DrawRotatedRects",
        "SelectSingleRect",
        "MinEnclosingCircle",
        "ConvertModelToPoints",
        "DilateModel",
        "OrientRotatedRects",
        "SizeCheck",
        "MinAreaRectContours",
        "DetectEdgesCanny",
        "DetectCircularSymmetry",
        "HistogramEqualizeAdaptive",
        "DrawEllipses",
        "ConvertModelToKeyPoints",
        "DrawKeyPoints",
        "DrawTemplateMatches",
        "FitEllipseContours",
    ] {
        assert!(ported.contains(&expected), "{expected} should be ported");
    }
    for unported in ["DetectFixedCirclesHough", "ScriptRun"] {
        assert!(
            !ported.contains(&unported),
            "{unported} should still be unported"
        );
    }
}

#[test]
fn summarizes_fully_ported_pipelines_as_executable() {
    let mut pipeline = CvPipeline::new();
    pipeline.add_stage(stage("Threshold", "binary")).unwrap();
    pipeline
        .add_stage(stage("DrawImageCenter", "center"))
        .unwrap();

    let summary = execution_summary(&pipeline);
    assert_eq!(summary.total_stages, 2);
    assert_eq!(summary.executable_stages, 2);
    assert!(summary.is_fully_executable());
    assert!(summary.unknown_stages.is_empty());
    assert!(summary.unsupported_stages.is_empty());
    assert_eq!(summary.describe(), "all 2 stage(s) can execute in Rust");
    assert_eq!(
        pipeline_execution_summary(&pipeline),
        "all 2 stage(s) can execute in Rust"
    );
}

#[test]
fn new_stage_descriptors_match_java_properties_and_defaults() {
    let min_circle = stage_descriptor("MinEnclosingCircle").unwrap();
    assert_eq!(min_circle.execution, StageExecutionSupport::Ported);
    assert_eq!(
        min_circle.property("thresholdMin").unwrap().default,
        Some(PipelineValue::Integer(0))
    );
    assert_eq!(
        min_circle.property("thresholdMax").unwrap().default,
        Some(PipelineValue::Integer(0))
    );
    let mut circle_stage = stage("MinEnclosingCircle", "circle");
    assert!(apply_stage_defaults(&mut circle_stage).unwrap());
    assert_eq!(circle_stage.integer_property("thresholdMin"), Some(0));
    assert_eq!(circle_stage.integer_property("thresholdMax"), Some(0));

    let convert = stage_descriptor("ConvertModelToPoints").unwrap();
    assert_eq!(convert.execution, StageExecutionSupport::Ported);
    assert_eq!(convert.property("modelStageName").unwrap().default, None);
    assert!(
        convert
            .references
            .iter()
            .any(|reference| reference.property == "modelStageName" && !reference.required)
    );

    let dilate = stage_descriptor("DilateModel").unwrap();
    assert_eq!(dilate.execution, StageExecutionSupport::Ported);
    assert_eq!(
        dilate.property("dilate").unwrap().default,
        Some(PipelineValue::Integer(0))
    );
    assert_eq!(dilate.property("modelStageName").unwrap().default, None);
    assert!(
        dilate
            .references
            .iter()
            .any(|reference| reference.property == "modelStageName" && !reference.required)
    );

    let size = stage_descriptor("SizeCheck").unwrap();
    assert_eq!(size.execution, StageExecutionSupport::Ported);
    assert_eq!(
        size.property("tolerance").unwrap().default,
        Some(PipelineValue::Integer(5))
    );
    assert_eq!(
        size.property("sizeW").unwrap().default,
        Some(PipelineValue::Integer(7))
    );
    assert_eq!(
        size.property("sizeH").unwrap().default,
        Some(PipelineValue::Integer(28))
    );
    let mut size_stage = stage("SizeCheck", "size");
    assert!(apply_stage_defaults(&mut size_stage).unwrap());
    assert_eq!(size_stage.integer_property("tolerance"), Some(5));
    assert_eq!(size_stage.integer_property("sizeW"), Some(7));
    assert_eq!(size_stage.integer_property("sizeH"), Some(28));

    let min_rect = stage_descriptor("MinAreaRectContours").unwrap();
    assert_eq!(min_rect.execution, StageExecutionSupport::Ported);
    assert_eq!(
        min_rect.property("contoursStageName").unwrap().default,
        None
    );
    assert!(
        min_rect
            .references
            .iter()
            .any(|reference| reference.property == "contoursStageName" && !reference.required)
    );

    let orient = stage_descriptor("OrientRotatedRects").unwrap();
    assert_eq!(orient.execution, StageExecutionSupport::Ported);
    assert_eq!(
        orient.property("orientation").unwrap().value_type,
        StagePropertyType::Enum(&["Landscape", "Portrait", "SnapToAngle"])
    );
    assert_eq!(
        orient.property("orientation").unwrap().default,
        Some(PipelineValue::String("Landscape".to_owned()))
    );
    assert_eq!(
        orient.property("negateAngle").unwrap().default,
        Some(PipelineValue::Boolean(false))
    );
    assert_eq!(
        orient.property("snapAngle").unwrap().default,
        Some(PipelineValue::Integer(0))
    );
    assert_eq!(
        orient.property("rotatedRectsStageName").unwrap().default,
        None
    );
    assert!(
        orient
            .references
            .iter()
            .any(|reference| reference.property == "rotatedRectsStageName" && !reference.required)
    );
    let mut orient_stage = stage("OrientRotatedRects", "orient");
    assert!(apply_stage_defaults(&mut orient_stage).unwrap());
    assert_eq!(
        orient_stage.string_property("orientation"),
        Some("Landscape")
    );
    assert_eq!(orient_stage.boolean_property("negateAngle"), Some(false));
    assert_eq!(orient_stage.integer_property("snapAngle"), Some(0));
}

#[test]
fn validates_new_stage_enums_types_and_optional_references() {
    let mut invalid_orientation = CvPipeline::new();
    let mut orient = stage("OrientRotatedRects", "orient");
    orient
        .set_string_property("orientation", "UpsideDown")
        .unwrap();
    invalid_orientation.add_stage(orient).unwrap();
    let error = validate_pipeline(&invalid_orientation).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("orientation"));
    assert!(message.contains("expected one of"));

    let mut optional_reference = CvPipeline::new();
    optional_reference
        .add_stage(stage("MinAreaRectContours", "rects"))
        .unwrap();
    optional_reference
        .add_stage(stage("OrientRotatedRects", "orient"))
        .unwrap();
    let report = validate_pipeline(&optional_reference).unwrap();
    assert_eq!(report.known_stages, 2);
    assert!(report.warnings.is_empty());

    let mut forward_reference = CvPipeline::new();
    let mut dilate = stage("DilateModel", "dilate");
    dilate
        .set_string_property("modelStageName", "circles")
        .unwrap();
    forward_reference.add_stage(dilate).unwrap();
    forward_reference
        .add_stage(stage("DetectCirclesHough", "circles"))
        .unwrap();
    let error = validate_pipeline(&forward_reference).unwrap_err();
    assert!(format!("{error:#}").contains("not an earlier stage"));

    let mut valid_models = CvPipeline::new();
    valid_models
        .add_stage(stage("DetectCirclesHough", "circles"))
        .unwrap();
    let mut convert = stage("ConvertModelToPoints", "points");
    convert
        .set_string_property("modelStageName", "circles")
        .unwrap();
    valid_models.add_stage(convert).unwrap();
    let mut dilate = stage("DilateModel", "dilate");
    dilate
        .set_string_property("modelStageName", "circles")
        .unwrap();
    dilate.set_integer_property("dilate", -2).unwrap();
    valid_models.add_stage(dilate).unwrap();
    assert_eq!(validate_pipeline(&valid_models).unwrap().known_stages, 3);

    let mut contour_pipeline = CvPipeline::new();
    contour_pipeline
        .add_stage(stage("FindContours", "contours"))
        .unwrap();
    let mut rects = stage("MinAreaRectContours", "rects");
    rects
        .set_string_property("contoursStageName", "contours")
        .unwrap();
    contour_pipeline.add_stage(rects).unwrap();
    let mut single = stage("SelectSingleRect", "single");
    single.set_integer_property("position", -1).unwrap();
    single
        .set_string_property("rotatedRectsStageName", "rects")
        .unwrap();
    contour_pipeline.add_stage(single).unwrap();
    assert_eq!(
        validate_pipeline(&contour_pipeline).unwrap().known_stages,
        3
    );

    let mut wrong_type = CvPipeline::new();
    let mut size = stage("SizeCheck", "size");
    size.set_string_property("tolerance", "wide").unwrap();
    wrong_type.add_stage(size).unwrap();
    let error = validate_pipeline(&wrong_type).unwrap_err();
    assert!(format!("{error:#}").contains("wrong value type"));

    let mut forward_points = CvPipeline::new();
    let mut model = stage("ConvertModelToPoints", "points");
    model
        .set_string_property("modelStageName", "later")
        .unwrap();
    forward_points.add_stage(model).unwrap();
    forward_points
        .add_stage(stage("DetectCirclesHough", "later"))
        .unwrap();
    let error = validate_pipeline(&forward_points).unwrap_err();
    assert!(format!("{error:#}").contains("not an earlier stage"));
}
