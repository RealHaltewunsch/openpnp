#![cfg(feature = "controller")]

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    runtime::{LiveJobOptions, execute_live_job, preflight_live_job},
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
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" driver-id="D" value-type="Boolean" index="1" axis-X-id="x" axis-Y-id="y" axis-Z-id="z">
        <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
      </actuator>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PEEL" name="Peel" driver-id="D" value-type="Boolean" index="2">
        <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
      </actuator>
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" communications="tcp" timeout-milliseconds="2000" units="Millimeters">
    <tcp ip-address="127.0.0.1" port="@PORT@"/>
    <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
    <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
    <command type="COMMAND_ERROR_REGEX"><text>error:.*</text></command>
    <command type="GET_POSITION_COMMAND"><text>M114</text></command>
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)</text></command>
    <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V"><text>{True:M42 P1 S1}{False:M42 P1 S0}</text></command>
    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="ADV"><text>{True:M42 P3 S1}{False:M42 P3 S0}</text></command>
    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="PEEL"><text>{True:M42 P4 S1}{False:M42 P4 S0}</text></command>
    <command type="ACTUATOR_READ_COMMAND" head-mountable-id="S"><text>M105</text></command>
    <command type="ACTUATOR_READ_REGEX" head-mountable-id="S"><text>vacuum: (?&lt;Value&gt;\d+)</text></command>
  </driver></drivers>
  <feeders>@FEEDER@</feeders>
  <nozzle-tips><nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T">
    <diameter-low value="1.0" units="Millimeters"/>
    <method-part-on>Absolute</method-part-on>
    <method-part-off>Absolute</method-part-off>
    <vacuum-level-part-on-low>45</vacuum-level-part-on-low>
    <vacuum-level-part-on-high>60</vacuum-level-part-on-high>
    <vacuum-level-part-off-low>5</vacuum-level-part-off-low>
    <vacuum-level-part-off-high>30</vacuum-level-part-off-high>
  </nozzle-tip></nozzle-tips>
</machine>
</openpnp-machine>"#;

const DRAG_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F" enabled="true" part-id="P" actuator-name="Advance" peel-off-actuator-name="Peel">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="0"/>
    <feed-start-location units="Millimeters" x="10" y="20" z="-3"/>
    <feed-end-location units="Millimeters" x="14" y="20" z="-3"/>
    <part-pitch value="4.0" units="Millimeters"/>
    <feed-speed>1.5</feed-speed>
    <backoff-distance value="1.0" units="Millimeters"/>
    <vision enabled="false"/>
  </feeder>"#;

const LEVER_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLeverFeeder" id="F" enabled="true" part-id="P" actuator-name="Advance">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="0"/>
    <feed-start-location units="Millimeters" x="10" y="20" z="-3"/>
    <feed-end-location units="Millimeters" x="14" y="20" z="-3"/>
    <part-pitch value="4.0" units="Millimeters"/>
    <feed-speed>1.0</feed-speed>
    <vision enabled="false"/>
  </feeder>"#;

const PUSH_PULL_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F" enabled="true" part-id="P" actuator-name="Advance" peel-off-actuator-name="Peel" calibration-trigger="None" included-push-1="true" included-push-2="false" included-push-3="false" included-push-end="true" included-pull-0="true" included-pull-1="false" included-pull-2="false" included-pull-3="false" included-multi-0="true" included-multi-1="false" included-multi-2="false" included-multi-3="false" included-multi-end="true">
    <location units="Millimeters" x="30" y="35" z="-3" rotation="0"/>
    <hole-1-location units="Millimeters" x="0" y="0" z="0"/>
    <hole-2-location units="Millimeters" x="0" y="4" z="0"/>
    <feed-start-location units="Millimeters" x="10" y="20" z="-3"/>
    <feed-mid-1-location units="Millimeters" x="11" y="20" z="-3"/>
    <feed-mid-2-location units="Millimeters" x="12" y="20" z="-3"/>
    <feed-mid-3-location units="Millimeters" x="13" y="20" z="-3"/>
    <feed-end-location units="Millimeters" x="14" y="20" z="-3"/>
    <part-pitch value="4.0" units="Millimeters"/>
    <feed-pitch value="4.0" units="Millimeters"/>
  </feeder>"#;

