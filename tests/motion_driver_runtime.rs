#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use openpnp::{
    controller::{ActuatorQuery, ControllerQuery},
    gcode::DriverMove,
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    routes::BooleanActuation,
    runtime::{LiveJobOptions, execute_live_job},
};

const ACTUATOR_MACHINE: &str = r#"<openpnp-machine>
<machine>
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
  <heads><head class="org.openpnp.machine.reference.ReferenceHead" id="H">
    <actuators>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S" name="Sensor" driver-id="D" value-type="Boolean" coordinated-before-read="false"/>
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" communications="tcp" timeout-milliseconds="300" units="Millimeters">
    <tcp ip-address="127.0.0.1" port="@PORT@"/>
    <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
    <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
    <command type="COMMAND_ERROR_REGEX"><text>error:.*</text></command>
    <command type="GET_POSITION_COMMAND"><text>M114</text></command>
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)</text></command>
    <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
    <command type="ACTUATOR_READ_COMMAND" head-mountable-id="S"><text>READ A1</text></command>
    <command type="ACTUATOR_READ_REGEX" head-mountable-id="S"><text>read:a1:(?&lt;Value&gt;-?\d+)</text></command>
  </driver></drivers>
</machine>
</openpnp-machine>"#;

fn write_actuator_machine(directory: &Path, port: u16, source: &str) -> PathBuf {
    let path = directory.join("machine.xml");
    fs::write(&path, source.replace("@PORT@", &port.to_string())).unwrap();
    path
}

fn spawn_read_firmware(
    listener: TcpListener,
    read_reply: &'static str,
    close_after_read: bool,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let response = match line.trim() {
                "G21" | "G90" | "M400" => "ok\n".to_owned(),
                "M114" => "ok\nX:0.0000 Y:0.0000 Z:0.0000 C:0.0000\n".to_owned(),
                "READ A1" => {
                    reader.get_mut().write_all(read_reply.as_bytes()).unwrap();
                    if close_after_read {
                        break;
                    }
                    continue;
                }
                _ => "ok\n".to_owned(),
            };
            reader.get_mut().write_all(response.as_bytes()).unwrap();
        }
    })
}

#[test]
fn gcode_driver_actuator_read_matches_java_test_cases() {
    // Port of GcodeDriverTest.testActuatorRead.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = spawn_read_firmware(listener, "read:a1:497\nok\n", false);
    let directory = tempfile::tempdir().unwrap();
    let path = write_actuator_machine(directory.path(), port, ACTUATOR_MACHINE);
    let actuator = ActuatorQuery::load(&path, "S").unwrap();
    let mut connection = ControllerQuery::load(&path, "D")
        .unwrap()
        .connect(None)
        .unwrap();
    let reading = connection.read_actuator(&actuator).unwrap();
    assert_eq!(reading.actuator_id, "S");
    assert_eq!(reading.value, "497");
    drop(connection);
    peer.join().unwrap();

    // Port of GcodeDriverTest.testActuatorReadNoRegex.
    let directory = tempfile::tempdir().unwrap();
    let line = "<command type=\"ACTUATOR_READ_REGEX\" head-mountable-id=\"S\"><text>read:a1:(?&lt;Value&gt;-?\\d+)</text></command>";
    assert!(ACTUATOR_MACHINE.contains(line));
    let path = write_actuator_machine(
        directory.path(),
        1,
        &ACTUATOR_MACHINE.replace(&format!("{line}\n"), ""),
    );
    let error = ActuatorQuery::load(&path, "S")
        .err()
        .expect("missing read regex must fail");
    assert!(
        format!("{error:#}").contains("missing ACTUATOR_READ_REGEX"),
        "{error:#}"
    );

    // Port of GcodeDriverTest.testActuatorReadNoCommand.
    let directory = tempfile::tempdir().unwrap();
    let line = "<command type=\"ACTUATOR_READ_COMMAND\" head-mountable-id=\"S\"><text>READ A1</text></command>";
    assert!(ACTUATOR_MACHINE.contains(line));
    let path = write_actuator_machine(
        directory.path(),
        1,
        &ACTUATOR_MACHINE.replace(&format!("{line}\n"), ""),
    );
    let error = ActuatorQuery::load(&path, "S")
        .err()
        .expect("missing read command must fail");
    assert!(
        format!("{error:#}").contains("missing ACTUATOR_READ_COMMAND"),
        "{error:#}"
    );

    // Port of GcodeDriverTest.testActuatorReadBadRegex: a configured regex
    // that does not match the controller response must fail the read.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = spawn_read_firmware(listener, "read:a1:497\nok\n", true);
    let directory = tempfile::tempdir().unwrap();
    let bad = ACTUATOR_MACHINE.replace(
        "read:a1:(?&lt;Value&gt;-?\\d+)",
        "other:(?&lt;Value&gt;-?\\d+)",
    );
    let path = write_actuator_machine(directory.path(), port, &bad);
    let actuator = ActuatorQuery::load(&path, "S").unwrap();
    let mut connection = ControllerQuery::load(&path, "D")
        .unwrap()
        .connect(None)
        .unwrap();
    let error = connection.read_actuator(&actuator).unwrap_err();
    assert!(
        format!("{error:#}").contains("disconnected")
            || format!("{error:#}").contains("no matching actuator response"),
        "{error:#}"
    );
    drop(connection);
    peer.join().unwrap();
}

