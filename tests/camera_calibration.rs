use std::fs;

use image::{Rgb, RgbImage};
use openpnp::camera_image::{CameraImageTransform, verify_lens_map};

// Calibration recorded by the Java `BottomCalibrationGeometryTest`: the
// archived rectification contains a small tilt and a mirror.
const PHYSICAL: [f64; 9] = [1282.71, 0.0, 959.5, 0.0, 1282.56, 539.5, 0.0, 0.0, 1.0];
const RECTIFICATION: [f64; 9] = [
    0.9999930292549285,
    -0.0007230876335744774,
    -0.003667538457153849,
    -0.0007889453539192408,
    -0.9998377986426046,
    -0.01799397196169412,
    0.003653661166406762,
    -0.01799921598920978,
    1.0,
];
const IMAGE_SIZE: [u32; 2] = [1920, 1080];
const PRINCIPAL_POINT: [f64; 3] = [0.0, 0.0, 1.0];

#[test]
fn rejects_recorded_fold_and_accepts_simpler_fits_across_the_frame() {
    let folded = [-0.431115612, 0.413376200, 0.0, 0.0, -0.809597521];
    assert!(
        verify_lens_map(
            &PHYSICAL,
            &folded,
            &RECTIFICATION,
            IMAGE_SIZE,
            PRINCIPAL_POINT
        )
        .is_err(),
        "the recorded fold must be rejected"
    );

    let simpler = [-0.406152632, 0.142539659, 0.0, 0.0, 0.0];
    verify_lens_map(
        &PHYSICAL,
        &simpler,
        &RECTIFICATION,
        IMAGE_SIZE,
        PRINCIPAL_POINT,
    )
    .unwrap();

    let zero = [0.0; 5];
    verify_lens_map(
        &PHYSICAL,
        &zero,
        &RECTIFICATION,
        IMAGE_SIZE,
        PRINCIPAL_POINT,
    )
    .unwrap();
}

#[test]
fn rejects_invalid_physical_intrinsics_and_offsensor_principal_point() {
    let zero = [0.0; 5];
    let mut bad = PHYSICAL;
    bad[0] = 0.0;
    assert!(verify_lens_map(&bad, &zero, &RECTIFICATION, IMAGE_SIZE, PRINCIPAL_POINT).is_err());

    let mut off_sensor = PHYSICAL;
    off_sensor[2] = 1920.0;
    assert!(
        verify_lens_map(
            &off_sensor,
            &zero,
            &RECTIFICATION,
            IMAGE_SIZE,
            PRINCIPAL_POINT
        )
        .is_err()
    );
}

#[test]
fn rejects_rectification_that_points_away_from_the_scene() {
    // A 180-degree rotation about the physical X axis points Z backwards, so
    // the rectified preview lies behind the camera.
    let behind = [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, -1.0];
    let zero = [0.0; 5];
    assert!(verify_lens_map(&PHYSICAL, &zero, &behind, IMAGE_SIZE, PRINCIPAL_POINT).is_err());
}

#[test]
fn saved_override_without_applied_calibration_keeps_legacy_flip_transforms() {
    let directory = tempfile::tempdir().unwrap();
    let machine = directory.path().join("machine.xml");
    fs::write(
        &machine,
        r#"<openpnp-machine><machine><cameras>
            <camera class="org.openpnp.machine.reference.camera.ImageCamera" id="IMG"
                flip-x="true" flip-y="true">
                <advanced-calibration enabled="false"
                    overriding-old-transforms-and-distortion-correction-settings="true"
                    valid="false" data-available="false">
                    <camera-matrix length="9">1,0,0,0,1,0,0,0,1</camera-matrix>
                    <distortion-coefficients length="5">0,0,0,0,0</distortion-coefficients>
                    <rectification-matrix length="9">1,0,0,0,1,0,0,0,1</rectification-matrix>
                </advanced-calibration>
            </camera>
        </cameras></machine></openpnp-machine>"#,
    )
    .unwrap();
    let transform = CameraImageTransform::load(&machine, "IMG").unwrap();
    let mut input = RgbImage::from_pixel(10, 10, Rgb([0, 0, 0]));
    input.put_pixel(1, 2, Rgb([255, 0, 0]));
    let output = transform.transform(input).unwrap();
    assert_eq!(output.get_pixel(8, 7).0, [255, 0, 0]);
}