const BLINDS_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="F" enabled="true" part-id="P" vision-enabled="false" cover-type="BlindsCover" cover-actuation="OpenOnFirstUse" first-pocket="1" last-pocket="2" feed-count="0" push-speed="0.5">
    <location units="Millimeters" x="0" y="0" z="-3" rotation="30"/>
    <fiducial-1-location units="Millimeters" x="0" y="0" z="0" rotation="0"/>
    <fiducial-2-location units="Millimeters" x="100" y="0" z="0" rotation="0"/>
    <fiducial-3-location units="Millimeters" x="0" y="100" z="0" rotation="0"/>
    <tape-length value="10" units="Millimeters"/>
    <pocket-pitch value="4" units="Millimeters"/>
    <pocket-centerline value="3" units="Millimeters"/>
    <edge-open-distance value="5" units="Millimeters"/>
    <push-z-offset value="0.5" units="Millimeters"/>
  </feeder>"#;

const BOARD: &str = r#"<openpnp-board name="feeder live test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

const TWO_PLACEMENT_BOARD: &str = r#"<openpnp-board name="feeder live two-part test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
      <placement id="P2" side="Top" part-id="P" type="Place"><location units="Millimeters" x="20" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

fn fixture(directory: &Path, port: u16, feeder: &str) -> std::path::PathBuf {
    fixture_with_board(directory, port, feeder, BOARD)
}

fn fixture_with_board(
    directory: &Path,
    port: u16,
    feeder: &str,
    board_contents: &str,
) -> std::path::PathBuf {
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
    fs::write(&board, board_contents).unwrap();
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

fn options<'a>(source: &'a Path, configuration: &'a Path, output: &'a Path) -> LiveJobOptions<'a> {
    LiveJobOptions {
        source,
        output,
        configuration,
        driver_id: "D",
        serial_port: None,
        strip_camera_device: None,
        bottom_camera_device: None,
        vision_port: 0,
        feed_mm_per_min: 120.0,
    }
}

fn firmware(listener: TcpListener) -> Vec<String> {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "live executor never opened the controller connection"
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
    let mut trace = Vec::new();
    let (mut x, mut y, mut z, mut c) = (0.0f64, 0.0f64, -2.0f64, 0.0f64);
    let mut holding = false;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).unwrap() == 0 {
            return trace;
        }
        let line = line.trim();
        trace.push(line.to_owned());
        let response = match line {
            "G21" | "G90" | "M400" => "ok\n".to_owned(),
            "M114" => format!("ok\nX:{x} Y:{y} Z:{z} C:{c}\n"),
            "M42 P1 S1" => {
                if z == -3.0 {
                    holding = true;
                } else {
                    assert!(!holding, "pick vacuum opened before contact depth");
                }
                "ok\n".to_owned()
            }
            "M42 P1 S0" => {
                holding = false;
                "ok\n".to_owned()
            }
            "M42 P3 S1" | "M42 P3 S0" | "M42 P4 S1" | "M42 P4 S0" => "ok\n".to_owned(),
            "M105" => {
                if holding {
                    "ok\nvacuum: 50\n".to_owned()
                } else {
                    "ok\nvacuum: 10\n".to_owned()
                }
            }
            movement if movement.starts_with("G1 ") => {
                for word in movement.split_whitespace().skip(1) {
                    if let Some(value) = word.strip_prefix('X') {
                        x = value.parse().unwrap();
                    } else if let Some(value) = word.strip_prefix('Y') {
                        y = value.parse().unwrap();
                    } else if let Some(value) = word.strip_prefix('Z') {
                        z = value.parse().unwrap();
                    } else if let Some(value) = word.strip_prefix('C') {
                        c = value.parse().unwrap();
                    }
                }
                "ok\n".to_owned()
            }
            _ => panic!("unexpected controller command {line:?}"),
        };
        stream.get_mut().write_all(response.as_bytes()).unwrap();
    }
}

