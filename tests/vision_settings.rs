use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::model::{Length, LengthUnit, VisionSettings};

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
