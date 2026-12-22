#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use openpnp::{
    controller::{ActuatorQuery, ControllerQuery},
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    model::ReferenceActuator,
    routes::{
        FeederActuation,
        actuator_runtime::{java_double_string, thermistor_linearize},
    },
    runtime::{JobRun, LiveJobOptions, PreviewEvent, PreviewOptions, RunState, execute_live_job},
};
use tempfile::TempDir;

struct TestHttpServer {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestHttpServer {
    fn start(expected: usize, respond: impl Fn(&str) -> (u16, String) + Send + 'static) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(6);
            let mut served = 0;
            while served < expected && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).ok();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 1024];
                        loop {
                            let count = stream.read(&mut chunk).unwrap_or(0);
                            if count == 0 {
                                break;
                            }
                            buffer.extend_from_slice(&chunk[..count]);
                            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                        let request = String::from_utf8_lossy(&buffer);
                        let target = request
                            .lines()
                            .next()
                            .unwrap_or("")
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("")
                            .to_owned();
                        recorded.lock().unwrap().push(target.clone());
                        let (status, body) = respond(&target);
                        let reply = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(reply.as_bytes());
                        served += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            requests,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> Vec<String> {
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
        self.requests.lock().unwrap().clone()
    }
}

const ACTUATOR_TEST_MACHINE: &str = r#"<openpnp-machine>
<machine class="org.openpnp.machine.reference.ReferenceMachine">
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
  <heads><head class="org.openpnp.machine.reference.ReferenceHead" id="H">
    <actuators>
      <actuator class="org.openpnp.machine.reference.HttpActuator" id="HTTP" name="HTTP" value-type="Boolean" index="1" coordinated-before-read="false">
        <on-url>@HTTP@/on</on-url>
        <off-url>@HTTP@/off</off-url>
        <param-url>@HTTP@/param?val={Val}</param-url>
        <read-url>@HTTP@/msr</read-url>
        <regex>read:(?&lt;Value&gt;-?\d+)</regex>
      </actuator>
      <actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="TEMP" name="Temp" value-type="Double" driver-id="D" index="0" coordinated-before-read="false" scale="2.5" offset="0.5"/>
      <actuator class="org.openpnp.machine.reference.ScriptActuator" id="SCRIPT" name="Script" value-type="Boolean" index="2"/>
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.NullDriver" id="D" feed-rate-mm-per-minute="0"/></drivers>
</machine>
</openpnp-machine>"#;

#[test]
fn actuator_queries_read_http_and_thermistor_actuators() {
    let server = TestHttpServer::start(1, |_| (200, "read:42".into()));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(
        &path,
        ACTUATOR_TEST_MACHINE.replace("@HTTP@", &format!("http://127.0.0.1:{}", server.port)),
    )
    .unwrap();
    let mut connection = ControllerQuery::load(&path, "D")
        .unwrap()
        .connect(None)
        .unwrap();
    connection.begin_live().unwrap();

    let http = ActuatorQuery::load(&path, "HTTP").unwrap();
    assert_eq!(http.driver_id(), "");
    http.validate_live("D").unwrap();
    let reading = connection.read_actuator(&http).unwrap();
    assert_eq!(reading.value, "42");

    let thermistor = ActuatorQuery::load(&path, "TEMP").unwrap();
    thermistor.validate_live("D").unwrap();
    let model = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="TEMP" name="Temp" value-type="Double" driver-id="D" index="0" scale="2.5" offset="0.5"/>"#,
    )
    .unwrap();
    let expected = java_double_string(thermistor_linearize(&model, 10.0));
    assert_eq!(
        connection.read_actuator(&thermistor).unwrap().value,
        expected
    );
    drop(connection);
    assert_eq!(server.finish(), ["/msr"]);
}

