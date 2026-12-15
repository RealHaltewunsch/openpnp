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

#[cfg(feature = "controller")]
mod reported_position {
    use openpnp::{
        controller::{PositionReport, ReportedAxis},
        motion::AxisUnit::{Degrees, Millimeters},
    };

    use super::*;

    const DRIVER: &str = "DRV165852d288e966d4";

    fn report() -> PositionReport {
        let axes = [
            ("AXS160eec8a16c57c98", "X", Millimeters, 148.8),
            ("AXS160eec8a16d00578", "Y", Millimeters, 60.0),
            ("AXS160eec8a16d12a0c", "Z", Millimeters, -10.0),
            ("AXS160eec8a16d193e8", "C", Degrees, 25.0),
        ]
        .into_iter()
        .map(|(axis_id, letter, unit, coordinate)| ReportedAxis {
            axis_id: axis_id.to_owned(),
            letter: letter.to_owned(),
            unit,
            coordinate,
        })
        .collect();
        PositionReport {
            axes,
            controller_line: "X:148.8 Y:60 Z:-10 C:25".into(),
        }
    }

    #[test]
    fn validates_reported_axes_and_reconstructs_the_nozzle_pose() {
        let (coordinates, pose) = kinematics()
            .checked_nozzle_position("N1", DRIVER, &report())
            .unwrap();
        assert_eq!(coordinates.len(), 4);
        assert!(
            coordinates
                .iter()
                .all(|axis| axis.driver_id.as_deref() == Some(DRIVER))
        );
        assert!((pose.x_mm - 150.0).abs() < 1e-8);
        assert_eq!(pose.y_mm, 60.0);
        assert_eq!(pose.z_mm, -10.0);
        assert_eq!(pose.rotation_deg, 25.0);
    }

    #[test]
    fn rejects_incomplete_duplicate_or_invalid_controller_coordinates() {
        type Change = fn(&mut PositionReport);
        let cases: [(Change, &str); 6] = [
            (
                |report| {
                    report.axes.pop();
                },
                "missing mapped axis",
            ),
            (
                |report| report.axes[1].axis_id = report.axes[0].axis_id.clone(),
                "duplicate reported coordinate",
            ),
            (
                |report| report.axes[3].letter = "A".into(),
                "expected \"C\"",
            ),
            (
                |report| report.axes[3].unit = Millimeters,
                "expected Degrees",
            ),
            (
                |report| report.axes[0].coordinate = 999.0,
                "exceeds soft limits",
            ),
            (
                |report| report.axes[0].coordinate = f64::NAN,
                "non-finite coordinate",
            ),
        ];
        let model = kinematics();
        for (change, message) in cases {
            let mut observed = report();
            change(&mut observed);
            let error = model
                .checked_nozzle_position("N1", DRIVER, &observed)
                .unwrap_err();
            assert!(error.to_string().contains(message), "{error:#}");
        }
        let error = model
            .checked_nozzle_position("N1", "another-driver", &report())
            .unwrap_err();
        assert!(
            error.to_string().contains("expected another-driver"),
            "{error:#}"
        );
    }

    #[test]
    fn refuses_ambiguous_controller_bindings_and_virtual_axes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        let machine = r#"<openpnp-machine><machine>
          <axes>
            <axis class="ReferenceControllerAxis" id="x" type="X" driver-id="controller" letter="X"/>
            <axis class="ReferenceControllerAxis" id="y" type="Y" driver-id="controller" letter="X"/>
          </axes>
          <heads><head><nozzles><nozzle id="N1" axis-X-id="x" axis-Y-id="y"/></nozzles></head></heads>
        </machine></openpnp-machine>"#;
        let observed = PositionReport {
            axes: vec![ReportedAxis {
                axis_id: "x".into(),
                letter: "X".into(),
                unit: Millimeters,
                coordinate: 0.0,
            }],
            controller_line: "X:0".into(),
        };
        for (xml, message) in [
            (machine.to_owned(), "duplicate mapped axis letter X"),
            (
                machine.replace(
                    r#"class="ReferenceControllerAxis" id="y" type="Y" driver-id="controller" letter="X""#,
                    r#"class="ReferenceVirtualAxis" id="y" type="Y""#,
                ),
                "mapped axis y is not backed by a controller",
            ),
        ] {
            std::fs::write(&path, xml).unwrap();
            let error = Kinematics::load(&path)
                .unwrap()
                .checked_nozzle_position("N1", "controller", &observed)
                .unwrap_err();
            assert!(error.to_string().contains(message), "{error:#}");
        }
    }
}
