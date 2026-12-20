use std::fs;

use openpnp::camera::homing::VisualHome;
use openpnp::camera::{CameraCalibration, camera_profiles};
use openpnp::camera_image::CameraImageTransform;
use openpnp::capture::{CameraDevice, CameraDevices};
use openpnp::model::ReferenceCamera;

fn write_machine(source: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, source).unwrap();
    (directory, path)
}

#[test]
fn reference_camera_model_exposes_advanced_vectors_and_model_settle_wait() {
    let camera = ReferenceCamera::from_xml(
        r#"<camera id="C1" settle-method="Motion" settle-time-ms="120" settle-timeout-ms="450">
            <advanced-calibration enabled="true"
                overriding-old-transforms-and-distortion-correction-settings="true"
                valid="true" alpha-percent="50"
                raw-cropped-image-width="1920" raw-cropped-image-height="1080">
                <camera-matrix length="9">1,0,0,0,1,0,0,0,1</camera-matrix>
                <distortion-coefficients length="5">0,0,0,0,0</distortion-coefficients>
                <rectification-matrix length="9">1,0,0,0,1,0,0,0,1</rectification-matrix>
                <vector-from-mach-to-phy-cam-in-mach-ref-frame length="3">1,2,3</vector-from-mach-to-phy-cam-in-mach-ref-frame>
                <unit-vector-phy-cam-Z-in-mach-ref-frame length="3">0,0,-1</unit-vector-phy-cam-Z-in-mach-ref-frame>
                <vector-from-phy-cam-to-desired-principal-point-in-phy-cam-ref-frame length="3">0,0,1</vector-from-phy-cam-to-desired-principal-point-in-phy-cam-ref-frame>
            </advanced-calibration>
        </camera>"#,
    )
    .unwrap();
    assert_eq!(camera.settle_wait_ms(), 450);
    let advanced = camera.advanced_calibration.as_ref().unwrap();
    assert_eq!(
        advanced.camera_origin_vector.as_deref(),
        Some(&[1.0, 2.0, 3.0][..])
    );
    assert_eq!(
        advanced.camera_z_unit_vector.as_deref(),
        Some(&[0.0, 0.0, -1.0][..])
    );
    assert_eq!(
        advanced.principal_point_vector.as_deref(),
        Some(&[0.0, 0.0, 1.0][..])
    );

    let fixed = ReferenceCamera::from_xml(
        r#"<camera id="C2" settle-method="FixedTime" settle-time-ms="120" settle-timeout-ms="450"/>"#,
    )
    .unwrap();
    assert_eq!(fixed.settle_wait_ms(), 120);
}

#[test]
fn calibrated_head_offsets_apply_only_when_advanced_calibration_is_applied() {
    let applied = ReferenceCamera::from_xml(
        r#"<camera id="A">
            <head-offsets units="Millimeters" x="10" y="20" z="30" rotation="45"/>
            <advanced-calibration enabled="true"
                overriding-old-transforms-and-distortion-correction-settings="true" valid="true">
                <calibrated-offsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
            </advanced-calibration>
        </camera>"#,
    )
    .unwrap();
    let offsets = applied.calibrated_head_offsets();
    assert_eq!(
        (offsets.x(), offsets.y(), offsets.z(), offsets.rotation()),
        (11.0, 22.0, 33.0, 49.0)
    );

    let disabled = ReferenceCamera::from_xml(
        r#"<camera id="B">
            <head-offsets units="Millimeters" x="10" y="20" z="30" rotation="45"/>
            <advanced-calibration enabled="false"
                overriding-old-transforms-and-distortion-correction-settings="true" valid="true">
                <calibrated-offsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
            </advanced-calibration>
        </camera>"#,
    )
    .unwrap();
    let offsets = disabled.calibrated_head_offsets();
    assert_eq!(
        (offsets.x(), offsets.y(), offsets.z(), offsets.rotation()),
        (10.0, 20.0, 30.0, 45.0)
    );
}

#[test]
fn image_transform_uses_camera_model_legacy_camel_case_fields() {
    let (_legacy_dir, legacy) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera id="C" cropWidth="3" cropHeight="2" redBalance="2" offsetX="1" flipX="true" flipY="true"/>
        </cameras></machine></openpnp-machine>"#,
    );
    let (_canonical_dir, canonical) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera id="C" crop-width="3" crop-height="2" red-balance="2" offset-x="1" flip-x="true" flip-y="true"/>
        </cameras></machine></openpnp-machine>"#,
    );
    let input = image::RgbImage::from_fn(6, 4, |x, y| image::Rgb([x as u8 * 20, y as u8 * 40, 10]));
    let legacy_output = CameraImageTransform::load(&legacy, "C")
        .unwrap()
        .transform(input.clone())
        .unwrap();
    let canonical_output = CameraImageTransform::load(&canonical, "C")
        .unwrap()
        .transform(input)
        .unwrap();
    assert_eq!(legacy_output.dimensions(), (3, 2));
    assert_eq!(legacy_output, canonical_output);
}

