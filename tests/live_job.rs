#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    runtime::{LiveJobOptions, execute_live_job},
};

#[test]
fn rejects_an_edited_source_before_live_preflight() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.job.xml");
    let output = dir.path().join("completed.job.xml");
    let original = "<openpnp-job><root-panel/></openpnp-job>";
    fs::write(&source, original).unwrap();
    let plan = load_job(&source).unwrap();
    fs::write(&source, format!("{original}<!-- edited -->")).unwrap();

    let error = execute_live_job(
        &plan,
        LiveJobOptions {
            source: &source,
            output: &output,
            configuration: dir.path(),
            driver_id: "D",
            serial_port: None,
            strip_camera_device: None,
            bottom_camera_device: None,
            vision_port: 0,
            feed_mm_per_min: 100.0,
        },
        || false,
    )
    .unwrap_err();
    assert!(error.to_string().contains("source job changed since"));
    assert!(!output.exists());
}

const MACHINE: &str = r#"<openpnp-machine>
<machine class="org.openpnp.machine.reference.ReferenceMachine">
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z" safe-zone-low-enabled="true" safe-zone-high-enabled="true" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
      <safe-zone-low units="Millimeters" value="0"/>
      <safe-zone-high units="Millimeters" value="0"/>
      <soft-limit-low units="Millimeters" value="-10"/>
      <soft-limit-high units="Millimeters" value="2"/>
    </axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
  <heads><head class="org.openpnp.machine.reference.ReferenceHead" id="H">
    <nozzles><nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N" rotation-mode="PlacementAngle" axis-X-id="x" axis-Y-id="y" axis-Z-id="z" axis-rotation-id="c" current-nozzle-tip-id="T">
      <compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids>
      <vacuum-actuator-name>Valve</vacuum-actuator-name>
      <vacuum-sense-actuator-name>Sensor</vacuum-sense-actuator-name>
    </nozzle></nozzles>
    <actuators>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V" name="Valve" driver-id="D" value-type="Boolean"/>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S" name="Sensor" driver-id="D"/>
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" communications="tcp" timeout-milliseconds="2000" units="Millimeters">
    <tcp ip-address="127.0.0.1" port="@PORT@"/>
    <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
    <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
    <command type="COMMAND_ERROR_REGEX"><text>error:.*</text></command>
    <command type="GET_POSITION_COMMAND"><text>M114</text></command>
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;\d+) Y:(?&lt;Y&gt;\d+) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)</text></command>
    <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V"><text>{True:M42 P1 S1}{False:M42 P1 S0}</text></command>
    <command type="ACTUATOR_READ_COMMAND" head-mountable-id="S"><text>M105</text></command>
    <command type="ACTUATOR_READ_REGEX" head-mountable-id="S"><text>vacuum: (?&lt;Value&gt;\d+)</text></command>
  </driver></drivers>
  <feeders>@FEEDER@</feeders>
  <nozzle-tips><nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T">
    <method-part-on>Absolute</method-part-on>
    <method-part-off>Absolute</method-part-off>
    <vacuum-level-part-on-low>45</vacuum-level-part-on-low>
    <vacuum-level-part-on-high>60</vacuum-level-part-on-high>
    <vacuum-level-part-off-low>5</vacuum-level-part-off-low>
    <vacuum-level-part-off-high>30</vacuum-level-part-off-high>
  </nozzle-tip></nozzle-tips>
</machine>
</openpnp-machine>"#;

const BOARD: &str = r#"<openpnp-board name="live test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
      <placement id="P2" side="Top" part-id="P" type="Place"><location units="Millimeters" x="20" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

const TUBE_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" enabled="true" part-id="P">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
  </feeder>"#;

fn fixture(directory: &Path, port: u16) -> PathBuf {
    fixture_with_feeder(directory, port, TUBE_FEEDER)
}

fn fixture_with_feeder(directory: &Path, port: u16, feeder: &str) -> PathBuf {
    fs::write(
        directory.join("machine.xml"),
        MACHINE
            .replace("@FEEDER@", feeder)
            .replace("@PORT@", &port.to_string()),
    )
    .unwrap();
    fs::write(
        directory.join("parts.xml"),
        r#"<openpnp-parts><part id="P" package-id="PK" height="1" height-units="Millimeters"/></openpnp-parts>"#,
    )
    .unwrap();
    fs::write(
        directory.join("packages.xml"),
        r#"<openpnp-packages><package id="PK"><compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids></package></openpnp-packages>"#,
    )
    .unwrap();
    let board = directory.join("live.board.xml");
    fs::write(&board, BOARD).unwrap();
    let job = directory.join("live.job.xml");
    create_job(
        &job,
        &[JobMount {
            id: "B".into(),
            source: board,
            kind: MountKind::Board,
            side: Side::Top,
            nominal_pose: Pose {
                z_mm: -5.0,
                ..Pose::default()
            },
            enabled: true,
            check_fiducials: false,
        }],
    )
    .unwrap();
    job
}

fn run(source: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("run")
        .arg(source)
        .arg("--config")
        .arg(source.parent().unwrap())
        .args([
            "--driver",
            "D",
            "--gcode-feed-mm-per-min",
            "120",
            "--output",
        ])
        .arg(output)
        .arg("--confirm-prepared")
        .output()
        .unwrap()
}

fn firmware(listener: TcpListener, fail_second_retract: bool) -> Vec<String> {
    firmware_with_position(listener, fail_second_retract, None, None, false, false)
}

fn firmware_with_position(
    listener: TcpListener,
    fail_second_retract: bool,
    camera_report_error: Option<i32>,
    initial_rotation: Option<f64>,
    wrong_retract_report: bool,
    fail_first_pick: bool,
) -> Vec<String> {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "CLI never opened its controller connection"
                );
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("accept: {error}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut stream = BufReader::new(stream);
    let mut commands = Vec::new();
    let mut released = 0;
    let mut z = -2.0;
    let (mut x, mut y, mut c) = (0.0, 0.0, initial_rotation.unwrap_or(0.0));
    let mut holding = false;
    let mut failed = false;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).unwrap() == 0 {
            return commands;
        }
        let line = line.trim();
        commands.push(line.to_owned());
        assert!(
            !failed,
            "command dispatched after unconfirmed retract: {line}"
        );
        let report = camera_report_error
            .or_else(|| initial_rotation.map(|_| 0))
            .map(|error| {
                let error = if z == 0.0 { f64::from(error) } else { 0.0 };
                let z = if wrong_retract_report && released == 2 && z == 0.0 {
                    -0.01
                } else {
                    z
                };
                format!("ok\nX:{} Y:{y} Z:{z} C:{c}\n", x + error)
            });
        let response = match line {
            "G21" | "G90" | "M400" | "M150 S1 P192 R255" | "M150 S1 P0" => "ok\n",
            "M114" => report.as_deref().unwrap_or("ok\nX:0 Y:0 Z:-2 C:0\n"),
            "M42 P3 S3.50" | "M42 P4 S3.50" | "M42 P2 S2.25" => {
                assert_eq!(z, 0.0, "numeric feeder actuated before safe Z");
                "ok\n"
            }
            "M603 A1 8" => {
                assert_eq!(z, 0.0, "string feeder actuated before safe Z");
                "ok\n"
            }
            "M42 P3 S0" => {
                assert_eq!(z, 0.0, "feeder actuated before safe Z");
                "ok\n"
            }
            "M42 P3 S1" if initial_rotation.is_some() => {
                c += 5.0;
                "ok\n"
            }
            "M42 P1 S1" if fail_first_pick && z == -3.0 => {
                failed = true;
                "error: pick interlock\n"
            }
            "M42 P1 S1" => {
                if z == -3.0 {
                    holding = true;
                }
                "ok\n"
            }
            "M42 P1 S0" => {
                if holding && z == -4.0 {
                    released += 1;
                }
                holding = false;
                "ok\n"
            }
            "M105 P0" if holding && z == -3.0 => "ok\nvacuum: 50\n",
            "M105" | "M105 P0" => {
                assert_eq!(z, 0.0, "vacuum checked before safe Z");
                if holding {
                    "ok\nvacuum: 50\n"
                } else {
                    "ok\nvacuum: 10\n"
                }
            }
            movement if movement.starts_with("G1 ") => {
                let words = movement.split_whitespace().skip(1).collect::<Vec<_>>();
                if let Some(vertical) = words.iter().find_map(|word| word.strip_prefix('Z')) {
                    assert_eq!(words.len(), 2, "vertical move mixed axes: {movement}");
                    if released == 2 && fail_second_retract {
                        failed = true;
                        "error: retract interlock\n"
                    } else {
                        z = vertical.parse().unwrap();
                        "ok\n"
                    }
                } else {
                    assert_eq!(z, 0.0, "lateral move before safe Z: {movement}");
                    for (axis, coordinate) in [('X', &mut x), ('Y', &mut y), ('C', &mut c)] {
                        if let Some(value) = words.iter().find_map(|word| word.strip_prefix(axis)) {
                            *coordinate = value.parse().unwrap();
                        }
                    }
                    "ok\n"
                }
            }
            _ => panic!("unexpected controller command {line:?}"),
        };
        stream.get_mut().write_all(response.as_bytes()).unwrap();
    }
}