#[test]
fn script_actuator_is_rejected_with_scripting_message() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(
        &path,
        ACTUATOR_TEST_MACHINE.replace("@HTTP@", "http://127.0.0.1:1"),
    )
    .unwrap();
    let error = ActuatorQuery::load(&path, "SCRIPT").err().unwrap();
    let message = format!("{error:#}");
    assert!(message.contains("unsupported actuator class"), "{message}");
    assert!(message.contains("scripting engine"), "{message}");

    let http_port = 1;
    let machine = null_live_machine(
        &format!(
            "{}{}",
            http_actuator("HTTP", "HTTP", 2, http_port, ""),
            r#"<actuator class="org.openpnp.machine.reference.ScriptActuator" id="SCRIPT" name="SCRIPT" value-type="Boolean" index="3"/>"#
        ),
        &auto_feeder("F", "SCRIPT"),
        "",
    );
    let directory = tempfile::tempdir().unwrap();
    let source = write_project(directory.path(), &machine);
    let job = load_job(&source).unwrap();
    let error = JobRun::preview(
        &job,
        directory.path(),
        600.0,
        PreviewOptions {
            vacuum: false,
            auto_feed: true,
        },
    )
    .err()
    .expect("ScriptActuator feeder must fail preview");
    let message = format!("{error:#}");
    assert!(message.contains("scripting engine"), "{message}");
}

const BOARD: &str = r#"<openpnp-board name="live test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

fn write_project(directory: &Path, machine: &str) -> PathBuf {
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

fn run_live_job(directory: &Path, source: &Path) -> anyhow::Result<usize> {
    let output = directory.join("placed.job.xml");
    let plan = load_job(source).unwrap();
    execute_live_job(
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
    )
}

fn http_actuator(id: &str, name: &str, index: i32, port: u16, prefix: &str) -> String {
    format!(
        r#"<actuator class="org.openpnp.machine.reference.HttpActuator" id="{id}" name="{name}" value-type="Boolean" index="{index}" coordinated-before-read="false">
      <on-url>http://127.0.0.1:{port}{prefix}/on</on-url>
      <off-url>http://127.0.0.1:{port}{prefix}/off</off-url>
      <param-url>http://127.0.0.1:{port}{prefix}/param?val={{Val}}</param-url>
      <read-url>http://127.0.0.1:{port}{prefix}/msr</read-url>
      <regex>read:(?&lt;Value&gt;-?\d+)</regex>
    </actuator>"#
    )
}

fn auto_feeder(feeder_id: &str, actuator: &str) -> String {
    format!(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="{feeder_id}" name="Auto" enabled="true" part-id="P" feed-options="Normal" actuator-name="{actuator}" actuator-value="1" post-pick-actuator-name="{actuator}" post-pick-actuator-value="0">
      <location units="Millimeters" x="30" y="35" z="-3" rotation="0"/>
    </feeder>"#
    )
}

fn tube_feeder() -> String {
    r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" enabled="true" part-id="P">
      <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
    </feeder>"#
        .to_owned()
}

fn null_live_machine(actuators: &str, feeder: &str, signalers: &str) -> String {
    format!(
        r#"<openpnp-machine>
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
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V" name="Valve" driver-id="D" value-type="Boolean" index="0"/>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S" name="Sensor" driver-id="D" index="1"/>
      {actuators}
    </actuators>
  </head></heads>
  <drivers><driver class="org.openpnp.machine.reference.driver.NullDriver" id="D" feed-rate-mm-per-minute="0"/></drivers>
  <feeders>{feeder}</feeders>
  <signalers>{signalers}</signalers>
  <nozzle-tips><nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T">
    <method-part-on>Absolute</method-part-on>
    <method-part-off>None</method-part-off>
    <vacuum-level-part-on-low>45</vacuum-level-part-on-low>
    <vacuum-level-part-on-high>60</vacuum-level-part-on-high>
  </nozzle-tip></nozzle-tips>
</machine>
</openpnp-machine>"#
    )
}

#[test]
fn offline_preview_accepts_http_feeder_without_network_requests() {
    let server = TestHttpServer::start(0, |_| (200, "ok".into()));
    let machine = null_live_machine(
        &http_actuator("HTTP", "HTTP", 2, server.port, ""),
        &auto_feeder("F", "HTTP"),
        "",
    );
    let directory = tempfile::tempdir().unwrap();
    let source = write_project(directory.path(), &machine);
    let job = load_job(&source).unwrap();
    let mut run = JobRun::preview(
        &job,
        directory.path(),
        600.0,
        PreviewOptions {
            vacuum: false,
            auto_feed: true,
        },
    )
    .unwrap();
    run.start().unwrap();
    let mut checked = false;
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            for event in step.events() {
                if let PreviewEvent::Feed(FeederActuation::Boolean(action)) = event {
                    assert_eq!(action.actuator_id, "HTTP");
                    assert!(action.driver_id.is_empty());
                    assert!(action.commands.is_empty());
                    checked = true;
                }
            }
            Ok(())
        })
        .unwrap();
    }
    assert!(checked);
    assert_eq!(server.finish(), Vec::<String>::new());
}