fn g1_words(line: &str) -> Option<HashMap<char, f64>> {
    if !line.starts_with("G1 ") {
        return None;
    }
    let mut words = HashMap::new();
    for token in line.split_whitespace().skip(1) {
        let mut chars = token.chars();
        let letter = chars.next()?;
        let value = chars.as_str().parse::<f64>().ok()?;
        words.insert(letter, value);
    }
    Some(words)
}

fn g1_index(
    trace: &[String],
    start: usize,
    expected: impl Fn(&HashMap<char, f64>) -> bool,
) -> usize {
    trace[start..]
        .iter()
        .position(|line| g1_words(line).is_some_and(|words| expected(&words)))
        .map(|offset| start + offset)
        .unwrap_or_else(|| panic!("missing expected G1 move in trace: {trace:#?}"))
}

fn line_index(trace: &[String], start: usize, expected: &str) -> usize {
    trace[start..]
        .iter()
        .position(|line| line == expected)
        .map(|offset| start + offset)
        .unwrap_or_else(|| {
            panic!("missing expected controller command {expected:?} in trace: {trace:#?}")
        })
}

fn run_live_board(feeder: &str, board: &str) -> (usize, Vec<String>) {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture_with_board(
        directory.path(),
        listener.local_addr().unwrap().port(),
        feeder,
        board,
    );
    let output = directory.path().join("completed.job.xml");
    let peer = thread::spawn(move || firmware(listener));
    let job = load_job(&source).unwrap();
    let count = execute_live_job(&job, options(&source, directory.path(), &output), || false)
        .unwrap_or_else(|error| panic!("live feeder job failed: {error:#}"));
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    (count, peer.join().unwrap())
}

fn run_live(feeder: &str) -> Vec<String> {
    let (count, trace) = run_live_board(feeder, BOARD);
    assert_eq!(count, 1);
    trace
}

#[test]
fn live_drag_feeder_executes_actuator_moves_peel_off_and_backoff() {
    let trace = run_live(DRAG_FEEDER);
    let start_xy = g1_index(&trace, 0, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && !words.contains_key(&'Z')
    });
    assert_eq!(g1_words(&trace[start_xy]).unwrap().get(&'F'), Some(&120.0));
    let advance_on = line_index(&trace, start_xy, "M42 P3 S1");
    let feed_start = g1_index(&trace, advance_on, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
    });
    let feed_end = g1_index(&trace, feed_start, |words| {
        words.get(&'X') == Some(&14.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
            && words.get(&'F') == Some(&180.0)
    });
    let peel_on = line_index(&trace, feed_end, "M42 P4 S1");
    let peel_off = line_index(&trace, peel_on + 1, "M42 P4 S0");
    let backoff = g1_index(&trace, peel_off, |words| {
        words.get(&'X') == Some(&13.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
            && words.get(&'F') == Some(&180.0)
    });
    let advance_off = line_index(&trace, backoff, "M42 P3 S0");
    let approach = g1_index(&trace, advance_off, |words| {
        words.get(&'X') == Some(&30.0)
            && words.get(&'Y') == Some(&35.0)
            && !words.contains_key(&'Z')
    });
    let contact = g1_index(&trace, approach, |words| {
        !words.contains_key(&'X') && !words.contains_key(&'Y') && words.get(&'Z') == Some(&-3.0)
    });
    let pick_vacuum = line_index(&trace, contact, "M42 P1 S1");
    assert!(pick_vacuum > contact);
}

#[test]
fn live_lever_feeder_executes_push_and_return_cycles() {
    let trace = run_live(LEVER_FEEDER);
    let start_xy = g1_index(&trace, 0, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && !words.contains_key(&'Z')
    });
    assert_eq!(g1_words(&trace[start_xy]).unwrap().get(&'F'), Some(&120.0));
    let advance_on = line_index(&trace, start_xy, "M42 P3 S1");
    let feed_end = g1_index(&trace, advance_on, |words| {
        words.get(&'X') == Some(&14.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
            && words.get(&'F') == Some(&120.0)
    });
    let feed_return = g1_index(&trace, feed_end, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && !words.contains_key(&'Z')
            && words.get(&'F') == Some(&120.0)
    });
    let advance_off = line_index(&trace, feed_return, "M42 P3 S0");
    let approach = g1_index(&trace, advance_off, |words| {
        words.get(&'X') == Some(&30.0)
            && words.get(&'Y') == Some(&35.0)
            && !words.contains_key(&'Z')
    });
    let contact = g1_index(&trace, approach, |words| {
        !words.contains_key(&'X') && !words.contains_key(&'Y') && words.get(&'Z') == Some(&-3.0)
    });
    let pick_vacuum = line_index(&trace, contact, "M42 P1 S1");
    assert!(pick_vacuum > contact);
}

