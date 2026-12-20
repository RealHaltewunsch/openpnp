use std::fs;

use openpnp::camera::{CameraCalibration, camera_profiles};

fn write_machine(source: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, source).unwrap();
    (directory, path)
}

#[test]
fn profiles_use_reference_camera_constructor_defaults() {
    let (_directory, path) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera id="S" class="org.openpnp.machine.reference.camera.SimulatedUpCamera" name="Up Sim"/>
            <camera id="I" class="org.openpnp.machine.reference.camera.ImageCamera"/>
        </cameras></machine></openpnp-machine>"#,
    );
    let profiles = camera_profiles(&path).unwrap();
    assert_eq!(profiles.len(), 2);
    let simulated = profiles.iter().find(|profile| profile.id == "S").unwrap();
    assert_eq!(simulated.name, "Up Sim");
    assert!(!simulated.looking_down);
    assert_eq!(
        simulated
            .calibration
            .as_ref()
            .unwrap()
            .scale_mm_per_px(None, None)
            .unwrap(),
        [0.0234375; 2]
    );
    let image = profiles.iter().find(|profile| profile.id == "I").unwrap();
    assert_eq!(image.name, "I");
    assert!(image.looking_down);
    assert_eq!(
        image
            .calibration
            .as_ref()
            .unwrap()
            .scale_mm_per_px(None, None)
            .unwrap(),
        [0.04233; 2]
    );
}

#[test]
fn calibration_uses_reference_camera_legacy_camel_case_fields() {
    let (_directory, path) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera id="Camel" enableUnitsPerPixel3D="true">
                <unitsPerPixel units="Millimeters" x="0.01" y="0.02" z="0"/>
                <unitsPerPixelSecondary units="Millimeters" x="0.02" y="0.04" z="0"/>
                <cameraPrimaryZ units="Millimeters" value="10"/>
                <cameraSecondaryZ units="Millimeters" value="20"/>
                <defaultZ units="Millimeters" value="0"/>
                <headOffsets units="Millimeters" z="15"/>
            </camera>
        </cameras></machine></openpnp-machine>"#,
    );
    let calibration = CameraCalibration::load(&path, "Camel").unwrap();
    assert_eq!(
        calibration.scale_mm_per_px(None, None).unwrap(),
        [0.015, 0.03]
    );
    assert_eq!(
        calibration.scale_mm_per_px(Some(0.0), Some(10.0)).unwrap(),
        [0.01, 0.02]
    );
}