#[test]
fn live_minimal_rotation_uses_loopback_reports_before_each_pick() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture_with_feeder(
        directory.path(),
        listener.local_addr().unwrap().port(),
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F"
            enabled="true" part-id="P" move-before-feed="true" actuator-name="Advance" actuator-value="1">
          <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
        </feeder>"#,
    );
    let machine = directory.path().join("machine.xml");
    let xml = fs::read_to_string(&machine)
        .unwrap()
        .replace("PlacementAngle", "MinimalRotation")
        .replace(
            "</actuators>",
            r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
            id="A" name="Advance" driver-id="D" value-type="Boolean"/></actuators>"#,
        )
        .replace(
            "</driver>",
            r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A">
            <text>{True:M42 P3 S1}{False:M42 P3 S0}</text></command></driver>"#,
        );
    fs::write(machine, xml).unwrap();
    let output = directory.path().join("minimal-placed.job.xml");
    let peer = thread::spawn(move || {
        firmware_with_position(listener, false, None, Some(720.0), false, false)
    });
    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    let trace = peer.join().unwrap();
    let rotations: Vec<_> = trace
        .iter()
        .filter(|line| line.starts_with("G1 "))
        .filter_map(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix('C'))
        })
        .collect();
    assert_eq!(rotations, ["720.0000", "777.5000", "777.5000", "835.0000"]);
    for (feed, _) in trace
        .iter()
        .enumerate()
        .filter(|(_, line)| line.as_str() == "M42 P3 S1")
    {
        assert_eq!(trace[feed + 1], "M114");
    }
}