#[test]
fn live_http_feeder_executes_http_without_gcode_commands() {
    let server = TestHttpServer::start(2, |_| (200, "ok".into()));
    let machine = null_live_machine(
        &http_actuator("HTTP", "HTTP", 2, server.port, ""),
        &auto_feeder("F", "HTTP"),
        "",
    );
    let directory = tempfile::tempdir().unwrap();
    let source = write_project(directory.path(), &machine);
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 1);
    assert_eq!(server.finish(), ["/on", "/off"]);
}

#[test]
fn live_http_signaler_signals_running_and_finished_states() {
    let server = TestHttpServer::start(2, |_| (200, "ok".into()));
    let signaler = r#"<signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG" name="Signal" actuator-id="HTTP" job-state="FINISHED"/>"#;
    let machine = null_live_machine(
        &http_actuator("HTTP", "HTTP", 2, server.port, "/sig"),
        &tube_feeder(),
        signaler,
    );
    let directory = tempfile::tempdir().unwrap();
    let source = write_project(directory.path(), &machine);
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 1);
    let requests = server.finish();
    assert!(
        requests.contains(&"/sig/off".to_owned()),
        "requests: {requests:?}"
    );
    assert!(
        requests.contains(&"/sig/on".to_owned()),
        "requests: {requests:?}"
    );
}

#[test]
fn live_profile_actuator_expands_to_linked_actuators() {
    let server = TestHttpServer::start(4, |_| (200, "ok".into()));
    let actuators = format!(
        "{}{}{}",
        http_actuator("H1", "H1", 2, server.port, "/h1"),
        http_actuator("H2", "H2", 3, server.port, "/h2"),
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PROF" name="PROF" value-type="Profile" index="4">
      <actuator-profiles actuator1-id="H1" actuator2-id="H2">
        <profiles>
          <profile name="On" default-on="true">
            <value1 class="java.lang.Boolean">true</value1>
            <value2 class="java.lang.Boolean">true</value2>
          </profile>
          <profile name="Off" default-off="true">
            <value1 class="java.lang.Boolean">false</value1>
            <value2 class="java.lang.Boolean">false</value2>
          </profile>
        </profiles>
      </actuator-profiles>
    </actuator>"#
    );
    let machine = null_live_machine(&actuators, &auto_feeder("F", "PROF"), "");
    let directory = tempfile::tempdir().unwrap();
    let source = write_project(directory.path(), &machine);
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 1);
    assert_eq!(server.finish(), ["/h1/on", "/h2/on", "/h1/off", "/h2/off"]);
}

const GCODE_LIVE_MACHINE: &str = r#"<openpnp-machine>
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
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V" name="Valve" driver-id="D" value-type="Boolean" index="0"/>
      <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="S" name="Sensor" driver-id="D" index="1"/>
      @GUARD@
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
    @GUARD_COMMANDS@
  </driver></drivers>
  <feeders>@FEEDER@</feeders>
  <nozzle-tips><nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T">
    <method-part-on>Absolute</method-part-on>
    <method-part-off>None</method-part-off>
    <vacuum-level-part-on-low>45</vacuum-level-part-on-low>
    <vacuum-level-part-on-high>60</vacuum-level-part-on-high>
  </nozzle-tip></nozzle-tips>
</machine>
</openpnp-machine>"#;