#[test]
fn live_drag_feeder_skips_every_second_physical_feed_for_two_mm_pitch() {
    let feeder = DRAG_FEEDER.replace(
        r#"<part-pitch value="4.0" units="Millimeters"/>"#,
        r#"<part-pitch value="2.0" units="Millimeters"/>"#,
    );
    let (count, trace) = run_live_board(&feeder, TWO_PLACEMENT_BOARD);
    assert_eq!(count, 2);
    assert_eq!(
        trace
            .iter()
            .filter(|line| line.as_str() == "M42 P3 S1")
            .count(),
        1,
        "the second 2 mm pitch feed must skip the physical drag: {trace:#?}"
    );
    assert_eq!(
        trace
            .iter()
            .filter(|line| line.as_str() == "M42 P3 S0")
            .count(),
        1
    );
}

#[test]
fn live_push_pull_feeder_executes_push_take_up_and_pull_sequence() {
    let trace = run_live(PUSH_PULL_FEEDER);
    let start = line_index(&trace, 0, "M42 P3 S1");
    let mid = g1_index(&trace, 0, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && !words.contains_key(&'Z')
    });
    let contact = g1_index(&trace, mid, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
    });
    assert!(
        contact < start,
        "push-pull should move to feed start before actuating: {trace:#?}"
    );
    let push1 = g1_index(&trace, start, |words| {
        words.get(&'X') == Some(&11.0) && words.get(&'Z') == Some(&-3.0)
    });
    let end = g1_index(&trace, push1, |words| {
        words.get(&'X') == Some(&14.0) && words.get(&'Z') == Some(&-3.0)
    });
    let take_up = line_index(&trace, end, "M42 P4 S1");
    let pull = g1_index(&trace, take_up, |words| {
        words.get(&'X') == Some(&10.0)
            && words.get(&'Y') == Some(&20.0)
            && words.get(&'Z') == Some(&-3.0)
    });
    let take_up_off = line_index(&trace, pull, "M42 P4 S0");
    let release = line_index(&trace, take_up_off, "M42 P3 S0");
    let pick_xy = g1_index(&trace, release, |words| {
        words.get(&'X') == Some(&30.0) && words.get(&'Y') == Some(&35.0)
    });
    assert!(pick_xy > release);
}