#[test]
fn live_auto_feeder_defaults_omitted_values_to_boolean_off() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture_with_feeder(
        directory.path(),
        listener.local_addr().unwrap().port(),
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F"
            enabled="true" part-id="P" actuator-name="Advance" post-pick-actuator-name="Advance">
            <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
        </feeder>"#,
    );
    let machine = directory.path().join("machine.xml");
    let xml = fs::read_to_string(&machine)
        .unwrap()
        .replace(
            "</actuators>",
            r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
            id="A" name="Advance" driver-id="D" value-type="Boolean"/></actuators>"#,
        )
        .replace(
            "</driver>",
            r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A">
            <text>{True:M42 P3 S1}{False:M42 P3 S0}</text></command></driver>"#,
        );
    fs::write(&machine, &xml).unwrap();

    let output = directory.path().join("default-values-placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, false));
    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    let trace = peer.join().unwrap();
    let events: Vec<_> = trace
        .iter()
        .filter_map(|line| {
            if line == "M42 P3 S0" {
                Some("off")
            } else if line.split_whitespace().any(|word| word == "Z-3.0000") {
                Some("pick")
            } else if line.split_whitespace().any(|word| word == "Z-4.0000") {
                Some("place")
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        events,
        ["off", "pick", "off", "place", "off", "pick", "off", "place"]
    );
    assert_eq!(fs::read_to_string(&machine).unwrap(), xml);

    for key in ["actuator-value", "post-pick-actuator-value"] {
        let invalid = xml.replace(
            r#"post-pick-actuator-name="Advance""#,
            &format!(r#"post-pick-actuator-name="Advance" {key}="bad""#),
        );
        fs::write(&machine, invalid).unwrap();
        let result = run(&source, &directory.path().join("invalid-values.job.xml"));
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(&format!("invalid {key}")));
    }
}

#[test]
fn live_numeric_auto_feeder_executes_only_qualified_outputs() {
    for (template, expected_error) in [
        ("M42 P{IntegerValue:%d} S{DoubleValue:%.2f}", None),
        ("M42 P1 S{DoubleValue}", Some("shares a controller address")),
        ("G1 X{DoubleValue}", Some("unsupported live numeric output")),
        (
            "M42 P5 S{DoubleValue:99%.2f}",
            Some("unsupported live numeric output"),
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture_with_feeder(
            directory.path(),
            listener.local_addr().unwrap().port(),
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F"
                enabled="true" part-id="P" actuator-name="Advance" actuator-value="3.5"
                post-pick-actuator-name="Advance" post-pick-actuator-value="2.25">
                <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
            </feeder>"#,
        );
        let machine = directory.path().join("machine.xml");
        let xml = fs::read_to_string(&machine)
            .unwrap()
            .replace(
                "</actuators>",
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
                id="A" name="Advance" driver-id="D" value-type="Double"/></actuators>"#,
            )
            .replace(
                "</driver>",
                &format!(
                    r#"<command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="A">
                <text>{template}</text></command></driver>"#
                ),
            );
        fs::write(&machine, &xml).unwrap();

        let output = directory.path().join("numeric-feeder-placed.job.xml");
        let peer = thread::spawn(move || firmware(listener, false));
        let result = run(&source, &output);
        let trace = peer.join().unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        if let Some(expected_error) = expected_error {
            assert!(!result.status.success());
            assert!(stderr.contains(expected_error), "{stderr}");
            assert!(
                trace
                    .iter()
                    .all(|line| matches!(line.as_str(), "G21" | "G90" | "M114" | "M400"))
            );
            assert!(!output.exists());
        } else {
            assert!(result.status.success(), "{stderr}");
            assert_eq!(load_job(&output).unwrap().pending().count(), 0);
            let events: Vec<_> = trace
                .iter()
                .filter_map(|line| {
                    if line == "M42 P3 S3.50" {
                        Some("feed")
                    } else if line == "M42 P2 S2.25" {
                        Some("post-pick")
                    } else if line.split_whitespace().any(|word| word == "Z-3.0000") {
                        Some("pick")
                    } else if line.split_whitespace().any(|word| word == "Z-4.0000") {
                        Some("place")
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                events,
                [
                    "feed",
                    "pick",
                    "post-pick",
                    "place",
                    "feed",
                    "pick",
                    "post-pick",
                    "place"
                ]
            );
        }
        assert_eq!(fs::read_to_string(&machine).unwrap(), xml);
    }
}

#[test]
fn live_rapid_feeder_executes_only_qualified_string_outputs() {
    for (template, expected_error) in [
        ("M603 {StringValue}", None),
        ("G1 X{StringValue}", Some("unsupported live String output")),
        ("M105 {StringValue}", Some("unsupported live String output")),
        ("PUSH {StringValue}", Some("unsupported live String output")),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture_with_feeder(
            directory.path(),
            listener.local_addr().unwrap().port(),
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="F"
                enabled="true" part-id="P" address="A1" pitch="8">
                <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
            </feeder>"#,
        );
        let machine = directory.path().join("machine.xml");
        let xml = fs::read_to_string(&machine)
            .unwrap()
            .replace(
                "</actuators>",
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
                id="RS" name="RAPIDFEEDER" driver-id="D" value-type="String"/></actuators>"#,
            )
            .replace(
                "</driver>",
                &format!(
                    r#"<command type="ACTUATE_STRING_COMMAND" head-mountable-id="RS">
                <text>{template}</text></command></driver>"#
                ),
            );
        fs::write(&machine, &xml).unwrap();

        let output = directory.path().join("rapid-feeder-placed.job.xml");
        let peer = thread::spawn(move || firmware(listener, false));
        let result = run(&source, &output);
        let trace = peer.join().unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        if let Some(expected_error) = expected_error {
            assert!(!result.status.success());
            assert!(stderr.contains(expected_error), "{stderr}");
            assert!(
                trace
                    .iter()
                    .all(|line| matches!(line.as_str(), "G21" | "G90" | "M114" | "M400"))
            );
            assert!(!output.exists());
        } else {
            assert!(result.status.success(), "{stderr}");
            assert_eq!(load_job(&output).unwrap().pending().count(), 0);
            let events: Vec<_> = trace
                .iter()
                .filter_map(|line| {
                    if line == "M603 A1 8" {
                        Some("feed")
                    } else if line.split_whitespace().any(|word| word == "Z-3.0000") {
                        Some("pick")
                    } else if line.split_whitespace().any(|word| word == "Z-4.0000") {
                        Some("place")
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(events, ["feed", "pick", "place", "feed", "pick", "place"]);
            assert_eq!(fs::read_to_string(&machine).unwrap(), xml);
        }
    }
}

#[test]
fn live_schultz_feeder_approaches_before_feed_and_reuses_the_numeric_address_for_post_pick() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture_with_feeder(
        directory.path(),
        listener.local_addr().unwrap().port(),
        r#"<feeder class="org.openpnp.machine.reference.feeder.SchultzFeeder" id="F"
            enabled="true" part-id="P" actuator-name="Advance" actuator-value="3.5"
            post-pick-actuator-name="Reset">
            <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
        </feeder>"#,
    );
    let machine = directory.path().join("machine.xml");
    let xml = fs::read_to_string(&machine)
        .unwrap()
        .replace(
            "</actuators>",
            r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
                id="A" name="Advance" driver-id="D" value-type="Double"/>
                <actuator class="org.openpnp.machine.reference.ReferenceActuator"
                id="R" name="Reset" driver-id="D" value-type="Double"/></actuators>"#,
        )
        .replace(
            "</driver>",
            r#"<command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="A">
                <text>M42 P3 S{DoubleValue:%.2f}</text></command>
                <command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="R">
                <text>M42 P4 S{DoubleValue:%.2f}</text></command></driver>"#,
        );
    fs::write(&machine, &xml).unwrap();

    let output = directory.path().join("schultz-placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, false));
    let result = run(&source, &output);
    let trace = peer.join().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    let events: Vec<_> = trace
        .iter()
        .filter_map(|line| {
            if line == "M42 P3 S3.50" {
                Some("feed")
            } else if line == "M42 P4 S3.50" {
                Some("post-pick")
            } else if line.split_whitespace().any(|word| word == "X30.0000") {
                Some("approach")
            } else if line.split_whitespace().any(|word| word == "Z-3.0000") {
                Some("pick")
            } else if line.split_whitespace().any(|word| word == "Z-4.0000") {
                Some("place")
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        events,
        [
            "approach",
            "feed",
            "pick",
            "post-pick",
            "place",
            "approach",
            "feed",
            "pick",
            "post-pick",
            "place"
        ]
    );
    assert_eq!(fs::read_to_string(&machine).unwrap(), xml);

    for (invalid, expected) in [
        (
            xml.replace("value-type=\"Double\"", "value-type=\"Boolean\""),
            "requires a Double actuator",
        ),
        (
            xml.replace(
                "actuator-value=\"3.5\"",
                "actuator-value=\"3.5\" feed-options=\"SkipNext\"",
            ),
            "unsupported feed option SkipNext",
        ),
    ] {
        fs::write(&machine, invalid).unwrap();
        let result = run(&source, &directory.path().join("invalid-schultz.job.xml"));
        assert!(!result.status.success());
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[test]
fn live_auto_feeder_skip_next_is_consumed_only_after_confirmed_pick() {
    for (slot, fail_pick) in [(false, false), (false, true), (true, false), (true, true)] {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut feeder = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F"
            enabled="true" part-id="P" feed-options="SkipNext" actuator-name="Advance" actuator-value="1">
            <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
        </feeder>"#.to_owned();
        if slot {
            feeder = feeder
                .replace(".ReferenceAutoFeeder", ".ReferenceSlotAutoFeeder")
                .replace(
                    r#"part-id="P""#,
                    r#"part-id="" bank-id="B" feeder-id="Installed""#,
                );
        }
        let source = fixture_with_feeder(
            directory.path(),
            listener.local_addr().unwrap().port(),
            &feeder,
        );
        let machine = directory.path().join("machine.xml");
        let mut before = fs::read_to_string(&machine)
            .unwrap()
            .replace(
                "</actuators>",
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
                id="A" name="Advance" driver-id="D" value-type="Boolean"/></actuators>"#,
            )
            .replace(
                "</driver>",
                r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A">
                <text>{True:M42 P3 S1}{False:M42 P3 S0}</text></command></driver>"#,
            );
        if slot {
            before = before.replace(
                "</machine>",
                r#"<properties><entry>
                <string>ReferenceAutoFeederSlot.banks</string>
                <object><banks><bank id="B"><feeders><feeder id="Installed" part-id="P">
                    <offsets units="Millimeters"/>
                </feeder></feeders></bank></banks></object>
            </entry></properties></machine>"#,
            );
        }
        fs::write(&machine, &before).unwrap();
        let output = directory.path().join("skip-placed.job.xml");
        let peer = thread::spawn(move || {
            firmware_with_position(listener, false, None, Some(0.0), false, fail_pick)
        });
        let result = run(&source, &output);
        let trace = peer.join().unwrap();
        let after = fs::read_to_string(&machine).unwrap();
        let advances: Vec<_> = trace
            .iter()
            .enumerate()
            .filter(|(_, line)| line.as_str() == "M42 P3 S1")
            .collect();
        if fail_pick {
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("pick interlock"));
            assert!(advances.is_empty());
            assert_eq!(after, before);
            assert!(!output.exists());
        } else {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                after,
                before.replace(r#"feed-options="SkipNext""#, r#"feed-options="Normal""#)
            );
            assert_eq!(advances.len(), 1);
            let first_pick = trace
                .iter()
                .position(|line| line.split_whitespace().any(|word| word == "Z-3.0000"))
                .unwrap();
            let second_pick = trace
                .iter()
                .rposition(|line| line.split_whitespace().any(|word| word == "Z-3.0000"))
                .unwrap();
            assert!(first_pick < advances[0].0 && advances[0].0 < second_pick);
            assert_eq!(load_job(&output).unwrap().pending().count(), 0);
        }
    }
}

#[test]
fn live_async_driver_requires_reported_retract_before_confirming_placement() {
    for wrong_retract in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture(directory.path(), listener.local_addr().unwrap().port());
        let machine = directory.path().join("machine.xml");
        let xml = fs::read_to_string(&machine)
            .unwrap()
            .replace(".driver.GcodeDriver", ".driver.GcodeAsyncDriver");
        fs::write(machine, xml).unwrap();
        let output = directory.path().join("async-placed.job.xml");
        let peer = thread::spawn(move || {
            firmware_with_position(listener, false, Some(0), None, wrong_retract, false)
        });
        let result = run(&source, &output);
        let trace = peer.join().unwrap();
        assert_eq!(
            trace.last().unwrap(),
            if wrong_retract { "M114" } else { "M42 P1 S0" }
        );
        if wrong_retract {
            assert!(!result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains("move endpoint axis z reported -0.01, expected 0")
            );
            assert!(!output.exists());
            let journal =
                fs::read_to_string(directory.path().join("async-placed.job.xml.run.jsonl"))
                    .unwrap();
            let confirmed_places = journal
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|record| record["event"] == "confirmed" && record["placement"].is_object())
                .count();
            assert_eq!(confirmed_places, 1);
        } else {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(load_job(&output).unwrap().pending().count(), 0);
        }
    }
}

#[test]
fn disabled_part_off_does_not_probe_but_still_releases_each_part() {
    for check_before_place in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture(dir.path(), listener.local_addr().unwrap().port());
        let machine = dir.path().join("machine.xml");
        let xml = fs::read_to_string(&machine).unwrap().replace(
            "<method-part-off>Absolute</method-part-off>",
            "<method-part-off>None</method-part-off>",
        );
        let xml = xml.replace(
        "<method-part-on>Absolute</method-part-on>",
        &format!("<method-part-on>Absolute</method-part-on><part-on-check-before-place>{check_before_place}</part-on-check-before-place>"),
    );
        fs::write(&machine, xml).unwrap();
        let output = dir.path().join("placed.job.xml");
        let peer = thread::spawn(move || firmware(listener, false));

        let result = run(&source, &output);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(load_job(&output).unwrap().pending().count(), 0);
        let trace = peer.join().unwrap();
        assert_eq!(
            trace.iter().filter(|line| *line == "M105").count(),
            if check_before_place { 4 } else { 2 }
        );
        assert_eq!(trace.iter().filter(|line| *line == "M42 P1 S1").count(), 2);
        assert_eq!(trace.iter().filter(|line| *line == "M42 P1 S0").count(), 2);
    }
}

#[test]
fn establishes_absolute_part_on_at_pick_height_before_retracting() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(dir.path(), listener.local_addr().unwrap().port());
    let machine = dir.path().join("machine.xml");
    let xml = fs::read_to_string(&machine)
        .unwrap()
        .replace(
            "id=\"T\">",
            "id=\"T\" establish-part-on-level=\"true\" pick-dwell-milliseconds=\"300\" >",
        )
        .replace("<text>M105</text>", "<text>M105 P0</text>")
        .replace(
            "<method-part-off>Absolute</method-part-off>",
            "<method-part-off>None</method-part-off>",
        );
    fs::write(&machine, xml).unwrap();
    let output = dir.path().join("placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, false));

    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let trace = peer.join().unwrap();
    let openings: Vec<_> = trace
        .iter()
        .enumerate()
        .filter(|(_, line)| *line == "M42 P1 S1")
        .collect();
    assert_eq!(openings.len(), 2);
    for (index, _) in openings {
        let before_retract: Vec<_> = trace[index + 1..]
            .iter()
            .take_while(|line| !line.contains("Z0.0000"))
            .map(String::as_str)
            .collect();
        assert_eq!(before_retract, ["M400", "M105 P0"]);
    }
}

#[test]
fn live_cli_confirms_both_placements_and_preserves_the_original_job() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(directory.path(), listener.local_addr().unwrap().port());
    let original = fs::read(&source).unwrap();
    let output = directory.path().join("placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, false));

    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        "Confirmed placements: 2"
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    let completed = load_job(&output).unwrap();
    assert!(!completed.simulated);
    assert_eq!(completed.pending().count(), 0);
    assert!(!directory.path().join(".openpnp-rust-live.lock").exists());
    let trace = peer.join().unwrap();
    assert!(trace.iter().any(|line| line.contains("C-52.5000")));
    assert!(trace.iter().any(|line| line.contains("C0.0000")));
}

#[test]
fn live_cli_stops_on_second_retract_and_recovers_only_the_confirmed_placement() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(directory.path(), listener.local_addr().unwrap().port());
    let original = fs::read(&source).unwrap();
    let output = directory.path().join("placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, true));

    let result = run(&source, &output);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("retract interlock"));
    assert!(!output.exists());
    let reservation = directory.path().join(".openpnp-rust-live.lock");
    assert!(reservation.is_file());
    let trace = peer.join().unwrap();
    assert!(trace.last().unwrap().contains("Z0.0000"));

    let journal = directory.path().join("placed.job.xml.run.jsonl");
    let recovered = directory.path().join("recovered.job.xml");
    let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("recover-run")
        .arg(&journal)
        .arg("--output")
        .arg(&recovered)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        "Recovered confirmed placements: 1"
    );
    let recovered = load_job(recovered).unwrap();
    assert_eq!(
        recovered
            .pending()
            .map(|target| target.placement_id.as_str())
            .collect::<Vec<_>>(),
        ["P2"]
    );
    assert!(
        reservation.is_file(),
        "recovery cannot clear the reservation"
    );
    let board = directory.path().join("live.board.xml");
    fs::write(board, format!("{BOARD}<!-- changed after the run -->")).unwrap();
    let refused = directory.path().join("refused.job.xml");
    let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("recover-run")
        .arg(&journal)
        .arg("--output")
        .arg(&refused)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("job dependency changed"));
    assert!(!refused.exists());
    assert_eq!(fs::read(source).unwrap(), original);
}

#[test]
fn live_cli_feeds_each_tray_pocket_for_its_placement() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tray = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTrayFeeder" id="F" enabled="true" part-id="P" tray-count-x="2" tray-count-y="1">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
    <offsets units="Millimeters" x="10" y="0"/>
  </feeder>"#;
    let source = fixture_with_feeder(
        directory.path(),
        listener.local_addr().unwrap().port(),
        tray,
    );
    let output = directory.path().join("placed.job.xml");
    let peer = thread::spawn(move || firmware(listener, false));

    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        "Confirmed placements: 2"
    );
    let trace = peer.join().unwrap();
    let lateral = |coordinate: &str| {
        trace
            .iter()
            .filter(|line| {
                line.starts_with("G1 ") && line.contains(coordinate) && !line.contains('Z')
            })
            .count()
    };
    assert_eq!(
        lateral("X30.0000"),
        1,
        "first pocket approached once: {trace:?}"
    );
    assert_eq!(
        lateral("X40.0000"),
        1,
        "second pocket approached once: {trace:?}"
    );
    let completed = load_job(&output).unwrap();
    assert_eq!(completed.pending().count(), 0);
    let machine = fs::read_to_string(directory.path().join("machine.xml")).unwrap();
    let document = roxmltree::Document::parse(&machine).unwrap();
    let tray = document
        .descendants()
        .find(|node| node.has_tag_name("feeder") && node.attribute("id") == Some("F"))
        .unwrap();
    assert_eq!(tray.attribute("feed-count"), Some("2"));
}

#[test]
fn live_cli_confirms_both_nozzles_with_opposite_contacts_and_shared_safe_z() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(directory.path(), listener.local_addr().unwrap().port());
    let machine_path = directory.path().join("machine.xml");
    let machine = fs::read_to_string(&machine_path).unwrap();
    let machine = machine
        .replace("value=\"2\"", "value=\"10\"")
        .replace("</axes>", r#"
          <axis class="org.openpnp.machine.reference.axis.ReferenceMappedAxis" id="z2" type="Z" input-axis-id="z">
            <map-input-1 units="Millimeters" value="1"/>
            <map-output-1 units="Millimeters" value="-1"/>
          </axis>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="b" type="Rotation" driver-id="D" letter="B"/>
        </axes>"#)
        .replace("</nozzles>", r#"
          <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2" rotation-mode="PlacementAngle" axis-X-id="x" axis-Y-id="y" axis-Z-id="z2" axis-rotation-id="b" current-nozzle-tip-id="T2">
            <compatible-nozzle-tip-ids><string>T2</string></compatible-nozzle-tip-ids>
            <vacuum-actuator-name>Valve2</vacuum-actuator-name>
            <vacuum-sense-actuator-name>Sensor2</vacuum-sense-actuator-name>
          </nozzle>
        </nozzles>"#)
        .replace("</actuators>", r#"
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V2" name="Valve2" driver-id="D" value-type="Boolean"/>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S2" name="Sensor2" driver-id="D"/>
        </actuators>"#)
        .replace(r"C:(?&lt;C&gt;-?\d+(?:\.\d+)?)", r"C:(?&lt;C&gt;-?\d+(?:\.\d+)?) B:(?&lt;B&gt;\d+)")
        .replace("{C:C%.4f}", "{C:C%.4f} {B:B%.4f}")
        .replace("</driver>", r#"
          <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V2"><text>{True:M42 P2 S1}{False:M42 P2 S0}</text></command>
          <command type="ACTUATOR_READ_COMMAND" head-mountable-id="S2"><text>M105 P1</text></command>
          <command type="ACTUATOR_READ_REGEX" head-mountable-id="S2"><text>vacuum2: (?&lt;Value&gt;\d+)</text></command>
        </driver>"#)
        .replace("</feeders>", &format!("{}</feeders>", TUBE_FEEDER.replace("id=\"F\"", "id=\"F2\"").replace("part-id=\"P\"", "part-id=\"P2\"").replace("x=\"30\"", "x=\"40\"")))
        .replace("</nozzle-tips>", &format!("{}</nozzle-tips>", machine.split_once("<nozzle-tips>").unwrap().1.split_once("</nozzle-tips>").unwrap().0.replace("id=\"T\"", "id=\"T2\"")));
    fs::write(machine_path, machine).unwrap();
    fs::write(
        directory.path().join("parts.xml"),
        r#"<openpnp-parts>
        <part id="P" package-id="PK" height="1" height-units="Millimeters"/>
        <part id="P2" package-id="PK2" height="1" height-units="Millimeters"/>
    </openpnp-parts>"#,
    )
    .unwrap();
    fs::write(directory.path().join("packages.xml"), r#"<openpnp-packages>
        <package id="PK"><compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids></package>
        <package id="PK2"><compatible-nozzle-tip-ids><string>T2</string></compatible-nozzle-tip-ids></package>
    </openpnp-packages>"#).unwrap();
    fs::write(
        directory.path().join("live.board.xml"),
        BOARD.replace(
            "id=\"P2\" side=\"Top\" part-id=\"P\"",
            "id=\"P2\" side=\"Top\" part-id=\"P2\"",
        ),
    )
    .unwrap();
    let peer = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "CLI never connected");
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("accept: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut stream = BufReader::new(stream);
        let mut z = -2.0_f64;
        let mut held = [false; 2];
        let mut contacts = [Vec::new(), Vec::new()];
        let mut queries = [0; 2];
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).unwrap() == 0 {
                return (contacts, queries);
            }
            let line = line.trim();
            let response = match line {
                "G21" | "G90" | "M400" => "ok\n",
                "M114" => "ok\nX:0 Y:0 Z:-2 C:0 B:0\n",
                "M42 P1 S1" | "M42 P1 S0" | "M42 P2 S1" | "M42 P2 S0" => {
                    let nozzle = usize::from(line.contains("P2"));
                    let on = line.ends_with("S1");
                    if z != 0.0 {
                        assert_eq!(nozzle, usize::from(z > 0.0), "wrong valve at raw Z {z}");
                        if on {
                            assert_eq!(z.abs(), 3.0);
                            assert!(!held.iter().any(|&part| part));
                        } else {
                            assert_eq!(z.abs(), 4.0);
                            assert!(held[nozzle]);
                        }
                        held[nozzle] = on;
                        contacts[nozzle].push(z);
                    } else {
                        assert!(
                            !held.iter().any(|&part| part),
                            "PartOff probe while holding a part"
                        );
                    }
                    "ok\n"
                }
                "M105" | "M105 P1" => {
                    assert_eq!(z, 0.0, "sensor read outside shared safe Z");
                    let nozzle = usize::from(line.contains("P1"));
                    queries[nozzle] += 1;
                    match (nozzle, held[nozzle]) {
                        (0, false) => "ok\nvacuum: 10\n",
                        (0, true) => "ok\nvacuum: 50\n",
                        (1, false) => "ok\nvacuum2: 10\n",
                        (1, true) => "ok\nvacuum2: 50\n",
                        _ => unreachable!(),
                    }
                }
                motion if motion.starts_with("G1 ") => {
                    let words: Vec<_> = motion.split_whitespace().skip(1).collect();
                    if let Some(position) = words.iter().find_map(|word| word.strip_prefix('Z')) {
                        assert_eq!(words.len(), 2, "mixed-axis vertical move");
                        z = position.parse().unwrap();
                    } else {
                        assert_eq!(z, 0.0, "lateral movement outside shared safe Z");
                    }
                    "ok\n"
                }
                _ => panic!("unexpected command {line:?}"),
            };
            stream.get_mut().write_all(response.as_bytes()).unwrap();
        }
    });
    let output = directory.path().join("paired.job.xml");
    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let (contacts, queries) = peer.join().unwrap();
    assert_eq!(contacts, [vec![-3.0, -4.0], vec![3.0, 4.0]]);
    assert!(queries.into_iter().all(|count| count >= 4), "{queries:?}");
    assert_eq!(load_job(output).unwrap().pending().count(), 0);
}

#[test]
fn static_strip_persists_pockets_and_vision_strip_requires_camera_preflight() {
    const STRIP: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F" enabled="true" part-id="P" vision-enabled="false" standard-eia-481="true" max-feed-count="2">
        <location units="Millimeters" x="30" y="35" z="-3"/>
        <reference-hole-location units="Millimeters" x="10" y="10" z="-3"/>
        <last-hole-location units="Millimeters" x="18.2" y="10" z="-3"/>
        <part-pitch units="Millimeters" value="2"/>
    </feeder>"#;
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture_with_feeder(
        directory.path(),
        listener.local_addr().unwrap().port(),
        STRIP,
    );
    let result_path = directory.path().join("strip-confirmed.job.xml");
    let machine_path = directory.path().join("machine.xml");
    let static_machine = fs::read_to_string(&machine_path).unwrap();
    fs::write(
        &machine_path,
        static_machine.replace("vision-enabled=\"false\"", "vision-enabled=\"true\""),
    )
    .unwrap();
    let rejected = run(&source, &result_path);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("camera alignment"));
    assert!(!result_path.exists());
    assert!(!directory.path().join(".openpnp-rust-live.lock").exists());
    fs::write(&machine_path, static_machine).unwrap();

    let peer = thread::spawn(move || firmware(listener, false));
    let completed = run(&source, &result_path);
    assert!(
        completed.status.success(),
        "{}",
        String::from_utf8_lossy(&completed.stderr)
    );
    let trace = peer.join().unwrap();
    assert!(
        trace
            .iter()
            .any(|line| line.starts_with("G1 ") && line.contains("X8.0000"))
    );
    assert!(
        trace
            .iter()
            .any(|line| line.starts_with("G1 ") && line.contains("X10.0500"))
    );
    let saved = fs::read_to_string(machine_path).unwrap();
    let document = roxmltree::Document::parse(&saved).unwrap();
    let feeder = document
        .descendants()
        .find(|node| node.has_tag_name("feeder"))
        .unwrap();
    assert_eq!(feeder.attribute("feed-count"), Some("2"));
}

#[cfg(unix)]
#[test]
fn live_strip_camera_checks_position_and_image_before_pick() {
    use image::{Rgb, RgbImage};
    use std::os::unix::fs::PermissionsExt;

    const STRIP: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F" enabled="true" part-id="P" vision-enabled="true" standard-eia-481="true" max-feed-count="1" feed-count="0">
        <location units="Millimeters" x="30" y="35" z="-3"/>
        <reference-hole-location units="Millimeters" x="10" y="10" z="-3"/>
        <last-hole-location units="Millimeters" x="10" y="2" z="-3"/>
    </feeder>"#;
    const CAMERA: &str = r#"<cameras><camera id="CAM" light-actuator-id="LIGHT" after-capture-light-off="true" looking="Down" axis-X-id="x" axis-Y-id="y" settle-time-ms="0">
        <head-offsets units="Millimeters" x="2" y="3" z="0"/>
        <units-per-pixel units="Millimeters" x="0.05" y="0.0625"/>
    </camera></cameras>"#;
    for (report_error, blank_frame) in [(0, false), (1, false), (0, true)] {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture_with_feeder(dir, listener.local_addr().unwrap().port(), STRIP);
        fs::write(
            dir.join("live.board.xml"),
            BOARD
                .lines()
                .filter(|line| !line.contains("id=\"P2\""))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let machine = dir.join("machine.xml");
        let xml = fs::read_to_string(&machine)
            .unwrap()
            .replace("</head></heads>", &format!("{CAMERA}</head></heads>"))
            .replace("</actuators>", r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="LIGHT" name="Top" driver-id="D" value-type="Boolean"/></actuators>"#)
            .replace("</driver>", r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="LIGHT"><text>{True:M150 S1 P192 R255}{False:M150 S1 P0}</text></command></driver>"#);
        let xml = ['X', 'Y'].into_iter().fold(xml, |xml, letter| {
            xml.replace(
                &format!(r#"letter="{letter}"/>"#),
                &format!(r#"letter="{letter}" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
                    <soft-limit-low units="Millimeters" value="-5"/>
                    <soft-limit-high units="Millimeters" value="100"/>
                </axis>"#),
            )
        });
        fs::write(&machine, &xml).unwrap();

        let frame = dir.join("frame.png");
        RgbImage::from_fn(600, 450, |x, y| {
            let hole = !blank_frame
                && (0..5).any(|index| {
                    let dx = (f64::from(x) - 320.0) / 15.0;
                    let dy = (f64::from(y) - (105.0 + f64::from(index) * 64.0)) / 12.0;
                    dx * dx + dy * dy < 1.0
                });
            Rgb([if hole { 56 } else { 145 }; 3])
        })
        .save(&frame)
        .unwrap();
        let stub = dir.join("ffmpeg");
        fs::write(&stub, "#!/bin/sh\nfor dest do :; done\n: > \"$CAPTURE_MARK\"\n/bin/cp \"$RAW_FRAME\" \"$dest\"\n").unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        let marker = dir.join("captured");
        let output = dir.join("confirmed.job.xml");
        let peer = thread::spawn(move || {
            firmware_with_position(listener, false, Some(report_error), None, false, false)
        });
        let device = if cfg!(target_os = "linux") {
            "/dev/video0"
        } else {
            "0"
        };
        let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("run")
            .arg(&source)
            .arg("--config")
            .arg(dir)
            .args([
                "--driver",
                "D",
                "--gcode-feed-mm-per-min",
                "120",
                "--output",
            ])
            .arg(&output)
            .args(["--confirm-prepared", "--strip-camera-device", device])
            .env("PATH", dir)
            .env("RAW_FRAME", &frame)
            .env("CAPTURE_MARK", &marker)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        let trace = peer.join().unwrap();
        assert_eq!(marker.exists(), report_error == 0, "{stderr}");
        let observe = trace
            .iter()
            .position(|line| line.contains("X8.0000") && line.contains("Y7.0000"))
            .unwrap();
        assert!(trace[observe + 1..].iter().any(|line| line == "M114"));
        let lighting: Vec<_> = trace
            .iter()
            .filter(|line| line.starts_with("M150"))
            .map(String::as_str)
            .collect();
        if report_error == 0 {
            assert_eq!(lighting, ["M150 S1 P192 R255", "M150 S1 P0"]);
        } else {
            assert!(lighting.is_empty());
        }
        if report_error == 0 && !blank_frame {
            assert!(result.status.success(), "{stderr}");
            assert!(
                trace[observe + 1..].iter().any(|line| {
                    let x = line
                        .split_whitespace()
                        .find_map(|word| word.strip_prefix('X')?.parse::<f64>().ok());
                    x.is_some_and(|x| (x - 14.5).abs() < 0.02) && line.contains("Y11.5000")
                }),
                "{trace:?}"
            );
            assert!(trace.iter().any(|line| line.contains("Z-3.0000")));
            assert!(output.exists());
            assert_eq!(
                fs::read_to_string(&machine).unwrap(),
                xml.replace("feed-count=\"0\"", "feed-count=\"1\"")
            );
        } else {
            assert!(!result.status.success());
            let expected = if blank_frame {
                "no sprocket row"
            } else {
                "at strip camera capture"
            };
            assert!(stderr.contains(expected), "{stderr}");
            assert!(
                !trace.iter().any(|line| line.contains("Z-3.0000")),
                "{trace:?}"
            );
            assert!(!output.exists());
            assert_eq!(fs::read_to_string(&machine).unwrap(), xml);
        }
    }
}

#[cfg(unix)]
#[test]
fn live_bottom_camera_corrects_placement_and_stops_on_inference_failure() {
    use std::{io::Read, os::unix::fs::PermissionsExt};

    const CAMERA: &str = r#"<cameras><camera class="org.openpnp.machine.reference.camera.OpenPnpCaptureCamera" id="BOTTOM" light-actuator-id="LIGHT" after-capture-light-off="true" looking="Up" settle-time-ms="0">
        <head-offsets units="Millimeters" x="40" y="45" z="-6"/>
        <units-per-pixel units="Millimeters" x="0.05" y="0.05"/>
    </camera></cameras>"#;
    const ALIGNMENT: &str = r#"<part-alignments><part-alignment class="org.openpnp.machine.reference.vision.ReferenceBottomVision" enabled="true"/></part-alignments>"#;
    for detected in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let controller = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = fixture(dir, controller.local_addr().unwrap().port());
        fs::write(
            dir.join("live.board.xml"),
            BOARD
                .lines()
                .filter(|line| !line.contains("id=\"P2\""))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let machine = dir.join("machine.xml");
        let xml = fs::read_to_string(&machine)
            .unwrap()
            .replace("</machine>", &format!(r#"<actuators><actuator class="org.openpnp.machine.reference.ReferenceActuator" id="LIGHT" name="Bottom" driver-id="D" value-type="Boolean"/></actuators>{CAMERA}{ALIGNMENT}</machine>"#))
            .replace("</driver>", r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="LIGHT"><text>{True:M150 S1 P192 R255}{False:M150 S1 P0}</text></command></driver>"#)
            .replace(
                "</nozzle-tip>",
                r#"<max-pick-tolerance units="Millimeters" value="2"/></nozzle-tip>"#,
            )
            .replace(
                r"X:(?&lt;X&gt;\d+) Y:(?&lt;Y&gt;\d+) Z:(?&lt;Z&gt;-?\d+) C:(?&lt;C&gt;\d+)",
                r"X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)",
            );
        fs::write(&machine, xml).unwrap();

        let frame = dir.join("frame.png");
        image::RgbImage::new(200, 200).save(&frame).unwrap();
        let stub = dir.join("ffmpeg");
        fs::write(
            &stub,
            "#!/bin/sh\nfor dest do :; done\n/bin/cp \"$RAW_FRAME\" \"$dest\"\n",
        )
        .unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        let vision = TcpListener::bind("127.0.0.1:0").unwrap();
        let vision_port = vision.local_addr().unwrap().port().to_string();
        let vision_thread = thread::spawn(move || {
            vision.set_nonblocking(true).unwrap();
            let start = Instant::now();
            let accept = || loop {
                match vision.accept() {
                    Ok((peer, _)) => {
                        peer.set_nonblocking(false).unwrap();
                        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                        break peer;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            start.elapsed() < Duration::from_secs(8),
                            "missing bottom vision request"
                        );
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("vision accept: {error}"),
                }
            };
            let mut health = accept();
            let mut reader = BufReader::new(&mut health);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("GET /v1/health "));
            while line != "\r\n" {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
            }
            let body = r#"{"service":"openpnp-vision","contract_version":1,"encoder_session_id":"mock","heads":{"bottom-vision":{"status":"ok"}}}"#;
            write!(health, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            drop(health);

            let mut peer = accept();
            let mut reader = BufReader::new(&mut peer);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/infer "));
            let mut length = 0;
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(request["task"], "bottom-vision");
            assert!(
                request["image_png_base64"]
                    .as_str()
                    .unwrap()
                    .starts_with("iVBORw0KGgo")
            );
            let (status, body) = if detected {
                (
                    200,
                    r#"{"task":"bottom-vision","status":"DETECTED","confidence":0.95,"model_version":"mock-1","center_px":[120.0,100.0],"size_px":[20.0,20.0],"angle_deg":-90.0,"ambiguity":"none"}"#,
                )
            } else {
                (
                    409,
                    r#"{"status":"ERROR","error":{"code":"HEAD_UNAVAILABLE","detail":"no weights"}}"#,
                )
            };
            write!(peer, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });

        let controller_thread = thread::spawn(move || {
            firmware_with_position(controller, false, Some(0), None, false, false)
        });
        let output = dir.join("confirmed.job.xml");
        let device = if cfg!(target_os = "linux") {
            "/dev/video0"
        } else {
            "0"
        };
        let result = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("run")
            .arg(&source)
            .arg("--config")
            .arg(dir)
            .args([
                "--driver",
                "D",
                "--gcode-feed-mm-per-min",
                "120",
                "--output",
            ])
            .arg(&output)
            .args([
                "--confirm-prepared",
                "--bottom-camera-device",
                device,
                "--vision-port",
                &vision_port,
            ])
            .env("PATH", dir)
            .env("RAW_FRAME", &frame)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), detected, "{stderr}");
        vision_thread.join().unwrap();
        let trace = controller_thread.join().unwrap();
        let camera_xy = trace
            .iter()
            .position(|line| line.contains("X40.0000") && line.contains("Y45.0000"))
            .unwrap();
        let inspected = trace[camera_xy + 1..]
            .iter()
            .position(|line| line.contains("Z-5.0000"))
            .unwrap()
            + camera_xy
            + 1;
        assert!(
            trace[inspected + 1..].iter().any(|line| line == "M114"),
            "{trace:?}"
        );
        let retract = trace[inspected + 1..]
            .iter()
            .position(|line| line.contains("Z0.0000"))
            .unwrap()
            + inspected
            + 1;
        let light_commands: Vec<_> = trace[inspected..retract]
            .iter()
            .filter(|command| command.starts_with("M150"))
            .map(String::as_str)
            .collect();
        assert_eq!(light_commands, ["M150 S1 P192 R255", "M150 S1 P0"]);
        if detected {
            assert!(
                trace[retract + 1..]
                    .iter()
                    .any(|line| line.contains("X9.0000")
                        && line.contains("Y10.0000")
                        && line.contains("C-52.5000")),
                "{trace:?}"
            );
            assert!(
                trace[retract + 1..]
                    .iter()
                    .any(|line| line.contains("Z-4.0000"))
            );
            assert_eq!(load_job(&output).unwrap().pending().count(), 0);
        } else {
            assert!(stderr.contains("HEAD_UNAVAILABLE"), "{stderr}");
            assert!(
                !trace[inspected + 1..]
                    .iter()
                    .any(|line| line.contains("Z-4.0000")),
                "{trace:?}"
            );
            assert!(!output.exists());
        }
    }
}

const TIP_CHANGER: &str = r#"
    <changer-start-location units="Millimeters" x="10" y="0" z="-2" rotation="0"/>
    <changer-start-to-mid-speed>0.2</changer-start-to-mid-speed>
    <changer-mid-location units="Millimeters" x="11" y="0" z="-2" rotation="0"/>
    <changer-mid-to-mid-2-speed>0.4</changer-mid-to-mid-2-speed>
    <changer-mid-location-2 units="Millimeters" x="12" y="0" z="-2" rotation="0"/>
    <changer-mid-2-to-end-speed>0.5</changer-mid-2-to-end-speed>
    <changer-end-location units="Millimeters" x="13" y="0" z="-2" rotation="0"/>
  "#;

fn tip_change_fixture(directory: &Path, port: u16) -> PathBuf {
    let source = fixture(directory, port);
    let machine = directory.join("machine.xml");
    let xml = fs::read_to_string(&machine)
        .unwrap()
        .replace(
            r"X:(?&lt;X&gt;\d+) Y:(?&lt;Y&gt;\d+) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)",
            r"X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)",
        )
        .replace(
            r#"current-nozzle-tip-id="T">"#,
            r#"current-nozzle-tip-id="T" changer-enabled="true">"#,
        )
        .replace(
            r#"<compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids>"#,
            r#"<compatible-nozzle-tip-ids><string>T</string><string>T2</string></compatible-nozzle-tip-ids>"#,
        )
        .replace(
            "  </nozzle-tip></nozzle-tips>",
            &format!(
                "{TIP_CHANGER}  </nozzle-tip><nozzle-tip class=\"org.openpnp.machine.reference.ReferenceNozzleTip\" id=\"T2\">\n    <method-part-on>Absolute</method-part-on>\n    <method-part-off>Absolute</method-part-off>\n    <vacuum-level-part-on-low>45</vacuum-level-part-on-low>\n    <vacuum-level-part-on-high>60</vacuum-level-part-on-high>\n    <vacuum-level-part-off-low>5</vacuum-level-part-off-low>\n    <vacuum-level-part-off-high>30</vacuum-level-part-off-high>\n{TIP_CHANGER}</nozzle-tip></nozzle-tips>"
            ),
        );
    fs::write(&machine, xml).unwrap();
    let packages = directory.join("packages.xml");
    fs::write(
        &packages,
        fs::read_to_string(&packages)
            .unwrap()
            .replace("<string>T</string>", "<string>T2</string>"),
    )
    .unwrap();
    source
}

fn tip_change_firmware(listener: TcpListener, fail_at_move: Option<usize>) -> Vec<String> {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "CLI never opened its controller connection"
                );
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("accept: {error}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut stream = BufReader::new(stream);
    let mut commands = Vec::new();
    let mut axes = [0.0_f64; 4];
    let mut moves = 0usize;
    let mut holding = false;
    let mut failed = false;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).unwrap() == 0 {
            return commands;
        }
        let line = line.trim();
        commands.push(line.to_owned());
        assert!(
            !failed || !line.starts_with("G1 "),
            "moved after failed tip change"
        );
        let response = match line {
            "G21" | "G90" | "M400" => "ok\n".to_owned(),
            "M114" => {
                let [x, y, z, c] = axes;
                let x = if fail_at_move == Some(moves) && !failed {
                    failed = true;
                    x + 1.0
                } else {
                    x
                };
                format!("ok\nX:{x:.4} Y:{y:.4} Z:{z:.4} C:{c:.4}\n")
            }
            "M42 P1 S1" => {
                if axes[2] == -3.0 {
                    holding = true;
                }
                "ok\n".to_owned()
            }
            "M42 P1 S0" => {
                if holding && axes[2] == -4.0 {
                    holding = false;
                }
                "ok\n".to_owned()
            }
            "M105" => {
                assert_eq!(axes[2], 0.0, "vacuum checked away from Safe Z");
                if holding {
                    "ok\nvacuum: 50\n".to_owned()
                } else {
                    "ok\nvacuum: 10\n".to_owned()
                }
            }
            movement if movement.starts_with("G1 ") => {
                moves += 1;
                for word in movement.split_whitespace().skip(1) {
                    let (letter, value) = word.split_at(1);
                    if let Some(index) = "XYZC".find(letter) {
                        axes[index] = value.parse().unwrap();
                    }
                }
                "ok\n".to_owned()
            }
            _ => panic!("unexpected controller command {line:?}"),
        };
        stream.get_mut().write_all(response.as_bytes()).unwrap();
    }
}

#[test]
fn live_tip_change_unloads_then_loads_tip_and_persists_confirmed_state() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = tip_change_fixture(directory.path(), listener.local_addr().unwrap().port());
    let machine = directory.path().join("machine.xml");
    let before = fs::read_to_string(&machine).unwrap();
    let output = directory.path().join("tip-changed.job.xml");
    let peer = thread::spawn(move || tip_change_firmware(listener, None));
    let result = run(&source, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    assert!(!directory.path().join(".openpnp-rust-live.lock").exists());
    let after = fs::read_to_string(&machine).unwrap();
    assert!(
        after.contains(r#"current-nozzle-tip-id="T2""#),
        "confirmed tip was not saved"
    );
    assert!(!after.contains(r#"current-nozzle-tip-id="T""#));
    let trace = peer.join().unwrap();
    for feed in ["F24.00", "F48.00", "F60.00"] {
        assert!(
            trace
                .iter()
                .filter(|line| line.starts_with("G1 "))
                .any(|line| line.split_whitespace().any(|word| word == feed)),
            "missing saved edge speed {feed}: {trace:?}"
        );
    }
    let journal = directory.path().join("tip-changed.job.xml.run.jsonl");
    let records: Vec<serde_json::Value> = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let operations: Vec<_> = records
        .iter()
        .filter(|record| record["event"] == "started")
        .map(|record| record["operation"]["operation"].as_str().unwrap())
        .collect();
    assert_eq!(&operations[..2], ["unload_tip", "load_tip"]);
    let confirmed_tip_changes = records
        .iter()
        .filter(|record| record["event"] == "confirmed" && record["placement"].is_null())
        .count();
    assert!(confirmed_tip_changes >= 2);
    assert!(before.contains(r#"current-nozzle-tip-id="T""#));
}

#[test]
fn live_tip_change_stops_on_mismatched_position_and_keeps_reservation_and_journal() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = tip_change_fixture(directory.path(), listener.local_addr().unwrap().port());
    let machine = directory.path().join("machine.xml");
    let before = fs::read_to_string(&machine).unwrap();
    let output = directory.path().join("failed-tip-change.job.xml");
    let peer = thread::spawn(move || tip_change_firmware(listener, Some(2)));
    let result = run(&source, &output);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("tip change approach-at-safe-z"), "{stderr}");
    assert!(stderr.contains("reported"), "{stderr}");
    assert!(!output.exists());
    assert_eq!(fs::read_to_string(&machine).unwrap(), before);
    assert!(directory.path().join(".openpnp-rust-live.lock").is_file());
    let journal = directory.path().join("failed-tip-change.job.xml.run.jsonl");
    let records: Vec<serde_json::Value> = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(records.iter().any(|record| record["event"] == "failed"));
    assert!(!records.iter().any(|record| record["event"] == "confirmed"));
    let trace = peer.join().unwrap();
    assert_eq!(
        trace.iter().filter(|line| line.starts_with("G1 ")).count(),
        2,
        "{trace:?}"
    );
}

#[test]
fn live_tip_change_rejects_unsupported_changer_configuration_before_connecting() {
    const START: &str =
        "<changer-start-location units=\"Millimeters\" x=\"10\" y=\"0\" z=\"-2\" rotation=\"0\"/>";
    for (new, expected) in [
        (
            format!(
                "<changer-actuator-post-step-one>Latch</changer-actuator-post-step-one>{START}"
            ),
            "tip-change actuator",
        ),
        (
            "<changer-start-location units=\"Millimeters\" x=\"0\" y=\"0\" z=\"0\" rotation=\"0\"/>".to_owned(),
            "missing or uninitialized changer-start-location",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = tip_change_fixture(directory.path(), listener.local_addr().unwrap().port());
        let machine = directory.path().join("machine.xml");
        let before = fs::read_to_string(&machine)
            .unwrap()
            .replace(START, &new);
        fs::write(&machine, before.clone()).unwrap();
        let output = directory.path().join("rejected-tip-change.job.xml");
        let result = run(&source, &output);
        assert!(!result.status.success());
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!output.exists());
        assert!(!directory.path().join("rejected-tip-change.job.xml.run.jsonl").exists());
        assert!(!directory.path().join(".openpnp-rust-live.lock").exists());
        assert_eq!(fs::read_to_string(&machine).unwrap(), before);
        listener.set_nonblocking(true).unwrap();
        assert!(
            listener.accept().is_err(),
            "controller was opened for an unsupported tip changer"
        );
    }
}