fn guard_machine(
    port: u16,
    good_min: f64,
    good_max: f64,
    speed: (f64, f64),
    machine_speed: f64,
) -> String {
    let guard = format!(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="G" name="Guard" driver-id="D" value-type="Double" index="2" coordinated-before-read="false" interlock-actuator="true">
      <interlock-monitor interlock-type="ConfirmInRangeBeforeAxesMove" interlock-axis1-id="x" confirmation-good-min="{good_min}" confirmation-good-max="{good_max}" conditional-speed-min="{}" conditional-speed-max="{}"/>
    </actuator>"#,
        speed.0, speed.1
    );
    let guard_commands = r#"<command type="ACTUATOR_READ_COMMAND" head-mountable-id="G"><text>M105 P2</text></command>
    <command type="ACTUATOR_READ_REGEX" head-mountable-id="G"><text>vacuum: (?&lt;Value&gt;\d+)</text></command>"#;
    GCODE_LIVE_MACHINE
        .replace(
            r#"<machine class="org.openpnp.machine.reference.ReferenceMachine">"#,
            &format!(
                r#"<machine class="org.openpnp.machine.reference.ReferenceMachine" speed="{machine_speed}">"#
            ),
        )
        .replace("@PORT@", &port.to_string())
        .replace("@GUARD@", &guard)
        .replace("@GUARD_COMMANDS@", guard_commands)
        .replace("@FEEDER@", &tube_feeder())
}

fn run_gcode_firmware(listener: TcpListener) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "controller never connected");
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("accept: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut trace = Vec::new();
        let (mut x, mut y, mut z, mut c) = (0.0_f64, 0.0_f64, -2.0_f64, 0.0_f64);
        let mut holding = false;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let line = line.trim().to_owned();
            trace.push(line.clone());
            let response = if line.starts_with("G1 ") || line.starts_with("G0 ") {
                for word in line.split_whitespace().skip(1) {
                    let parse = |prefix: &str| {
                        word.strip_prefix(prefix)
                            .and_then(|value| value.parse::<f64>().ok())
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
                    "G21" | "G90" | "M400" => "ok\n".to_owned(),
                    "M114" => format!("ok\nX:{x} Y:{y} Z:{z} C:{c}\n"),
                    "M105 P2" => "ok\nvacuum: 10\n".to_owned(),
                    "M105 P0" | "M105" => {
                        format!("ok\nvacuum: {}\n", if holding { 50 } else { 10 })
                    }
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
fn live_interlock_blocks_monitored_axis_before_move_and_speed_masks_it() {
    // Out-of-range confirmation fails before the move that changes the
    // monitored X axis reaches the controller.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = run_gcode_firmware(listener);
    let directory = TempDir::new().unwrap();
    let source = write_project(
        directory.path(),
        &guard_machine(port, 1.0, 2.0, (0.4, 0.6), 0.5),
    );
    let error = run_live_job(directory.path(), &source).unwrap_err();
    assert!(
        format!("{error:#}").contains("above good range"),
        "{error:#}"
    );
    let trace = peer.join().unwrap();
    assert!(
        !trace
            .iter()
            .any(|line| line.starts_with("G1 ") && line.contains(" X")),
        "monitored axis move reached controller: {trace:?}"
    );

    // In-range confirmation allows the job to complete and move X.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = run_gcode_firmware(listener);
    let directory = TempDir::new().unwrap();
    let source = write_project(
        directory.path(),
        &guard_machine(port, 9.0, 11.0, (0.4, 0.6), 0.5),
    );
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 1);
    let trace = peer.join().unwrap();
    assert!(
        trace
            .iter()
            .any(|line| line.starts_with("G1 ") && line.contains(" X")),
        "expected X move in {trace:?}"
    );

    // The saved machine speed (0.5) is outside the configured speed range
    // even though the Java default nominal speed (1.0) would be inside it.
    // The out-of-range confirmation must be masked, so the job completes.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = run_gcode_firmware(listener);
    let directory = TempDir::new().unwrap();
    let source = write_project(
        directory.path(),
        &guard_machine(port, 1.0, 2.0, (0.9, 1.1), 0.5),
    );
    assert_eq!(run_live_job(directory.path(), &source).unwrap(), 1);
    let trace = peer.join().unwrap();
    assert!(
        trace
            .iter()
            .any(|line| line.starts_with("G1 ") && line.contains(" X")),
        "expected X move in {trace:?}"
    );
}
