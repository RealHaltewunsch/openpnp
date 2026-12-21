#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

const MACHINE: &str = r#"<openpnp-machine>
<machine class="org.openpnp.machine.reference.ReferenceMachine">
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
      <home-coordinate units="Millimeters" value="1"/>
      <soft-limit-low units="Millimeters" value="-100"/>
      <soft-limit-high units="Millimeters" value="100"/>
    </axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
      <home-coordinate units="Millimeters" value="2"/>
      <soft-limit-low units="Millimeters" value="-100"/>
      <soft-limit-high units="Millimeters" value="100"/>
    </axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z" safe-zone-low-enabled="true" safe-zone-high-enabled="true" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
      <home-coordinate units="Millimeters" value="1.5"/>
      <safe-zone-low units="Millimeters" value="1"/>
      <safe-zone-high units="Millimeters" value="2"/>
      <soft-limit-low units="Millimeters" value="-10"/>
      <soft-limit-high units="Millimeters" value="10"/>
    </axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceMappedAxis" id="inverted-z" type="Z" input-axis-id="z">
      <map-input-0 units="Millimeters" value="0"/>
      <map-input-1 units="Millimeters" value="1"/>
      <map-output-0 units="Millimeters" value="0"/>
      <map-output-1 units="Millimeters" value="-1"/>
    </axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
  <heads><head class="org.openpnp.machine.reference.ReferenceHead" id="H">
    <nozzles>
      <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1" axis-X-id="x" axis-Y-id="y" axis-Z-id="z" axis-rotation-id="c"/>
      <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2" axis-X-id="x" axis-Y-id="y" axis-Z-id="inverted-z" axis-rotation-id="c"/>
    </nozzles>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" communications="tcp" timeout-milliseconds="2000" units="Millimeters">
    <tcp ip-address="127.0.0.1" port="@PORT@"/>
    <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
    <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
    <command type="COMMAND_ERROR_REGEX"><text>error:.*</text></command>
    <command type="GET_POSITION_COMMAND"><text>M114</text></command>
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)</text></command>
    <command type="HOME_COMMAND"><text>G28</text></command>
    <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
  </driver></drivers>
</machine>
</openpnp-machine>"#;

fn await_connection(listener: TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                return stream;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "CLI did not connect");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("accept: {error}"),
        }
    }
}

fn reply(firmware: &mut BufReader<TcpStream>, expected: &str, response: &str) {
    let mut line = String::new();
    firmware.read_line(&mut line).unwrap();
    assert!(
        line.split_whitespace().eq(expected.split_whitespace()),
        "expected {expected:?}, got {line:?}"
    );
    firmware.get_mut().write_all(response.as_bytes()).unwrap();
}

