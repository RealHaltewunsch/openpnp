use std::fs;

use image::{Rgb, RgbImage};
use openpnp::{
    alignment::{Alignment, read_measurements},
    camera::{
        CameraCalibration, CameraFrame, camera_profiles,
        fiducials::{export_csv, measure},
    },
    camera_image::{CameraImageTransform, read_frame},
    job::load_job,
};

#[test]
fn saved_marks_round_trip_into_alignment_without_nominal_rows() {
    let mut job = load_job("samples/EAT001/EAT001.job.xml").unwrap();
    assert!(job.fiducials.len() > 2);
    // Exercise CSV quoting for both IDs.
    for mark in &mut job.fiducials {
        mark.holder_id = " panel,1 ".into();
    }
    job.fiducials[0].fiducial_id = "corner \"A\"".into();
    job.placements[0].board_id = " panel,1 ".into();
    let before = job.placements[0].pose;
    let calibration = CameraCalibration::load("tests/fixtures/depth-camera.xml", "C1").unwrap();
    let frame = calibration.frame([640, 480], None, None).unwrap();
    assert_eq!(frame.scale_mm_per_px, [0.015, 0.03]);
    let measurements: Vec<_> = job.fiducials[..2]
        .iter()
        .map(|mark| {
            // Camera center 0.1 mm east and 0.2 mm south of the nominal mark.
            measure(
                mark,
                frame,
                [mark.pose.x_mm + 0.1, mark.pose.y_mm - 0.2],
                [340.0, 230.0],
            )
            .unwrap()
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marks.csv");
    assert!(export_csv(&job, &measurements[..1], &path).is_err());
    assert!(!path.exists());
    export_csv(&job, &measurements, &path).unwrap();
    assert!(export_csv(&job, &measurements, &path).is_err());
    let saved = read_measurements(fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(saved.len(), 2);
    let after = Alignment::fit(&job, &saved)
        .unwrap()
        .apply(job)
        .unwrap()
        .placements[0]
        .pose;
    assert!((after.x_mm - before.x_mm - 0.4).abs() < 1e-8);
    assert!((after.y_mm - before.y_mm - 0.1).abs() < 1e-8);
}

#[test]
fn rejects_invalid_frame_points_and_camera_positions() {
    let job = load_job("samples/EAT001/EAT001.job.xml").unwrap();
    let mark = &job.fiducials[0];
    let frame = CameraFrame::new([320, 200], [0.02; 2]).unwrap();
    for pixel in [[320.0, 0.0], [-0.1, 2.0], [0.0, 200.0], [0.0, f64::NAN]] {
        assert!(measure(mark, frame, [0.0; 2], pixel).is_err());
    }
    assert!(measure(mark, frame, [0.0, f64::INFINITY], [1.0; 2]).is_err());
}

#[test]
fn opens_raw_and_prepared_frames_without_reapplying_transforms() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.png");
    let raw = RgbImage::from_pixel(8, 6, Rgb([75, 120, 82]));
    raw.save(&file).unwrap();
    let config = CameraImageTransform::load("tests/fixtures/image-camera.xml", "crop").unwrap();
    let prepared = read_frame(&file, Some(&config)).unwrap();
    assert_eq!(prepared.dimensions(), (3, 2));
    prepared.save(&file).unwrap();
    assert_eq!(read_frame(&file, None).unwrap(), prepared);
    let profiles =
        camera_profiles("src/test/resources/config/JobProcessorTest/machine.xml").unwrap();
    assert!(profiles.iter().find(|p| p.id == "C1").unwrap().looking_down);
    assert!(!profiles.iter().find(|p| p.id == "C2").unwrap().looking_down);
}

#[test]
fn padded_manual_values_still_fit_and_do_not_bypass_duplicate_detection() {
    let job = load_job("samples/EAT001/EAT001.job.xml").unwrap();
    let mut csv = String::from(" holder_id , fiducial_id , x_mm , y_mm \n");
    for mark in &job.fiducials[..2] {
        csv.push_str(&format!(
            " {} , {} , {} , {} \n",
            mark.holder_id, mark.fiducial_id, mark.pose.x_mm, mark.pose.y_mm
        ));
    }
    let measurements = read_measurements(csv.as_bytes()).unwrap();
    Alignment::fit(&job, &measurements).unwrap();
    let mark = &job.fiducials[0];
    csv.push_str(&format!("{},{},1,2\n", mark.holder_id, mark.fiducial_id));
    let err = Alignment::fit(&job, &read_measurements(csv.as_bytes()).unwrap()).unwrap_err();
    assert!(err.to_string().contains("duplicate measurement"));
}
