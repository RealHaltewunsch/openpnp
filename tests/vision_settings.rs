use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::model::{Length, LengthUnit, PipelineStage, VisionPipeline, VisionSettings};

fn write_required(directory: &Path) {
    fs::write(
        directory.join("machine.xml"),
        "<openpnp-machine><machine></machine></openpnp-machine>",
    )
    .unwrap();
    fs::write(
        directory.join("parts.xml"),
        "<openpnp-parts></openpnp-parts>",
    )
    .unwrap();
    fs::write(
        directory.join("packages.xml"),
        "<openpnp-packages></openpnp-packages>",
    )
    .unwrap();
}

#[test]
fn configuration_loads_vision_settings_models_with_legacy_fields() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings"
                id="BVS_Default" name="Default Bottom" enabled="true"
                pre-rotate-usage="AlwaysOff" check-part-size-method="PadExtents"
                check-size-tolerance-percent="25" max-rotation="Full">
                <vision-offset units="Millimeters" x="1.5" y="2.5"/>
                <cv-pipeline/>
            </visionSettings>
            <vision-settings class="org.openpnp.model.FiducialVisionSettings"
                id="FVS_Default" name="Default Fiducial" enabled="false"
                parallaxAngle="0.75" maxVisionPasses="5">
                <parallax-diameter units="Millimeters" value="2.0"/>
                <max-linear-offset units="Microns" value="300"/>
            </vision-settings>
        </openpnp-vision-settings>"#,
    )
    .unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    let settings = configuration.vision_settings();
    assert_eq!(settings.len(), 2);
    assert_eq!(settings[0].id, "BVS_Default");
    assert_eq!(settings[0].name.as_deref(), Some("Default Bottom"));
    assert!(settings[0].enabled);
    assert_eq!(
        settings[0].class_name.as_deref(),
        Some("org.openpnp.model.BottomVisionSettings")
    );
    let bottom = settings[0].bottom().unwrap();
    assert_eq!(bottom.vision_offset.x(), 1.5);
    assert!(bottom.asymmetric);
    assert!(settings[0].pipeline.as_ref().unwrap().stages.is_empty());

    assert_eq!(settings[1].id, "FVS_Default");
    assert!(!settings[1].enabled);
    let fiducial = settings[1].fiducial().unwrap();
    assert_eq!(
        fiducial.parallax_diameter,
        Length::new(2.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        fiducial.max_linear_offset,
        Length::new(300.0, LengthUnit::Microns)
    );
    assert_eq!(fiducial.parallax_angle, 0.75);
    assert_eq!(fiducial.max_vision_passes, 5);

    assert!(configuration.vision_settings_by_id("bvs_default").is_some());
    assert!(configuration.vision_settings_by_id("missing").is_none());
}

#[test]
fn configuration_rejects_malformed_or_duplicate_vision_settings() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="Same"/>
            <visionSettings class="org.openpnp.model.FiducialVisionSettings" id="same"/>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate vision settings ID"));

    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <unknown id="X"/>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("unexpected element <unknown>"));

    fs::remove_file(directory.path().join("vision-settings.xml")).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.vision_settings().is_empty());
}

