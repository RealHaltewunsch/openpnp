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

fn pre_move_machine() -> String {
    let xml = machine()
        .replace(
            "supporting-pre-move=\"false\"",
            "supporting-pre-move=\"true\"",
        )
        .replace(
            "using-letter-variables=\"true\"",
            "using-letter-variables=\"false\"",
        )
        .replace("{C:C%.4f}", "{Rotation:C%.4f}")
        .replace("(?<C>", "(?<Rotation>");
    let marker = "<resolution>1.0E-4</resolution>\n         </axis>";
    let mut output = String::new();
    let mut rest = xml.as_str();
    for pin in 1..=4 {
        let index = rest.find(marker).expect("missing controller axis");
        output.push_str(&rest[..index]);
        output.push_str(&format!(
            "<resolution>1.0E-4</resolution>\n            <pre-move-command>M42 P{pin} S{{Coordinate:%.2f}}</pre-move-command>\n         </axis>"
        ));
        rest = &rest[index + marker.len()..];
    }
    output.push_str(rest);
    output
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

#[test]
fn offline_tip_change_pre_move_uses_known_waypoints_and_optional_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    fs::write(&path, pre_move_machine()).unwrap();
    let output = preview(&path, false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let points: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        points[0]["driver_commands"][0]
            .get("pre_move_commands")
            .is_none()
    );
    let later = points[1]["driver_commands"][0]["pre_move_commands"]
        .as_array()
        .unwrap();
    assert!(!later.is_empty());
    assert_eq!(later[0], "M42 P3 S0.00");

    let started = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("tip-change-preview")
        .arg(&path)
        .args([
            "--nozzle",
            "N1",
            "--tip",
            "NT1",
            "--gcode-feed-mm-per-min",
            "600",
            "--previous-axis",
            "X=5",
            "--previous-axis",
            "Y=0",
            "--previous-axis",
            "Z=0",
            "--previous-axis",
            "C=0",
        ])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let started_points: Vec<Value> = serde_json::from_slice(&started.stdout).unwrap();
    assert_eq!(
        started_points[0]["driver_commands"][0]["pre_move_commands"],
        serde_json::json!(["M42 P1 S5.00"])
    );

    let missing = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("tip-change-preview")
        .arg(&path)
        .args([
            "--nozzle",
            "N1",
            "--tip",
            "NT1",
            "--gcode-feed-mm-per-min",
            "600",
            "--previous-axis",
            "Y=0",
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("requires its previous coordinate"));
    assert!(missing.stdout.is_empty());
}

#[test]
fn offline_saved_slot_offset_is_applied_in_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    let calibrated = machine()
        .replace("id=\"NT1\" name=\"NT1\"", "id=\"NT1\" name=\"NT1\" vision-calibration=\"FirstLocation\"")
        .replace("<changer-start-location", "<vision-calibration-offset units=\"Inches\" x=\"0.125\" y=\"-0.25\"/><changer-start-location");
    fs::write(&path, &calibrated).unwrap();
    assert!(!preview(&path, false).status.success());
    let saved_preview = |unload| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openpnp"));
        command.arg("tip-change-preview").arg(&path).args([
            "--nozzle",
            "N1",
            "--tip",
            "NT1",
            "--gcode-feed-mm-per-min",
            "600",
            "--use-saved-vision-offset",
        ]);
        if unload {
            command.arg("--unload");
        }
        command.output().unwrap()
    };
    for (unload, expected_x) in [
        (false, [10, 10, 11, 12, 13, 13]),
        (true, [13, 13, 12, 11, 10, 10]),
    ] {
        let output = saved_preview(unload);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let points: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(points.len(), expected_x.len());
        for (index, point) in points.iter().enumerate() {
            let pose = &point["nozzle_pose"];
            assert!(
                (pose["x_mm"].as_f64().unwrap() - f64::from(expected_x[index]) - 3.175).abs()
                    < 1e-8
            );
            assert_eq!(pose["y_mm"], -6.35);
            assert_eq!(pose["rotation_deg"], 0.0);
        }
    }

    for (invalid, expected) in [
        (calibrated.replace("vision-calibration-offset", "unused-offset"), "stored offset"),
        (calibrated.replace("vision-calibration=\"FirstLocation\"", "vision-calibration=\"FirstLocation\" vision-calibration-trigger=\"NozzleTipChange\""), "cannot refresh"),
        (calibrated.replace("y=\"-0.25\"", "y=\"-0.25\" z=\"1\""), "only XY translation"),
    ] {
        fs::write(&path, invalid).unwrap();
        let output = saved_preview(false);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
        assert!(output.stdout.is_empty());
    }
}

