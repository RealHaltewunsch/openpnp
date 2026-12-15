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
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;\d+) Y:(?&lt;Y&gt;\d+) Z:(?&lt;Z&gt;-?\d+) C:(?&lt;C&gt;\d+)</text></command>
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
            "G21" | "G90" | "M400" => "ok\n",
            "M114" => "ok\nX:0 Y:0 Z:-2 C:0\n",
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
            "M105" => {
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
                    "ok\n"
                }
            }
            _ => panic!("unexpected controller command {line:?}"),
        };
        stream.get_mut().write_all(response.as_bytes()).unwrap();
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
        .arg(journal)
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
}