#[test]
fn model_round_trips_typed_enums_defaults_and_unknown_classes() {
    let settings = VisionSettings::from_xml(
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.FiducialVisionSettings" id="FVS_Stock"/>
            <visionSettings class="org.openpnp.model.OnnxBottomVisionSettings" id="OBV_Default"/>
            <visionSettings class="example.FutureVisionSettings" id="Future_1"/>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    assert!(settings[0].is_fiducial());
    assert!(settings[0].is_stock());
    assert_eq!(
        settings[0].fiducial().unwrap().max_linear_offset,
        Length::new(0.2, LengthUnit::Millimeters)
    );
    assert!(settings[1].is_bottom());
    assert!(!settings[1].use_pipeline());
    assert!(!settings[2].is_bottom());
    assert!(settings[2].fiducial().is_none());
    assert!(settings[2].use_pipeline());
    assert_eq!(
        settings[2].class_name.as_deref(),
        Some("example.FutureVisionSettings")
    );
}

#[test]
fn configuration_loads_structural_pipeline_with_nested_values() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="BVS_Default" enabled="true">
                <cv-pipeline>
                    <stages>
                        <cv-stage class="org.openpnp.vision.pipeline.stages.DrawCircles"
                                  name="display" enabled="true" circles-stage-name="results" thickness="2">
                            <color r="255" g="0" b="51" a="255"/>
                            <custom-property mode="keep"><nested>value</nested></custom-property>
                        </cv-stage>
                        <cv-stage class="example.Disabled" name="off" enabled="false"/>
                    </stages>
                </cv-pipeline>
                <pipelineParameterAssignments>
                    <entry><string>threshold</string><int>120</int></entry>
                </pipelineParameterAssignments>
            </visionSettings>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let settings = &configuration.vision_settings()[0];
    let pipeline = settings.pipeline.as_ref().unwrap();
    assert_eq!(pipeline.stages.len(), 2);
    let stage = &pipeline.stages[0];
    assert_eq!(stage.name, "display");
    assert_eq!(
        stage.class_name,
        "org.openpnp.vision.pipeline.stages.DrawCircles"
    );
    assert!(stage.enabled);
    assert_eq!(stage.string_property("circles-stage-name"), Some("results"));
    assert_eq!(stage.integer_property("thickness"), Some(2));
    let color = stage.color_property("color").unwrap();
    assert_eq!((color.r, color.g, color.b, color.a), (255, 0, 51, 255));
    let custom = stage.object_property("custom-property").unwrap();
    assert_eq!(custom.attributes[0].name, "mode");
    assert_eq!(custom.attributes[0].value, "keep");
    assert_eq!(custom.children[0].name, "nested");
    assert_eq!(custom.children[0].text.as_deref(), Some("value"));
    assert!(!pipeline.stages[1].enabled);
    assert_eq!(settings.pipeline_parameter_assignments.len(), 1);

    let xml = pipeline.to_xml_string().unwrap();
    assert!(xml.contains("<color r=\"255\" g=\"0\" b=\"51\" a=\"255\"/>"));
    assert!(xml.contains("<custom-property mode=\"keep\">"));
    let reparsed = VisionPipeline::from_xml_str(&xml).unwrap();
    assert_eq!(&reparsed, pipeline);
}

#[test]
fn pipeline_model_edits_stages_and_properties_through_public_api() {
    let mut pipeline = VisionPipeline::from_xml_str(
        r#"<pipeline><stages><cv-stage class="example.Existing" name="base"/></stages></pipeline>"#,
    )
    .unwrap();
    let mut stage = PipelineStage::new("example.Detect", "detect").unwrap();
    stage.set_number_property("threshold", 12.5).unwrap();
    stage.set_color_property("color", [1, 2, 3, 4]).unwrap();
    stage.set_string_property("label", "part").unwrap();
    stage.set_integer_property("count", 3).unwrap();
    stage.set_boolean_property("invert", true).unwrap();
    pipeline.add_stage(stage).unwrap();
    let added = pipeline.stage("detect").unwrap();
    assert_eq!(added.number_property("threshold"), Some(12.5));
    assert_eq!(added.color_property("color").unwrap().r, 1);
    assert_eq!(added.string_property("label"), Some("part"));
    assert_eq!(added.integer_property("count"), Some(3));
    assert_eq!(added.boolean_property("invert"), Some(true));

    let duplicate = PipelineStage::new("example.Other", "detect").unwrap();
    let error = pipeline.add_stage(duplicate).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate pipeline stage name"));
    assert!(PipelineStage::new("example.Bad", "  ").is_err());
    assert!(PipelineStage::new("", "bad").is_err());

    pipeline
        .insert_stage(0, PipelineStage::new("example.First", "first").unwrap())
        .unwrap();
    assert_eq!(pipeline.stages[0].name, "first");
    pipeline.reorder_stage(0, 2).unwrap();
    assert_eq!(pipeline.stages[2].name, "first");
    let removed = pipeline.remove_stage("first").unwrap();
    assert_eq!(removed.name, "first");
    assert!(pipeline.remove_stage("missing").is_err());

    let editable = pipeline.stage_mut("detect").unwrap();
    assert!(editable.set_number_property("bad name", 1.0).is_err());
    assert!(
        editable
            .set_number_property("infinite", f64::INFINITY)
            .is_err()
    );
    assert!(editable.remove_property("missing").is_err());
    assert!(
        editable
            .set_color_property("threshold", [1, 2, 3, 4])
            .is_err()
    );

    let xml = pipeline.to_xml_string_with_root("pipeline").unwrap();
    assert!(xml.starts_with("<pipeline>"));
    let reparsed = VisionPipeline::from_xml_str(&xml).unwrap();
    assert_eq!(reparsed, pipeline);
    assert!(pipeline.to_xml_string_with_root("bad").is_err());
    assert!(VisionPipeline::from_xml_str("<other/>").is_err());
}
