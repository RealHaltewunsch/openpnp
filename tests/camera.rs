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
