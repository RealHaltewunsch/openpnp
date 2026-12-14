use std::path::Path;

use openpnp::{geometry::Pose, motion::Kinematics};

fn kinematics() -> Kinematics {
    Kinematics::load(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/SampleJobTest/machine.xml"),
    )
    .unwrap()
}

#[test]
fn converts_the_reference_machines_linear_axis_transform() {
    let pose = Pose {
        x_mm: 150.0,
        y_mm: 60.0,
        z_mm: -10.0,
        rotation_deg: 25.0,
    };
    let kinematics = kinematics();
    let coordinates = kinematics.raw_from_nozzle("N1", pose).unwrap();
    let actual = |letter| {
        coordinates
            .iter()
            .find(|axis| axis.letter.as_deref() == Some(letter))
            .unwrap()
            .coordinate
    };
    assert!((actual("X") - 148.8).abs() < 1e-8);
    assert_eq!(actual("Y"), 60.0);
    assert_eq!(actual("Z"), -10.0);
    assert_eq!(actual("C"), 25.0);

    let round_trip = kinematics.nozzle_pose_from_raw("N1", &coordinates).unwrap();
    assert!((round_trip.x_mm - pose.x_mm).abs() < 1e-8);
    assert_eq!(round_trip.y_mm, pose.y_mm);
    assert_eq!(round_trip.z_mm, pose.z_mm);
    assert_eq!(round_trip.rotation_deg, pose.rotation_deg);
}

#[test]
fn checks_limits_in_raw_coordinates() {
    let pose = Pose {
        x_mm: 300.0,
        y_mm: -100.0,
        ..Pose::default()
    };
    let error = kinematics().raw_from_nozzle("N1", pose).unwrap_err();
    assert!(format!("{error:#}").contains("X-non-square target 302 exceeds soft limits"));
}