fn run(home: bool, initial_z: f64, after: Option<(f64, f64)>) -> (Output, bool) {
    let config = tempfile::tempdir().unwrap();
    let machine = config.path().join("machine.xml");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    fs::write(&machine, MACHINE.replace("@PORT@", &port.to_string())).unwrap();

    let firmware = thread::spawn(move || {
        let mut firmware = BufReader::new(await_connection(listener));
        reply(&mut firmware, "G21", "ok\n");
        reply(&mut firmware, "G90", "ok\n");
        reply(&mut firmware, "M400", "ok\n");
        if home {
            reply(&mut firmware, "G28", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
        }
        reply(
            &mut firmware,
            "M114",
            &format!("ok\nX:1 Y:2 Z:{initial_z} C:12\n"),
        );
        if let Some((z, c)) = after {
            reply(&mut firmware, "G1 X20.0000 Y-3.0000 F120.00", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
            reply(
                &mut firmware,
                "M114",
                &format!("ok\nX:20 Y:-3 Z:{z} C:{c}\n"),
            );
        }
        let mut extra = String::new();
        firmware.read_line(&mut extra).unwrap();
        assert_eq!(extra, "", "unexpected command");
    });

    let mut cli = Command::new(env!("CARGO_BIN_EXE_openpnp"));
    cli.arg("controller-jog-xy").arg(machine).args([
        "--driver",
        "D",
        "--x-mm",
        "20",
        "--y-mm",
        "-3",
        "--gcode-feed-mm-per-min",
        "120",
        "--confirm-prepared",
    ]);
    if home {
        cli.arg("--home");
    }
    let cli = cli.output().unwrap();
    firmware.join().unwrap();
    let reserved = config.path().join(".openpnp-rust-live.lock").exists();
    (cli, reserved)
}

#[test]
fn setup_home_checks_explicit_axis_length_syntax_from_the_axis_model() {
    use openpnp::controller::ControllerQuery;

    let check = |machine: &str, expected: &str| {
        let config = tempfile::tempdir().unwrap();
        let path = config.path().join("machine.xml");
        fs::write(&path, machine.replace("@PORT@", "12345")).unwrap();
        let query = ControllerQuery::load(&path, "D").unwrap();
        let error = query.validate_home_for_setup().unwrap_err();
        assert!(
            format!("{error:#}").contains(expected),
            "expected {expected:?}, got {error:#}"
        );
    };

    let home = r#"<home-coordinate units="Millimeters" value="1"/>"#;
    check(
        &MACHINE.replace(home, r#"<home-coordinate units="Millimeters"/>"#),
        "<home-coordinate> requires value",
    );
    check(
        &MACHINE.replace(home, r#"<home-coordinate value="1"/>"#),
        "<home-coordinate> requires units",
    );
    check(&MACHINE.replace(home, ""), "missing axis home-coordinate");

    let soft_limit = r#"<soft-limit-low units="Millimeters" value="-100"/>"#;
    check(
        &MACHINE.replacen(soft_limit, "", 1),
        "missing axis soft-limit-low",
    );
}

#[test]
fn jogs_only_xy_when_both_nozzles_share_safe_controller_z() {
    let (result, reserved) = run(false, 1.5, Some((1.5, 12.0)));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!reserved);
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let axes = report["axes"].as_array().unwrap();
    for (letter, coordinate) in [("X", 20.0), ("Y", -3.0), ("Z", 1.5), ("C", 12.0)] {
        let reported = axes.iter().find(|axis| axis["letter"] == letter).unwrap();
        assert_eq!(reported["coordinate"], coordinate);
    }
}

#[test]
fn refuses_jog_when_controller_z_is_outside_the_raw_safe_band() {
    // The inverted nozzle pose would be +1.5 here. The configured zone is
    // stored in controller coordinates, so the raw report must still fail.
    let (result, reserved) = run(false, -1.5, None);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("outside the configured Safe Z zone"));
    assert!(!reserved);
}

#[test]
fn preserves_the_reservation_if_an_uncommanded_axis_moves() {
    // Z remains in the configured safe band, but it should not have moved.
    for (after, letter) in [((1.75, 12.0), "Z"), ((1.5, 15.0), "C")] {
        let (result, reserved) = run(false, 1.5, Some(after));
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(&format!("axis {letter} reported"))
        );
        assert!(reserved);
    }
}

#[test]
fn checks_configured_home_coordinates_before_jogging() {
    let (result, reserved) = run(true, 1.5, Some((1.5, 12.0)));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!reserved);

    let (result, reserved) = run(true, 1.75, None);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("post-home raw Z reported 1.75, expected 1.5"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(reserved);
}

#[test]
fn rebases_rotation_without_a_move_and_rejects_unsafe_z() {
    for (z, safe) in [(1.5, true), (-1.5, false)] {
        let config = tempfile::tempdir().unwrap();
        let machine = config.path().join("machine.xml");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let xml = MACHINE.replace("@PORT@", &port.to_string()).replace(
            "</driver>",
            r#"<command type="SET_GLOBAL_OFFSETS_COMMAND">
                <text>G92 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f}</text>
            </command></driver>"#,
        );
        fs::write(&machine, xml).unwrap();

        let firmware = thread::spawn(move || {
            let mut firmware = BufReader::new(await_connection(listener));
            reply(&mut firmware, "G21", "ok\n");
            reply(&mut firmware, "G90", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
            let before = format!("ok\nX:1 Y:2 Z:{z} C:720\n");
            reply(&mut firmware, "M114", &before);
            if safe {
                reply(&mut firmware, "M400", "ok\n");
                reply(&mut firmware, "M114", &before);
                reply(&mut firmware, "G92 C0.0000", "ok\n");
                reply(&mut firmware, "M400", "ok\n");
                reply(&mut firmware, "M114", "ok\nX:1 Y:2 Z:1.5 C:0\n");
            }
            let mut extra = String::new();
            firmware.read_line(&mut extra).unwrap();
            assert!(extra.is_empty(), "unexpected command {extra:?}");
        });

        let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("controller-rebase-rotation")
            .arg(&machine)
            .args(["--driver", "D", "--confirm-prepared"])
            .output()
            .unwrap();
        firmware.join().unwrap();
        let error = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), safe, "{error}");
        assert!(!config.path().join(".openpnp-rust-live.lock").exists());
        if safe {
            let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            let axes = report["axes"].as_array().unwrap();
            for (letter, coordinate) in [("X", 1.0), ("Y", 2.0), ("Z", 1.5), ("C", 0.0)] {
                let reported = axes.iter().find(|axis| axis["letter"] == letter).unwrap();
                assert_eq!(reported["coordinate"], coordinate);
            }
        } else {
            assert!(
                error.contains("outside the configured Safe Z zone"),
                "{error}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn visual_home_applies_a_measured_xy_shift_at_safe_z() {
    visual_home(false, false);
}

#[cfg(unix)]
#[test]
fn visual_home_approaches_the_camera_target_at_safe_z_before_capture() {
    visual_home(true, false);
}

#[cfg(unix)]
#[test]
fn visual_home_runs_raw_homing_before_approaching_the_fiducial() {
    visual_home(true, true);
}

#[cfg(unix)]
fn visual_home(approach: bool, raw_home: bool) {
    use std::{io::Read, os::unix::fs::PermissionsExt};

    let config = tempfile::tempdir().unwrap();
    let machine = config.path().join("machine.xml");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let xml = MACHINE
        .replace("@PORT@", &port.to_string())
        .replace(
            "id=\"H\">",
            r#"id="H" visual-homing-method="ResetToFiducialLocation">
        <homing-fiducial-location units="Millimeters" x="1" y="2"/>
        <actuators><actuator class="org.openpnp.machine.reference.ReferenceActuator" id="LIGHT" name="Top" driver-id="D" value-type="Boolean"/></actuators>
        <cameras><camera id="C1" light-actuator-id="LIGHT" after-capture-light-off="true" axis-X-id="x" axis-Y-id="y" settle-time-ms="0">
            <units-per-pixel units="Millimeters" x="0.1" y="0.2"/>
        </camera></cameras>"#,
        )
        .replace(
            "</driver>",
            r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="LIGHT">
        <text><![CDATA[{True:M150 S1 P192 R255 U255 B192}{False:M150 S1 P0}]]></text>
    </command><command type="SET_GLOBAL_OFFSETS_COMMAND">
        <text>G92 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f}</text>
    </command></driver>"#,
        );
    let xml = if approach {
        xml.replace(
            "<units-per-pixel",
            r#"<head-offsets units="Millimeters" x="2" y="3" z="0"/><units-per-pixel"#,
        )
    } else {
        xml
    };
    fs::write(&machine, xml).unwrap();
    let stub = config.path().join("ffmpeg");
    let approach_reported = config.path().join("approach-reported");
    fs::write(&stub, "#!/bin/sh\nfor dest do :; done\n[ -z \"$APPROACH_REPORTED\" ] || [ -f \"$APPROACH_REPORTED\" ] || exit 98\n/bin/cp vision-service/tests/images/fixture.png \"$dest\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

    let listener_vision = TcpListener::bind("127.0.0.1:0").unwrap();
    let vision_port = listener_vision.local_addr().unwrap().port();
    let vision = thread::spawn(move || {
        let mut stream = BufReader::new(await_connection(listener_vision));
        let mut line = String::new();
        stream.read_line(&mut line).unwrap();
        assert!(line.starts_with("POST /v1/infer "));
        let mut length = 0;
        loop {
            line.clear();
            assert!(stream.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut request = vec![0; length];
        stream.read_exact(&mut request).unwrap();
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert_eq!(request["task"], "homing");
        let body = r#"{"task":"homing","status":"DETECTED","confidence":0.95,"model_version":"mock-1","visibility":0.95,"center_px":[169.9996,125]}"#;
        write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let report_marker = approach_reported.clone();
    let firmware = thread::spawn(move || {
        let mut firmware = BufReader::new(await_connection(listener));
        let before = "ok\nX:1 Y:2 Z:1.5 C:12\n";
        for (request, response) in [("G21", "ok\n"), ("G90", "ok\n"), ("M400", "ok\n")] {
            reply(&mut firmware, request, response);
        }
        if raw_home {
            reply(&mut firmware, "G28", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
        }
        reply(&mut firmware, "M114", before);
        let (position, rebase, after) = if approach {
            let at_camera = "ok\nX:-1 Y:-1 Z:1.5 C:12\n";
            reply(&mut firmware, "G1 X-1.0000 Y-1.0000 F120.00", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
            let mut query = String::new();
            firmware.read_line(&mut query).unwrap();
            assert_eq!(query.trim(), "M114");
            fs::write(report_marker, "").unwrap();
            firmware.get_mut().write_all(at_camera.as_bytes()).unwrap();
            (
                at_camera,
                "G92 X-2.0000 Y0.0000",
                "ok\nX:-2 Y:0 Z:1.5 C:12\n",
            )
        } else {
            (before, "G92 X0.0000 Y3.0000", "ok\nX:0 Y:3 Z:1.5 C:12\n")
        };
        for (request, response) in [
            ("M150 S1 P192 R255 U255 B192", "ok\n"),
            ("M150 S1 P0", "ok\n"),
            ("M400", "ok\n"),
            ("M114", position),
            (rebase, "ok\n"),
            ("M400", "ok\n"),
            ("M114", after),
        ] {
            reply(&mut firmware, request, response);
        }
        let mut extra = String::new();
        firmware.read_line(&mut extra).unwrap();
        assert!(extra.is_empty(), "unexpected command {extra:?}");
    });

    let mut command = Command::new(env!("CARGO_BIN_EXE_openpnp"));
    command
        .env("PATH", config.path())
        .arg("controller-visual-home")
        .arg(machine)
        .args([
            "--driver",
            "D",
            "--device",
            if cfg!(target_os = "linux") {
                "/dev/video0"
            } else {
                "0"
            },
            "--vision-port",
            &vision_port.to_string(),
            "--max-correction-mm",
            "2",
            "--confirm-prepared",
        ]);
    if approach {
        command
            .args(["--approach-feed-mm-per-min", "120"])
            .env("APPROACH_REPORTED", approach_reported);
    }
    if raw_home {
        command.arg("--home");
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    firmware.join().unwrap();
    vision.join().unwrap();
    assert!(!config.path().join(".openpnp-rust-live.lock").exists());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let shift = &report["measurement"]["coordinate_shift_mm"];
    assert!((shift[0].as_f64().unwrap() + 0.99996).abs() < 1e-10);
    assert_eq!(shift[1], 1.0);
}

#[cfg(unix)]
#[test]
fn board_fiducial_capture_follows_verified_safe_z_approach() {
    check_board_fiducial_capture(false, false);
}

#[cfg(unix)]
#[test]
fn batch_fiducials_emit_csv_only_after_all_marks_are_measured() {
    check_board_fiducial_capture(true, false);
    check_board_fiducial_capture(true, true);
}

#[cfg(unix)]
fn check_board_fiducial_capture(batch: bool, fail_second: bool) {
    use openpnp::{
        geometry::{Pose, Side},
        job::{JobMount, MountKind, create_job},
    };
    use std::os::unix::fs::PermissionsExt;

    let config = tempfile::tempdir().unwrap();
    let dir = config.path();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let machine = dir.join("machine.xml");
    let xml = MACHINE.replace("@PORT@", &listener.local_addr().unwrap().port().to_string())
        .replace("</head>", r#"<cameras><camera id="C1" looking="Down" axis-X-id="x" axis-Y-id="y" settle-time-ms="0">
          <head-offsets units="Millimeters" x="2" y="3" z="0"/>
          <units-per-pixel units="Millimeters" x="0.05" y="0.05"/>
        </camera></cameras></head>"#);
    fs::write(&machine, xml).unwrap();
    let board = dir.join("board.xml");
    fs::write(&board, r#"<openpnp-board><dimensions units="Millimeters" x="40" y="40"/><placements>
      <placement id="F1" side="Top" type="Fiducial"><location units="Millimeters" x="10" y="20"/></placement>
      <placement id="F2" side="Top" type="Fiducial"><location units="Millimeters" x="20" y="20"/></placement>
    </placements></openpnp-board>"#).unwrap();
    let job = dir.join("board.job.xml");
    create_job(
        &job,
        &[JobMount {
            id: "B1".into(),
            source: board,
            kind: MountKind::Board,
            side: Side::Top,
            nominal_pose: Pose::default(),
            enabled: true,
            check_fiducials: true,
        }],
    )
    .unwrap();
    let frame = dir.join("frame.png");
    image::RgbImage::from_fn(96, 80, |x, y| {
        let pad = (f64::from(x) - 52.0).hypot(f64::from(y) - 37.0) <= 8.0;
        image::Rgb([if pad { 220 } else { 40 }; 3])
    })
    .save(&frame)
    .unwrap();
    let stub = dir.join("ffmpeg");
    fs::write(&stub, "#!/bin/sh\nfor dest do :; done\n[ -f \"$AT_TARGET\" ] || exit 98\n[ -z \"$FAIL_SECOND\" ] || [ ! -f \"$AT_TARGET.second\" ] || exit 99\n/bin/cp \"$FRAME\" \"$dest\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let marker = dir.join("at-target");
    let peer_marker = marker.clone();
    let firmware = thread::spawn(move || {
        let mut firmware = BufReader::new(await_connection(listener));
        for (command, response) in [
            ("G21", "ok\n"),
            ("G90", "ok\n"),
            ("M400", "ok\n"),
            ("M114", "ok\nX:1 Y:2 Z:1.5 C:12\n"),
            ("G1 X8.0000 Y17.0000 F120.00", "ok\n"),
            ("M400", "ok\n"),
        ] {
            reply(&mut firmware, command, response);
        }
        let mut line = String::new();
        firmware.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "M114");
        fs::write(&peer_marker, "").unwrap();
        firmware
            .get_mut()
            .write_all(b"ok\nX:8 Y:17 Z:1.5 C:12\n")
            .unwrap();
        if batch {
            reply(&mut firmware, "G1 X18.0000 Y17.0000 F120.00", "ok\n");
            reply(&mut firmware, "M400", "ok\n");
            fs::write(peer_marker.with_extension("second"), "").unwrap();
            reply(&mut firmware, "M114", "ok\nX:18 Y:17 Z:1.5 C:12\n");
        }
        line.clear();
        firmware.read_line(&mut line).unwrap();
        assert!(line.is_empty(), "unexpected command {line:?}");
    });
    let device = if cfg!(target_os = "linux") {
        "/dev/video0"
    } else {
        "0"
    };
    let mut command = Command::new(env!("CARGO_BIN_EXE_openpnp"));
    command
        .arg("controller-measure-fiducial")
        .arg(&job)
        .arg("--machine")
        .arg(&machine)
        .args([
            "--driver",
            "D",
            "--camera",
            "C1",
            "--device",
            device,
            "--holder",
            "B1",
            "--diameter-mm",
            "0.8",
            "--search-radius-mm",
            "1.3",
            "--feed-mm-per-min",
            "120",
            "--confirm-prepared",
        ])
        .env("PATH", dir)
        .env("FRAME", frame)
        .env("AT_TARGET", marker);
    if !batch {
        command.args(["--fiducial", "F1"]);
    }
    if fail_second {
        command.env("FAIL_SECOND", "1");
    }
    let output = command.output().unwrap();
    firmware.join().unwrap();
    if fail_second {
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!dir.join(".openpnp-rust-live.lock").exists());
        return;
    }
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let measured = openpnp::alignment::read_measurements(output.stdout.as_slice()).unwrap();
    assert_eq!(measured.len(), if batch { 2 } else { 1 });
    if batch {
        assert!((measured[1].x_mm - 20.2).abs() < 1e-10);
        assert!((measured[1].y_mm - 20.15).abs() < 1e-10);
    }
    assert!((measured[0].x_mm - 10.2).abs() < 1e-10);
    assert!((measured[0].y_mm - 20.15).abs() < 1e-10);
    assert!(!dir.join(".openpnp-rust-live.lock").exists());
}
