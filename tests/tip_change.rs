use std::{fs, path::Path, process::Command};

use serde_json::Value;

fn machine() -> String {
    let mut machine = include_str!("../src/test/resources/config/SampleJobTest/machine.xml")
        .replace("changer-enabled=\"false\"", "changer-enabled=\"true\"")
        .replace(
            "enabled=\"true\" runout-compensation-algorithm",
            "enabled=\"false\" runout-compensation-algorithm",
        );
    for (name, x) in [
        ("changer-start-location", 10),
        ("changer-mid-location", 11),
        ("changer-mid-location-2", 12),
        ("changer-end-location", 13),
    ] {
        machine = machine.replace(
            &format!(r#"<{name} units="Millimeters" x="0.0" y="0.0" z="0.0""#),
            &format!(r#"<{name} units="Millimeters" x="{x}" y="0.0" z="-2.0""#),
        );
    }
    machine
        .replace(
            "changer-start-to-mid-speed>1.0",
            "changer-start-to-mid-speed>0.2",
        )
        .replace(
            "changer-mid-to-mid-2-speed>1.0",
            "changer-mid-to-mid-2-speed>0.4",
        )
        .replace(
            "changer-mid-2-to-end-speed>1.0",
            "changer-mid-2-to-end-speed>0.5",
        )
}

fn preview(path: &Path, unload: bool) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_openpnp"));
    command.arg("tip-change-preview").arg(path).args([
        "--nozzle",
        "N1",
        "--tip",
        "NT1",
        "--gcode-feed-mm-per-min",
        "600",
    ]);
    if unload {
        command.arg("--unload");
    }
    command.output().unwrap()
}

#[test]
fn previews_passive_tip_change_in_both_directions_at_saved_edge_speeds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    fs::write(&path, machine()).unwrap();
    for (unload, expected_x, expected_feed) in [
        (
            false,
            [10, 10, 11, 12, 13, 13],
            [600, 600, 120, 240, 300, 600],
        ),
        (
            true,
            [13, 13, 12, 11, 10, 10],
            [600, 600, 300, 240, 120, 600],
        ),
    ] {
        let output = preview(&path, unload);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let points: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(points.len(), 6);
        for (index, point) in points.iter().enumerate() {
            assert_eq!(point["nozzle_pose"]["x_mm"], f64::from(expected_x[index]));
            assert_eq!(
                point["requested_feed_mm_per_min"],
                f64::from(expected_feed[index])
            );
        }
        for index in [1, 5] {
            let axes = points[index]["axes"].as_array().unwrap();
            assert_eq!(axes.len(), 1);
            assert_eq!(axes[0]["letter"], "Z");
        }
        assert_eq!(points[0]["nozzle_pose"]["z_mm"], 0.0);
        assert_eq!(points[5]["nozzle_pose"]["z_mm"], 0.0);
    }
}

#[test]
fn refuses_rack_actuation_and_out_of_bounds_waypoints_before_writing_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    for (xml, expected) in [
        (
            machine().replace("</nozzle-tip>", "<changer-actuator-post-step-one>Latch</changer-actuator-post-step-one></nozzle-tip>"),
            "tip-change actuator",
        ),
        (machine().replace(r#"x="12" y="0.0" z="-2.0""#, r#"x="301" y="0.0" z="-2.0""#), "exceeds soft limits"),
    ] {
        fs::write(&path, xml).unwrap();
        let output = preview(&path, false);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}

#[test]
fn skips_optional_rack_points_with_direction_specific_destination_speeds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    let xml = machine()
        .replace(r#"<changer-mid-location units="Millimeters" x="11" y="0.0" z="-2.0" rotation="0.0"/>"#, "")
        .replace(r#"<changer-mid-location-2 units="Millimeters" x="12" y="0.0" z="-2.0" rotation="0.0"/>"#,
            r#"<changer-mid-location-2 units="Millimeters" x="0" y="0" z="0" rotation="0"/>"#);
    fs::write(&path, xml).unwrap();
    for (unload, expected_name, expected_feed) in [
        (false, "changer-end-location", 300.0),
        (true, "changer-start-location", 120.0),
    ] {
        let output = preview(&path, unload);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let points: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(points.len(), 4);
        assert_eq!(points[2]["waypoint"], expected_name);
        assert_eq!(points[2]["requested_feed_mm_per_min"], expected_feed);
    }
}