const NULL_MACHINE: &str = r#"<openpnp-machine>
<machine>
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
  <heads><head class="org.openpnp.machine.reference.ReferenceHead" id="H">
    <actuators>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V" name="Valve" driver-id="D" value-type="Boolean" coordinated-before-read="false"/>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S" name="Sensor" driver-id="D" value-type="Double" coordinated-before-read="false"/>
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.NullDriver" id="D" feed-rate-mm-per-minute="5000"/></drivers>
</machine>
</openpnp-machine>"#;

#[test]
fn null_driver_tracks_positions_and_actuations_without_a_transport() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, NULL_MACHINE).unwrap();
    let query = ControllerQuery::load(&path, "D").unwrap();
    query.validate_live_start().unwrap();
    assert!(query.validate_home_for_setup().is_err());
    let mut controller = query.connect(None).unwrap();
    let initial = controller.begin_live().unwrap();
    assert_eq!(initial.axes.len(), 4);
    assert!(initial.axes.iter().all(|axis| axis.coordinate == 0.0));

    controller
        .execute_move(&DriverMove {
            driver_id: "D".to_owned(),
            commands: vec!["G1 X12.5000 Y-3.0000 Z0.0000 C45.0000 F120.00".to_owned()],
            pre_move_commands: Vec::new(),
        })
        .unwrap();
    let report = controller.read_position().unwrap();
    let positions: Vec<_> = report
        .axes
        .iter()
        .map(|axis| (axis.letter.as_str(), axis.coordinate))
        .collect();
    assert_eq!(
        positions,
        vec![("X", 12.5), ("Y", -3.0), ("Z", 0.0), ("C", 45.0)]
    );

    let sensor = ActuatorQuery::load(&path, "S").unwrap();
    assert_eq!(controller.read_actuator(&sensor).unwrap().value, "10");
    controller
        .execute_boolean(&BooleanActuation {
            driver_id: "D".to_owned(),
            actuator_id: "V".to_owned(),
            on: true,
            commands: vec!["M42 P0 S1".to_owned()],
            dwell_ms: 0,
        })
        .unwrap();
    assert_eq!(controller.read_actuator(&sensor).unwrap().value, "50");
    controller
        .execute_boolean(&BooleanActuation {
            driver_id: "D".to_owned(),
            actuator_id: "V".to_owned(),
            on: false,
            commands: vec!["M42 P0 S0".to_owned()],
            dwell_ms: 0,
        })
        .unwrap();
    assert_eq!(controller.read_actuator(&sensor).unwrap().value, "10");
}

const LIVE_MACHINE: &str = r#"<openpnp-machine>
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

const LIVE_BOARD: &str = r#"<openpnp-board name="live test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
      <placement id="P2" side="Top" part-id="P" type="Place"><location units="Millimeters" x="20" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

const TUBE_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" enabled="true" part-id="P">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
  </feeder>"#;

enum LiveDriver {
    Null,
    AsyncFlowControl,
    AsyncBothDisabled,
}

fn null_driver_block() -> String {
    let start = LIVE_MACHINE
        .find("<drivers>")
        .expect("live machine has drivers");
    let end = LIVE_MACHINE[start..]
        .find("</drivers>")
        .expect("live machine has closing drivers")
        + start
        + "</drivers>".len();
    format!(
        "{}{}{}",
        &LIVE_MACHINE[..start],
        r#"<drivers><driver class="org.openpnp.machine.reference.driver.NullDriver" id="D" feed-rate-mm-per-minute="5000"/></drivers>"#,
        &LIVE_MACHINE[end..]
    )
}

