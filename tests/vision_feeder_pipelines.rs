use std::{fs, path::PathBuf};

use image::{Rgb, RgbImage};
use openpnp::{
    model::CvPipeline,
    vision::{
        pipeline::{StageExecutionSupport, execution_summary, stage_descriptor, validate_pipeline},
        pipeline_exec::{PipelineContext, execute_pipeline, execute_pipeline_with_context},
    },
};

fn feeder_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/main/resources/org/openpnp/machine/reference/feeder")
}

fn load_feeder_pipeline(name: &str) -> CvPipeline {
    let path = feeder_dir().join(name);
    let xml = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
    CvPipeline::from_xml_str(&xml).unwrap_or_else(|error| panic!("{name}: {error:#}"))
}

fn custom_pipeline(stages: &str) -> CvPipeline {
    CvPipeline::from_xml_str(&format!(
        r#"<cv-pipeline><stages>{stages}</stages></cv-pipeline>"#
    ))
    .unwrap()
}

fn fill_rect(image: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            image.put_pixel(x, y, Rgb(color));
        }
    }
}

#[test]
fn default_loose_part_and_heap_feeder_pipelines_are_fully_executable() {
    let pipelines = [
        "ReferenceLoosePartFeeder-DefaultPipeline.xml",
        "AdvancedLoosePartFeeder-DefaultPipeline.xml",
        "AdvancedLoosePartFeeder-DefaultTrainingPipeline.xml",
        "HeapFeeder-Part-BLACK-Pipeline.xml",
        "HeapFeeder-Part-GREEN-Pipeline.xml",
        "HeapFeeder-Part-WHITE-Pipeline.xml",
        "HeapFeeder-Training-BLACK-Pipeline.xml",
        "HeapFeeder-Training-GREEN-Pipeline.xml",
        "HeapFeeder-Training-WHITE-Pipeline.xml",
        "HeapFeeder-DropBox-BLACK-Pipeline.xml",
        "HeapFeeder-DropBox-GREEN-Pipeline.xml",
        "HeapFeeder-DropBox-WHITE-Pipeline.xml",
    ];
    for name in pipelines {
        let pipeline = load_feeder_pipeline(name);
        let report = validate_pipeline(&pipeline)
            .unwrap_or_else(|error| panic!("{name} validation failed: {error:#}"));
        assert!(
            report.unknown_stages.is_empty(),
            "{name} has unknown stages: {:?}",
            report.unknown_stages
        );
        let summary = execution_summary(&pipeline);
        assert!(
            summary.is_fully_executable(),
            "{name} still has unsupported stages: {}",
            summary.describe()
        );
        assert_eq!(summary.executable_stages, pipeline.stages.len(), "{name}");
        assert!(summary.unknown_stages.is_empty(), "{name}");
    }
}

#[test]
fn loose_part_default_pipeline_finds_the_synthetic_part() {
    let pipeline = load_feeder_pipeline("ReferenceLoosePartFeeder-DefaultPipeline.xml");
    let mut image = RgbImage::from_pixel(200, 160, Rgb([150, 150, 150]));
    // Dark body of the resistor, flanked by bright electrodes. The combined
    // foreground area is about 576 px and lies inside FilterContours' 500..1500 range.
    fill_rect(&mut image, 80, 68, 103, 87, [20, 20, 20]);
    fill_rect(&mut image, 76, 72, 79, 83, [250, 250, 250]);
    fill_rect(&mut image, 104, 72, 107, 83, [250, 250, 250]);

    let output = execute_pipeline(&pipeline, image).unwrap();
    for expected in [
        "capture",
        "gray",
        "highlights",
        "recall1",
        "lowlights",
        "combined",
        "merged",
        "contours",
        "filtered_contours",
        "rects",
        "oriented_rects",
        "results",
    ] {
        assert!(
            output
                .completed_stages
                .iter()
                .any(|stage| stage == expected),
            "missing executed stage {expected}: {:?}",
            output.completed_stages
        );
    }
    let rects = output
        .result("results")
        .expect("missing results stage")
        .rotated_rects()
        .expect("results stage is not a rotated-rect list");
    assert!(!rects.is_empty(), "synthetic resistor was not detected");
    let best = rects
        .iter()
        .min_by(|a, b| {
            let da = (a.x - 92.0).hypot(a.y - 78.0);
            let db = (b.x - 92.0).hypot(b.y - 78.0);
            da.total_cmp(&db)
        })
        .unwrap();
    assert!(
        (best.x - 92.0).abs() < 3.0 && (best.y - 78.0).abs() < 3.0,
        "unexpected part center {best:?}"
    );
    let long = best.width.max(best.height);
    let short = best.width.min(best.height);
    assert!(
        (24.0..=40.0).contains(&long) && (14.0..=24.0).contains(&short),
        "unexpected part size {best:?}"
    );
    assert!(best.angle.is_finite());
}