#[test]
fn live_push_pull_skip_next_skips_actuation_and_accepts_live_preflight() {
    let feeder = PUSH_PULL_FEEDER.replace(r#"id="F""#, r#"id="F" feed-options="SkipNext""#);
    let trace = run_live(&feeder);
    assert!(
        !trace.iter().any(|line| line == "M42 P3 S1"),
        "SkipNext push-pull must not actuate: {trace:#?}"
    );
    assert!(
        !trace.iter().any(|line| line == "M42 P4 S1"),
        "SkipNext push-pull must not run the take-up actuator: {trace:#?}"
    );
}

#[test]
fn live_push_pull_multi_part_cycle_only_actuates_when_tape_advances() {
    let feeder = PUSH_PULL_FEEDER.replace(
        r#"<part-pitch value="4.0" units="Millimeters"/>"#,
        r#"<part-pitch value="2.0" units="Millimeters"/>"#,
    );
    let (count, trace) = run_live_board(&feeder, TWO_PLACEMENT_BOARD);
    assert_eq!(count, 2);
    assert_eq!(
        trace
            .iter()
            .filter(|line| line.as_str() == "M42 P3 S1")
            .count(),
        1,
        "the second part in a 2-part cycle must not advance the tape: {trace:#?}"
    );
}

#[test]
fn live_blinds_feeder_opens_the_cover_once_then_feeds_pockets() {
    let (count, trace) = run_live_board(BLINDS_FEEDER, TWO_PLACEMENT_BOARD);
    assert_eq!(count, 2);
    let cover_start = g1_index(&trace, 0, |words| {
        words.get(&'X') == Some(&-9.5)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&0.0)
    });
    let cover_down = g1_index(&trace, cover_start, |words| {
        words.get(&'X') == Some(&-9.5)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&-2.5)
    });
    let cover_open = g1_index(&trace, cover_down, |words| {
        words.get(&'X') == Some(&-5.5)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&-2.5)
    });
    let first_pick = g1_index(&trace, cover_open, |words| {
        words.get(&'X') == Some(&2.0) && words.get(&'Y') == Some(&3.0)
    });
    let first_contact = g1_index(&trace, first_pick, |words| {
        !words.contains_key(&'X') && !words.contains_key(&'Y') && words.get(&'Z') == Some(&-3.0)
    });
    assert!(first_contact > cover_open);
    assert_eq!(
        trace
            .iter()
            .filter(|line| { matches!(g1_words(line), Some(words) if words.get(&'X') == Some(&-9.5) && words.get(&'Y') == Some(&3.0)) })
            .count(),
        2,
        "OpenOnFirstUse should open the cover only once: {trace:#?}"
    );
}

#[test]
fn live_blinds_push_cover_pushes_once_per_feed() {
    let feeder = BLINDS_FEEDER
        .replace("cover-type=\"BlindsCover\"", "cover-type=\"PushCover\"")
        .replace(
            "cover-actuation=\"OpenOnFirstUse\"",
            "cover-actuation=\"Manual\"",
        );
    let trace = run_live(&feeder);
    let push_start = g1_index(&trace, 0, |words| {
        words.get(&'X') == Some(&-3.0)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&-3.5)
    });
    let push_end = g1_index(&trace, push_start, |words| {
        words.get(&'X') == Some(&3.5)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&-3.5)
    });
    let cover_pick = g1_index(&trace, push_end, |words| {
        words.get(&'X') == Some(&2.0)
            && words.get(&'Y') == Some(&3.0)
            && words.get(&'Z') == Some(&-3.5)
    });
    assert!(cover_pick > push_end);
}

#[test]
fn live_preflight_vision_enabled_drag_and_lever_feeders_require_a_camera() {
    for feeder in [DRAG_FEEDER, LEVER_FEEDER] {
        let feeder = feeder.replace(
            r#"<vision enabled="false"/>"#,
            r#"<vision enabled="true" template-image-name="tmpl.png"><area-of-interest x="0" y="0" width="20" height="20"/></vision>"#,
        );
        let directory = tempfile::tempdir().unwrap();
        let source = fixture(directory.path(), 9, &feeder);
        let output = directory.path().join("out.job.xml");
        let job = load_job(&source).unwrap();
        let error = preflight_live_job(
            &job,
            options(&source, directory.path(), &output),
            None,
            || false,
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("feeder F vision requires a camera device"),
            "unexpected error: {message}"
        );
        assert!(!output.exists());
    }
}