#[test]
fn camera_profiles_accept_model_backed_advanced_and_short_lens_distortion() {
    let (_directory, path) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera id="ADV" looking="Up">
                <units-per-pixel units="Millimeters" x="0.02" y="0.02"/>
                <head-offsets units="Millimeters" x="1" y="2" z="3"/>
                <advanced-calibration enabled="true"
                    overriding-old-transforms-and-distortion-correction-settings="true"
                    valid="true" alpha-percent="0"
                    raw-cropped-image-width="1920" raw-cropped-image-height="1080">
                    <camera-matrix length="9">2124.042398,0,959.5,0,2122.610464,1079.5,0,0,1</camera-matrix>
                    <distortion-coefficients length="4">0,0,0,0</distortion-coefficients>
                    <rectification-matrix length="9">-0.9999864,0.0034522,-0.0039121,-0.0033933,-0.9998823,-0.014961,-0.0039659,-0.0149486,0.9999999</rectification-matrix>
                    <vectorFromMachToPhyCamInMachRefFrame length="3">167.1186364,152.1950002,58.2721726</vectorFromMachToPhyCamInMachRefFrame>
                    <unitVectorPhyCamZInMachRefFrame length="3">-0.0039142,0.0149603,-0.9998804</unitVectorPhyCamZInMachRefFrame>
                    <vectorFromPhyCamToDesiredPrincipalPointInPhyCamRefFrame length="3">-0.0039659,-0.0149486,1.0</vectorFromPhyCamToDesiredPrincipalPointInPhyCamRefFrame>
                    <calibrated-offsets units="Millimeters" x="0.5" y="-0.25" z="0" rotation="0"/>
                </advanced-calibration>
            </camera>
            <camera id="LENS">
                <calibration enabled="true">
                    <camera-matrix length="9">100,0,4,0,100,3,0,0,1</camera-matrix>
                    <distortion-coefficients length="4">0,0,0,0</distortion-coefficients>
                </calibration>
            </camera>
        </cameras></machine></openpnp-machine>"#,
    );
    let profiles = camera_profiles(&path).unwrap();
    assert_eq!(profiles.len(), 2);
    for profile in &profiles {
        assert!(
            profile.transform.is_ok(),
            "{} transform: {:#}",
            profile.id,
            profile.transform.as_ref().err().unwrap()
        );
        assert!(
            profile.calibration.is_ok(),
            "{} calibration: {:#}",
            profile.id,
            profile.calibration.as_ref().err().unwrap()
        );
    }
    let calibration = CameraCalibration::load(&path, "ADV").unwrap();
    let scale = calibration.scale_mm_per_px(Some(5.6), Some(0.0)).unwrap();
    assert!(scale.iter().all(|value| value.is_finite() && *value > 0.0));
    let lens = CameraImageTransform::load(&path, "LENS").unwrap();
    let output = lens
        .transform(image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])))
        .unwrap();
    assert_eq!(output.dimensions(), (4, 4));
}

#[test]
fn homing_loads_default_camera_and_head_through_reference_models() {
    let (_directory, path) = write_machine(
        r#"<openpnp-machine><machine><heads>
            <head id="H1" visual-homing-method="ResetToFiducialLocation">
                <cameras><camera id="CAM" class="org.openpnp.machine.reference.camera.ImageCamera" looking="Down">
                    <units-per-pixel units="Millimeters" x="0.01" y="0.02"/>
                    <defaultZ units="Millimeters" value="2.5"/>
                </camera></cameras>
                <homing-fiducial-location units="Millimeters" x="5" y="6" z="0" rotation="0"/>
            </head>
        </heads></machine></openpnp-machine>"#,
    );
    let home = VisualHome::load(&path).unwrap();
    assert_eq!(home.camera_id(), "CAM");

    let (_directory, upward_path) = write_machine(
        r#"<openpnp-machine><machine><heads>
            <head id="H1" visual-homing-method="ResetToFiducialLocation">
                <cameras><camera id="CAM" class="org.openpnp.machine.reference.camera.SimulatedUpCamera">
                    <units-per-pixel units="Millimeters" x="0.01" y="0.02"/>
                </camera></cameras>
                <homing-fiducial-location units="Millimeters" x="5" y="6"/>
            </head>
        </heads></machine></openpnp-machine>"#,
    );
    let error = match VisualHome::load(&upward_path) {
        Ok(_) => panic!("upward-looking homing camera must be rejected"),
        Err(error) => error,
    };
    assert!(
        format!("{error:#}").contains("downward-looking"),
        "{error:#}"
    );
}

#[test]
fn discovery_matches_saved_capture_camera_through_reference_camera_model() {
    let (_directory, path) = write_machine(
        r#"<openpnp-machine><machine><cameras>
            <camera class="org.openpnp.machine.reference.camera.OpenPnpCaptureCamera"
                id="top" name="Top" uniqueId="USB Camera (Top) mock-two"/>
            <camera class="org.openpnp.machine.reference.camera.ImageCamera" id="img" name="Image"/>
        </cameras></machine></openpnp-machine>"#,
    );
    let devices = CameraDevices {
        backend: "dshow",
        devices: vec![CameraDevice {
            device: "@device_pnp_mock-two".to_owned(),
            name: "USB Camera (Top)".to_owned(),
        }],
    };
    let profiles = devices.match_directshow_profiles(&path).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].camera_id, "top");
    assert_eq!(profiles[0].name, "Top");
    assert_eq!(profiles[0].looking, "Down");
    assert_eq!(profiles[0].device.as_deref(), Some("@device_pnp_mock-two"));
}