#[test]
fn template_write_read_debug_and_part_template_match_execute() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let templates = root.join("templates");
    let new_templates = templates.join("new");
    let debug = root.join("debug");
    let source = RgbImage::from_fn(12, 8, |x, y| {
        Rgb([(30 + x * 10) as u8, (20 + y * 10) as u8, 40])
    });

    let write = custom_pipeline(
        r#"<cv-stage class="org.openpnp.vision.pipeline.stages.WritePartTemplateImage"
            name="write" enabled="true" template-file="" extension=".png" prefix="top-"
            as-package="false"/>"#,
    );
    let context = PipelineContext {
        configuration_directory: Some(root.to_path_buf()),
        part_id: Some("P1".to_owned()),
        package_id: Some("PKG1".to_owned()),
        debug_directory: Some(debug.clone()),
        units_per_pixel_mm: None,
        ..PipelineContext::default()
    };
    execute_pipeline_with_context(&write, source.clone(), &context).unwrap();
    let written = new_templates.join("top-P1.png");
    assert!(
        written.exists(),
        "missing written template {}",
        written.display()
    );
    assert_eq!(image::open(&written).unwrap().to_rgb8(), source);

    let read = custom_pipeline(&format!(
        r#"<cv-stage class="org.openpnp.vision.pipeline.stages.ReadPartTemplateImage"
            name="template" enabled="true" template-file="{}" extension=".png" prefix="top-"
            log="false"/>"#,
        new_templates.display()
    ));
    let output = execute_pipeline_with_context(&read, RgbImage::new(20, 20), &context).unwrap();
    assert_eq!(output.image, source);
    let rect = output
        .result("template")
        .expect("missing template result")
        .rotated_rect()
        .expect("template result is not a single rotated rect");
    assert_eq!((rect.width, rect.height, rect.angle), (12.0, 8.0, 0.0));

    let debug_pipeline = custom_pipeline(
        r#"<cv-stage class="org.openpnp.vision.pipeline.stages.ImageWriteDebug"
            name="debug" enabled="true" prefix="dbg_" suffix=".png"/>"#,
    );
    execute_pipeline_with_context(&debug_pipeline, source.clone(), &context).unwrap();
    let debug_files: Vec<_> = fs::read_dir(&debug)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        debug_files
            .iter()
            .any(|name| name.to_string_lossy().starts_with("dbg_")),
        "missing debug image: {debug_files:?}"
    );

    // Match the written template against a bright rectangle in a larger image.
    let template_path = templates.join("part.png");
    let mut template = RgbImage::from_pixel(12, 8, Rgb([0, 0, 0]));
    fill_rect(&mut template, 0, 0, 11, 7, [255, 255, 255]);
    template.save(&template_path).unwrap();
    let mut frame = RgbImage::from_pixel(64, 48, Rgb([0, 0, 0]));
    fill_rect(&mut frame, 26, 20, 37, 27, [255, 255, 255]);
    let match_pipeline = custom_pipeline(&format!(
        r#"
        <cv-stage class="org.openpnp.vision.pipeline.stages.ImageCapture"
            name="capture" enabled="true" settle-first="true"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.ReadPartTemplateImage"
            name="template" enabled="true" template-file="{}" extension=".png" log="false"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.ImageRecall"
            name="recall-frame" enabled="true" image-stage-name="capture"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold"
            name="binary" enabled="true" threshold="100" auto="false" invert="false"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.FindContours"
            name="contours" enabled="true" retrieval-mode="External" approximation-method="Simple"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.FilterContours"
            name="filtered" enabled="true" contours-stage-name="contours" min-area="50.0" max-area="200.0"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.MinAreaRectContours"
            name="rects" enabled="true" contours-stage-name="filtered"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.MatchPartTemplate"
            name="matched" enabled="true" template-stage-name="template" model-stage-name="rects"
            threshold="0.2" log="false"/>
        "#,
        template_path.display()
    ));
    let output = execute_pipeline(&match_pipeline, frame).unwrap();
    let matches = output
        .result("matched")
        .expect("missing template match result")
        .rotated_rects()
        .expect("template match is not a rotated-rect list");
    assert_eq!(matches.len(), 1, "unexpected template matches: {matches:?}");
    assert!(
        (matches[0].x - 31.5).abs() < 2.0 && (matches[0].y - 23.5).abs() < 2.0,
        "unexpected match center: {:?}",
        matches[0]
    );
}