#[cfg(feature = "controller")]
#[test]
fn rack_motion_needs_explicit_finalization_and_faults_keep_receipt_incomplete() {
    use openpnp::runtime::{TipChangeConfirmation, inspect_passive_tip_change};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    const DRIVER: &str = "DRV165852d288e966d4";
    for fault in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let receipt = dir.path().join("tip-change.jsonl");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let before = pre_move_machine().replace(
            "ip-address=\"GcodeServer\" port=\"23\"",
            &format!(
                "ip-address=\"127.0.0.1\" port=\"{}\"",
                listener.local_addr().unwrap().port()
            ),
        );
        fs::write(&path, &before).unwrap();
        let peer = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let start = std::time::Instant::now();
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            start.elapsed() < Duration::from_secs(8),
                            "missing controller connection"
                        );
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("controller connection: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut firmware = BufReader::new(stream);
            let mut axes = [0.0_f64; 4];
            let mut moves = 0;
            let mut pre_moves = 0;
            loop {
                let mut line = String::new();
                if firmware.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let line = line.trim();
                let response = match line {
                    "G21" | "G90" | "M400" => "ok\n".to_owned(),
                    "M114" => {
                        let [x, y, z, c] = axes;
                        let x = if fault && moves == 1 { x + 1.0 } else { x };
                        format!("ok C: X:{x:.4} Y:{y:.4} Z:{z:.4} C:{c:.4}\n")
                    }
                    line if line.starts_with("M42 ") => {
                        pre_moves += 1;
                        "ok\n".to_owned()
                    }
                    _ => {
                        assert!(line.starts_with("G1"));
                        moves += 1;
                        for word in line.split_whitespace().skip(1) {
                            let (letter, value) = word.split_at(1);
                            if let Some(i) = "XYZC".find(letter) {
                                axes[i] = value.parse().unwrap();
                            }
                        }
                        "ok\n".to_owned()
                    }
                };
                firmware.get_mut().write_all(response.as_bytes()).unwrap();
            }
            (moves, pre_moves)
        });
        let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("controller-tip-change")
            .arg(&path)
            .args([
                "--driver",
                DRIVER,
                "--nozzle",
                "N1",
                "--tip",
                "NT1",
                "--unload",
                "--gcode-feed-mm-per-min",
                "600",
                "--confirm-prepared",
                "--receipt",
            ])
            .arg(&receipt)
            .output()
            .unwrap();
        let (moves, pre_moves) = peer.join().unwrap();
        assert_eq!(
            moves,
            if fault { 1 } else { 6 },
            "pre_moves={pre_moves}, status={}, stderr={}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(pre_moves > 0);
        assert_eq!(
            result.status.success(),
            !fault,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let motion_receipt = fs::read_to_string(&receipt).unwrap();
        assert_eq!(
            motion_receipt.lines().last() == Some("motion-complete"),
            !fault
        );
        assert!(dir.path().join(".openpnp-rust-live.lock").exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);

        let other_receipt = dir.path().join("other.jsonl");
        fs::copy(&receipt, &other_receipt).unwrap();
        assert!(
            inspect_passive_tip_change(&path, &other_receipt)
                .unwrap_err()
                .to_string()
                .contains("reservation does not match")
        );
        let confirmation = inspect_passive_tip_change(&path, &receipt);
        if fault {
            assert!(
                confirmation
                    .unwrap_err()
                    .to_string()
                    .contains("motion is incomplete")
            );
        } else {
            assert_eq!(
                confirmation.unwrap(),
                TipChangeConfirmation {
                    nozzle_id: "N1".into(),
                    tip_id: "NT1".into(),
                    unload: true,
                }
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), before);

        let orphan = dir.path().join("tip-change.jsonl.finalizing");
        if !fault {
            fs::write(&orphan, "").unwrap();
            let held = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&receipt)
                .unwrap();
            fs2::FileExt::try_lock_exclusive(&held).unwrap();
            let error = openpnp::runtime::finalize_passive_tip_change(&path, &receipt).unwrap_err();
            assert!(error.to_string().contains("locking tip change receipt"));
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            assert!(dir.path().join(".openpnp-rust-live.lock").exists());
            drop(held);
        }

        let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("finalize-tip-change")
            .arg(&path)
            .arg("--receipt")
            .arg(&receipt)
            .arg("--confirm-tip-state")
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            !fault,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let actual = fs::read_to_string(&path).unwrap();
        assert_eq!(
            actual,
            if fault {
                before
            } else {
                before.replace("current-nozzle-tip-id=\"NT1\"", "")
            }
        );
        assert_eq!(dir.path().join(".openpnp-rust-live.lock").exists(), fault);
        assert_eq!(orphan.exists(), !fault);
    }
}
