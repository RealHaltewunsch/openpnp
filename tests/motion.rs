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

#[test]
fn handles_opposed_cams_and_checks_reachable_height() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cam-machine.xml");
    let kinematics = Kinematics::load(path).unwrap();
    let pose = Pose {
        z_mm: 12.0,
        ..Pose::default()
    };
    for (nozzle, expected_motor) in [("N1", 30.0), ("N2", -30.0)] {
        let coords = kinematics.raw_from_nozzle(nozzle, pose).unwrap();
        assert_eq!(coords[0].id, "motor");
        assert!((coords[0].coordinate - expected_motor).abs() < 1e-8);
        let rebuilt = kinematics.nozzle_pose_from_raw(nozzle, &coords).unwrap();
        assert!((rebuilt.z_mm - pose.z_mm).abs() < 1e-8);
        let safe = kinematics.traverse_z(nozzle, 0.0).unwrap();
        assert!((safe - 24.0 * (-10.0_f64).to_radians().sin()).abs() < 1e-8);
    }

    let error = kinematics
        .raw_from_nozzle("N1", Pose { z_mm: 25.0, ..pose })
        .unwrap_err();
    assert!(format!("{error:#}").contains("outside the configured cam range"));
}