#[test]
fn affine_warp_unwarp_and_read_model_property_execute() {
    let warp = stage_descriptor("AffineWarp").unwrap();
    assert_eq!(warp.execution, StageExecutionSupport::Ported);
    let unwarp = stage_descriptor("AffineUnwarp").unwrap();
    assert_eq!(unwarp.execution, StageExecutionSupport::Ported);
    let property = stage_descriptor("ReadModelProperty").unwrap();
    assert_eq!(property.execution, StageExecutionSupport::Ported);

    let mut source = RgbImage::from_pixel(80, 60, Rgb([0, 0, 0]));
    fill_rect(&mut source, 35, 25, 44, 34, [255, 255, 255]);
    let pipeline = custom_pipeline(
        r#"
        <cv-stage class="org.openpnp.vision.pipeline.stages.AffineWarp"
            name="warp" enabled="true" length-unit="Millimeters"
            x-0="-1.0" y-0="0.5" x-1="1.0" y-1="0.5" x-2="-1.0" y-2="-0.5"
            scale="1.0" rectify="true" region-of-interest-property="regionOfInterest"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.ConvertColor"
            name="gray" enabled="true" conversion="Bgr2Gray"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold"
            name="binary" enabled="true" threshold="100" auto="false" invert="false"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.FindContours"
            name="contours" enabled="true" retrieval-mode="External" approximation-method="Simple"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.FilterContours"
            name="filtered" enabled="true" contours-stage-name="contours" min-area="50.0" max-area="200.0"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.MinAreaRectContours"
            name="rects" enabled="true" contours-stage-name="filtered"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.AffineUnwarp"
            name="unwarped" enabled="true" warp-stage-name="warp" results-stage-name="rects"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.ReadModelProperty"
            name="center-x" enabled="true" model-stage-name="unwarped" property-name="x"/>
        <cv-stage class="org.openpnp.vision.pipeline.stages.ReadModelProperty"
            name="center-y" enabled="true" model-stage-name="unwarped" property-name="y"/>
        "#,
    );
    let context = PipelineContext {
        units_per_pixel_mm: Some([0.05, 0.05]),
        ..PipelineContext::default()
    };
    let output = execute_pipeline_with_context(&pipeline, source, &context).unwrap();
    assert!(
        output
            .result("warp")
            .and_then(|result| result.affine_transform())
            .is_some(),
        "AffineWarp did not publish a transform model"
    );
    let rects = output
        .result("unwarped")
        .expect("missing unwarped result")
        .rotated_rects()
        .expect("unwarped result is not a rotated-rect list");
    assert_eq!(rects.len(), 1, "unexpected unwarped rects: {rects:?}");
    let x = output
        .result("center-x")
        .expect("missing center-x result")
        .number()
        .expect("center-x is not a number");
    let y = output
        .result("center-y")
        .expect("missing center-y result")
        .number()
        .expect("center-y is not a number");
    assert!(
        (x - 39.5).abs() < 1.5 && (y - 29.5).abs() < 1.5,
        "unwarped center ({x}, {y}) did not map back to the source part"
    );
}
