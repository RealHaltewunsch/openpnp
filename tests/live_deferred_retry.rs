#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    runtime::{LiveJobOptions, execute_live_job, recover_confirmed_job},
};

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

const BOARD: &str = r#"<openpnp-board name="live deferred test">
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
    fs::write(
        directory.join("machine.xml"),
        MACHINE
            .replace("@FEEDER@", TUBE_FEEDER)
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
    let xml = fs::read_to_string(&job).unwrap();
    fs::write(
        &job,
        xml.replacen(
            "</openpnp-job>",
            "<error-handling>Defer</error-handling></openpnp-job>",
            1,
        ),
    )
    .unwrap();
    job
}

/// Loopback controller that fails the retract after the second placement release.
fn firmware(listener: TcpListener) -> Vec<String> {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "live run never opened its controller connection"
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
    let (mut x, mut y, mut c) = (0.0, 0.0, 0.0);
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
        let response = match line {
            "G21" | "G90" | "M400" | "M150 S1 P192 R255" | "M150 S1 P0" => "ok\n",
            "M114" => "ok\nX:0 Y:0 Z:-2 C:0\n",
            "M42 P3 S3.50" | "M42 P4 S3.50" | "M42 P2 S2.25" | "M42 P3 S0" => {
                assert_eq!(z, 0.0, "feeder actuated before safe Z");
                "ok\n"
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
                    if released == 2 {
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
fn live_deferred_failure_stops_without_replay_and_journal_is_recoverable() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(directory.path(), listener.local_addr().unwrap().port());
    let original = fs::read_to_string(&source).unwrap();
    let output = directory.path().join("placed.job.xml");
    let job = load_job(&source).unwrap();
    let peer = thread::spawn(move || firmware(listener));

    let error = execute_live_job(
        &job,
        LiveJobOptions {
            source: &source,
            output: &output,
            configuration: directory.path(),
            driver_id: "D",
            serial_port: None,
            strip_camera_device: None,
            bottom_camera_device: None,
            vision_port: 0,
            feed_mm_per_min: 120.0,
        },
        || false,
    )
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("retract interlock"), "{message}");
    assert!(
        message.contains("deferred placement retry pending"),
        "{message}"
    );
    assert!(message.contains("placement B:P2"), "{message}");
    assert!(message.contains("feeder F"), "{message}");
    assert!(message.contains("attempt 1/5"), "{message}");
    assert!(message.contains("reconcile the machine"), "{message}");
    assert!(!output.exists());
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    let reservation = directory.path().join(".openpnp-rust-live.lock");
    assert!(
        reservation.is_file(),
        "a failed live operation must keep the machine reservation locked"
    );

    let trace = peer.join().unwrap();
    assert!(
        trace.last().is_some_and(|line| line.contains("Z0.0000")),
        "{trace:?}"
    );
    assert_eq!(
        trace
            .iter()
            .filter(|line| line.contains("X20.0000"))
            .count(),
        1,
        "failed operation was replayed: {trace:?}"
    );
    assert_eq!(
        trace
            .iter()
            .filter(|line| line.contains("Z-4.0000"))
            .count(),
        2,
        "failed operation was replayed: {trace:?}"
    );

    let journal = directory.path().join("placed.job.xml.run.jsonl");
    let records: Vec<serde_json::Value> = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let failed: Vec<_> = records
        .iter()
        .filter(|record| record["event"] == "failed")
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["reconciliation_required"], true);
    let deferred = &failed[0]["deferred"];
    assert_eq!(deferred["operation_index"], 5);
    assert_eq!(deferred["feeder_id"], "F");
    assert_eq!(deferred["board_id"], "B");
    assert_eq!(deferred["placement_id"], "P2");
    assert_eq!(deferred["placement_processing_count"], 1);
    assert_eq!(deferred["max_placement_retries"], 5);
    assert_eq!(deferred["feeder_fault_limit"], 3);
    assert_eq!(deferred["feeder_fault_window_size"], 6);
    assert_eq!(deferred["feeder_faults"], serde_json::json!([true, false]));
    assert_eq!(deferred["feeder_disabled"], false);
    assert_eq!(
        records
            .iter()
            .filter(|record| { record["event"] == "confirmed" && record["placement"].is_object() })
            .count(),
        1,
        "only the first placement must be confirmed"
    );

    let recovered = directory.path().join("recovered.job.xml");
    assert_eq!(recover_confirmed_job(&journal, &recovered).unwrap(), 1);
    let pending: Vec<_> = load_job(&recovered)
        .unwrap()
        .pending()
        .map(|target| target.placement_id.clone())
        .collect();
    assert_eq!(pending, ["P2"]);
    assert!(
        reservation.is_file(),
        "recovery cannot clear the reservation"
    );

    // Older journals did not record deferred or reconciliation fields.
    let old_journal = directory.path().join("old.run.jsonl");
    let mut old = String::new();
    for line in fs::read_to_string(&journal).unwrap().lines() {
        let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
        if record["event"] == "failed" {
            let object = record.as_object_mut().unwrap();
            object.remove("deferred");
            object.remove("reconciliation_required");
        }
        old.push_str(&serde_json::to_string(&record).unwrap());
        old.push('\n');
    }
    fs::write(&old_journal, old).unwrap();
    let old_recovered = directory.path().join("old-recovered.job.xml");
    assert_eq!(
        recover_confirmed_job(&old_journal, &old_recovered).unwrap(),
        1
    );
    let pending: Vec<_> = load_job(&old_recovered)
        .unwrap()
        .pending()
        .map(|target| target.placement_id.clone())
        .collect();
    assert_eq!(pending, ["P2"]);
}