fn live_fixture(directory: &Path, driver: LiveDriver, port: u16) -> PathBuf {
    let (mut machine, port) = match driver {
        LiveDriver::Null => (
            null_driver_block().replace("<method-part-off>Absolute</method-part-off>", "<method-part-off>None</method-part-off>"),
            None,
        ),
        LiveDriver::AsyncFlowControl | LiveDriver::AsyncBothDisabled => (
            LIVE_MACHINE
                .replace(
                    "org.openpnp.machine.reference.driver.GcodeDriver",
                    "org.openpnp.machine.reference.driver.GcodeAsyncDriver",
                )
                .replace(
                    "timeout-milliseconds=\"2000\" units=\"Millimeters\">",
                    if matches!(driver, LiveDriver::AsyncFlowControl) {
                        "timeout-milliseconds=\"2000\" units=\"Millimeters\" reported-location-confirmation=\"false\" confirmation-flow-control=\"true\">"
                    } else {
                        "timeout-milliseconds=\"2000\" units=\"Millimeters\" reported-location-confirmation=\"false\" confirmation-flow-control=\"false\">"
                    },
                ),
            Some(port),
        ),
    };
    machine = machine.replace("@FEEDER@", TUBE_FEEDER);
    machine = match port {
        Some(port) => machine.replace("@PORT@", &port.to_string()),
        None => machine,
    };
    fs::write(directory.join("machine.xml"), machine).unwrap();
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
    fs::write(&board, LIVE_BOARD).unwrap();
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

fn run_live_job(directory: &Path, source: &Path) -> anyhow::Result<usize> {
    let output = directory.join("placed.job.xml");
    let plan = load_job(source).unwrap();
    let count = execute_live_job(
        &plan,
        LiveJobOptions {
            source,
            configuration: directory,
            output: &output,
            driver_id: "D",
            serial_port: None,
            strip_camera_device: None,
            bottom_camera_device: None,
            vision_port: 0,
            feed_mm_per_min: 120.0,
        },
        || false,
    )?;
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    Ok(count)
}

fn spawn_live_firmware(listener: TcpListener) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut trace = Vec::new();
        let (mut x, mut y, mut z, mut c) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        let mut holding = false;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let line = line.trim().to_owned();
            trace.push(line.clone());
            let response = if line.starts_with("G1 ") || line.starts_with("G0 ") {
                for word in line.split_whitespace().skip(1) {
                    let parse = |prefix: &str| {
                        word.strip_prefix(prefix)
                            .and_then(|v| v.parse::<f64>().ok())
                    };
                    if let Some(value) = parse("X") {
                        x = value;
                    } else if let Some(value) = parse("Y") {
                        y = value;
                    } else if let Some(value) = parse("Z") {
                        z = value;
                    } else if let Some(value) = parse("C") {
                        c = value;
                    }
                }
                "ok\n".to_owned()
            } else {
                match line.as_str() {
                    "G21" | "G90" | "M400" | "M150 S1 P192 R255" | "M150 S1 P0" => {
                        "ok\n".to_owned()
                    }
                    "M114" => format!("ok\nX:{x} Y:{y} Z:{z} C:{c}\n"),
                    "M105" => format!("ok\nvacuum: {}\n", if holding { 50 } else { 10 }),
                    "M42 P1 S1" => {
                        holding = (z - -3.0).abs() < 1e-6;
                        "ok\n".to_owned()
                    }
                    "M42 P1 S0" => {
                        holding = false;
                        "ok\n".to_owned()
                    }
                    _ => "ok\n".to_owned(),
                }
            };
            reader.get_mut().write_all(response.as_bytes()).unwrap();
        }
        trace
    })
}

#[test]
fn null_driver_live_job_completes_without_a_controller_transport() {
    let directory = tempfile::tempdir().unwrap();
    let source = live_fixture(directory.path(), LiveDriver::Null, 0);
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 2);
}

#[test]
fn async_driver_confirmation_flow_control_without_reported_location_completes() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let source = live_fixture(directory.path(), LiveDriver::AsyncFlowControl, port);
    let peer = spawn_live_firmware(listener);
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 2);
    let trace = peer.join().unwrap();
    assert_eq!(
        trace.iter().filter(|line| line.as_str() == "M114").count(),
        1,
        "confirmation-flow-control must not require a reported-location endpoint check: {trace:?}"
    );
    assert!(trace.iter().any(|line| line == "M42 P1 S0"));
}

#[test]
fn async_driver_requires_location_or_flow_control_confirmation() {
    let directory = tempfile::tempdir().unwrap();
    let source = live_fixture(directory.path(), LiveDriver::AsyncBothDisabled, 1);
    let error = run_live_job(directory.path(), &source).unwrap_err();
    assert!(
        format!("{error:#}")
            .contains("requires reported-location-confirmation or confirmation-flow-control"),
        "{error:#}"
    );
}
