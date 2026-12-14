use std::path::Path;

use openpnp::camera::CameraCalibration;

#[test]
fn uses_the_reference_bottom_cameras_calibrated_scale() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/test/resources/config/JobProcessorTest/machine.xml");
    let calibration = CameraCalibration::load(path, "C2").unwrap();
    let frame = calibration.frame([640, 480], None, None).unwrap();
    assert_eq!(frame.scale_mm_per_px, [0.0134375; 2]);

    let original = [440.0, 140.0];
    let offset = frame.pixel_offset_mm(original);
    assert!((offset[0] - 1.6125).abs() < 1e-8);
    assert!((offset[1] - 1.34375).abs() < 1e-8);
    assert_eq!(frame.pixel_at_offset(offset), original);
}

#[test]
fn interpolates_using_absolute_object_and_physical_camera_z() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/depth-camera.xml");
    let calibration = CameraCalibration::load(path, "C1").unwrap();
    let frame = calibration.frame([640, 480], None, None).unwrap();
    assert_eq!(frame.scale_mm_per_px, [0.015, 0.03]);

    let frame = calibration
        .frame([640, 480], Some(0.0), Some(10.0))
        .unwrap();
    assert_eq!(frame.scale_mm_per_px, [0.01, 0.02]);
}

#[test]
fn crops_balances_offsets_and_flips_raw_camera_pixels_in_openpnp_order() {
    use image::{Rgb, RgbImage};
    use openpnp::camera_image::CameraImageTransform;

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image-camera.xml");
    let input = RgbImage::from_fn(6, 4, |x, y| Rgb([x as u8 * 20, y as u8 * 40, 10]));
    let output = CameraImageTransform::load(&fixture, "crop")
        .unwrap()
        .transform(input.clone())
        .unwrap();
    assert_eq!(output.dimensions(), (3, 2));
    assert_eq!(output.get_pixel(0, 0).0, [120, 80, 10]);
    assert_eq!(output.get_pixel(1, 0).0, [80, 80, 10]);
    assert_eq!(output.get_pixel(2, 0).0, [0, 0, 0]);
    assert_eq!(output.get_pixel(0, 1).0, [120, 40, 10]);

    let correction = CameraImageTransform::load(fixture, "lens").unwrap();
    assert_eq!(correction.transform(input.clone()).unwrap(), input);
}

#[test]
fn lists_head_and_machine_profiles_with_ids_and_names() {
    use openpnp::camera::camera_profiles;
    let profiles =
        camera_profiles("src/test/resources/config/JobProcessorTest/machine.xml").unwrap();
    let mut names: Vec<_> = profiles
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    names.sort();
    assert_eq!(names, [("C1", "Top"), ("C2", "Bottom")]);
    let anonymous = camera_profiles("tests/fixtures/depth-camera.xml").unwrap();
    assert_eq!(anonymous[0].name, "C1");
}

#[test]
fn validates_each_profile_before_capture_and_rejects_duplicate_ids() {
    use openpnp::camera::camera_profiles;
    let dir = tempfile::tempdir().unwrap();
    let machine = dir.path().join("machine.xml");
    let source = r#"<openpnp-machine><machine><cameras>
        <camera id="broken" scale-width="10000" scale-height="100"/>
        <camera id="good"/>
    </cameras></machine></openpnp-machine>"#;
    std::fs::write(&machine, source).unwrap();
    let profiles = camera_profiles(&machine).unwrap();
    assert!(profiles[0].transform.is_err());
    assert!(profiles[1].transform.is_ok());
    assert!(
        profiles[1]
            .calibration
            .as_ref()
            .unwrap()
            .scale_mm_per_px(None, None)
            .is_err()
    );
    std::fs::write(&machine, source.replace("good", "broken")).unwrap();
    assert!(camera_profiles(&machine).is_err());
}
