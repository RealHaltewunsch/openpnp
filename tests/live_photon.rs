#![cfg(feature = "controller")]

use std::{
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
    photon::protocol::{Packet, PacketBuilder},
    runtime::{LiveJobOptions, execute_live_job, preflight_live_job},
};

const HARDWARE_ID: &str = "00112233445566778899AABB";
const SLOT_ADDRESS: u8 = 5;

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
    <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?) Z:(?&lt;Z&gt;-?\d+(?:\.\d+)?) C:(?&lt;C&gt;-?\d+(?:\.\d+)?)</text></command>
    <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V"><text>{True:M42 P1 S1}{False:M42 P1 S0}</text></command>
    <command type="ACTUATOR_READ_COMMAND" head-mountable-id="S"><text>M105</text></command>
    <command type="ACTUATOR_READ_REGEX" head-mountable-id="S"><text>vacuum: (?&lt;Value&gt;\d+)</text></command>
    @EXTRA@
  </driver></drivers>
  <feeders>@FEEDER@</feeders>
  @SLOTS@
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

const SLOTS: &str = r#"<properties>
  <entry>
    <string>PhotonFeeder.FeederSlots</string>
    <object class="org.openpnp.machine.photon.PhotonFeederSlots">
      <slots>
        <slot address="5"><location units="Millimeters" x="30" y="35" z="-3" rotation="0"/></slot>
      </slots>
    </object>
  </entry>
</properties>"#;

const PHOTON_FEEDER: &str = r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="F" enabled="true" part-id="P" hardware-id="00112233445566778899AABB" part-pitch="2" move-while-feeding="true">
    <offset units="Millimeters" x="5" y="0" z="0" rotation="90"/>
  </feeder>"#;

const BOARD: &str = r#"<openpnp-board name="photon live test">
    <dimensions units="Millimeters" x="25" y="20"/>
    <placements>
      <placement id="P1" side="Top" part-id="P" type="Place"><location units="Millimeters" x="10" y="10" rotation="90"/></placement>
    </placements>
</openpnp-board>"#;

fn fixture_with_machine(directory: &Path, _port: u16, machine_xml: &str) -> std::path::PathBuf {
    fs::write(directory.join("machine.xml"), machine_xml).unwrap();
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

fn machine_xml(
    port: u16,
    feeder: &str,
    slots: &str,
    extra_driver: &str,
    extra_actuators: &str,
) -> String {
    MACHINE
        .replace("@FEEDER@", feeder)
        .replace("@SLOTS@", slots)
        .replace("@EXTRA@", extra_driver)
        .replace("@PORT@", &port.to_string())
        .replace("</actuators>", &format!("{extra_actuators}</actuators>"))
}

fn fixture(directory: &Path, port: u16) -> std::path::PathBuf {
    let xml = machine_xml(port, PHOTON_FEEDER, SLOTS, "", "");
    fixture_with_machine(directory, port, &xml)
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

fn photon_firmware(listener: TcpListener) -> Vec<String> {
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
        let response = if let Some(hex) = line.strip_prefix("M485 ") {
            let command =
                Packet::decode(hex).unwrap_or_else(|| panic!("invalid Photon packet {hex:?}"));
            let command_id = *command.payload.first().expect("Photon command payload");
            let builder = match command_id {
                0xC0 => PacketBuilder::response(command.from_address, SLOT_ADDRESS).put_ok(),
                0x02 => PacketBuilder::response(command.from_address, SLOT_ADDRESS)
                    .put_ok()
                    .put_uuid(HARDWARE_ID)
                    .unwrap(),
                0x04 => PacketBuilder::response(command.from_address, SLOT_ADDRESS)
                    .put_ok()
                    .put_uint16(0),
                0x06 => PacketBuilder::response(command.from_address, SLOT_ADDRESS).put_ok(),
                other => panic!("unexpected Photon command 0x{other:02X}"),
            };
            let mut response_packet = builder.to_packet();
            response_packet.packet_id = command.packet_id;
            format!("rs485-reply: {}\nok\n", response_packet.to_byte_string())
        } else {
            match line {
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
            }
        };
        stream.get_mut().write_all(response.as_bytes()).unwrap();
    }
}

#[test]
fn live_photon_discovers_slot_feeds_and_places() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let source = fixture(directory.path(), listener.local_addr().unwrap().port());
    let output = directory.path().join("completed.job.xml");
    let peer = thread::spawn(move || photon_firmware(listener));
    let job = load_job(&source).unwrap();
    let count = execute_live_job(&job, options(&source, directory.path(), &output), || false)
        .unwrap_or_else(|error| panic!("live Photon job failed: {error:#}"));
    assert_eq!(count, 1);
    assert_eq!(load_job(&output).unwrap().pending().count(), 0);
    let trace = peer.join().unwrap();

    let packets: Vec<_> = trace
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            line.strip_prefix("M485 ")
                .map(|hex| (index, Packet::decode(hex).expect("valid packet hex")))
        })
        .collect();
    let ids: Vec<u8> = packets
        .iter()
        .map(|(_, packet)| *packet.payload.first().unwrap())
        .collect();
    assert_eq!(ids, [0xC0, 0x02, 0x04, 0x06]);
    assert_eq!(packets[2].1.payload, [0x04, 20]);

    let first_packet = packets[0].0;
    let first_move = trace
        .iter()
        .position(|line| line.starts_with("G1 "))
        .expect("missing initial move");
    assert!(
        first_packet < first_move,
        "Photon discovery must precede motion"
    );
    let feed_packet = packets[2].0;
    let approach = trace[..feed_packet]
        .iter()
        .find(|line| {
            line.starts_with("G1 ") && line.contains("X35.0000") && line.contains("Y35.0000")
        })
        .expect("missing move-to-pick-safe-Z before Photon feed");
    assert!(!approach.contains("Z-3.0000"));
    let contact = trace[feed_packet..]
        .iter()
        .find(|line| line.starts_with("G1 ") && line.contains("Z-3.0000"))
        .expect("missing pick contact after Photon feed");
    assert!(contact.contains("Z-3.0000"));
    let contact_index = trace
        .iter()
        .position(|line| line.starts_with("G1 ") && line.contains("Z-3.0000"))
        .expect("missing pick contact move");
    let pick_vacuum = trace[contact_index..]
        .iter()
        .position(|line| line.as_str() == "M42 P1 S1")
        .map(|offset| contact_index + offset)
        .expect("missing pick vacuum after contact move");
    assert!(pick_vacuum > contact_index);
    assert!(output.metadata().unwrap().len() > 0);
}

#[test]
fn live_photon_preflight_rejects_invalid_configuration() {
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "missing hardware ID",
            machine_xml(
                9,
                &PHOTON_FEEDER.replace(&format!(r#" hardware-id="{HARDWARE_ID}""#), ""),
                SLOTS,
                "",
                "",
            ),
            "requires a hardware ID",
        ),
        (
            "missing offset",
            machine_xml(
                9,
                &PHOTON_FEEDER.replace(
                    r#"<offset units="Millimeters" x="5" y="0" z="0" rotation="90"/>"#,
                    "",
                ),
                SLOTS,
                "",
                "",
            ),
            "has no configured offset",
        ),
        (
            "no configured slot location",
            machine_xml(9, PHOTON_FEEDER, "", "", ""),
            "PhotonFeeder.FeederSlots slot location",
        ),
        (
            "unsafe read template",
            machine_xml(
                9,
                PHOTON_FEEDER,
                SLOTS,
                r#"<command type="ACTUATOR_READ_COMMAND" head-mountable-id="PA"><text>G1 X{Value}</text></command>
                   <command type="ACTUATOR_READ_REGEX" head-mountable-id="PA"><text>rs485-reply: (?&lt;Value&gt;.*)</text></command>"#,
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PA" name="PhotonFeederData" driver-id="D"/>"#,
            ),
            "unsupported live actuator read",
        ),
        (
            "read template ignores Value",
            machine_xml(
                9,
                PHOTON_FEEDER,
                SLOTS,
                r#"<command type="ACTUATOR_READ_COMMAND" head-mountable-id="PA"><text>M485</text></command>
                   <command type="ACTUATOR_READ_REGEX" head-mountable-id="PA"><text>rs485-reply: (?&lt;Value&gt;.*)</text></command>"#,
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PA" name="PhotonFeederData" driver-id="D"/>"#,
            ),
            "needs a Value variable",
        ),
    ];
    for (name, xml, expected) in cases {
        let directory = tempfile::tempdir().unwrap();
        let source = fixture_with_machine(directory.path(), 9, &xml);
        let output = directory.path().join("out.job.xml");
        let job = load_job(&source).unwrap();
        let error = preflight_live_job(
            &job,
            options(&source, directory.path(), &output),
            None,
            || false,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains(expected), "{name}: {error:#}");
        assert!(!output.exists(), "{name}: preflight wrote output");
    }
}

#[test]
fn live_photon_preflight_accepts_configured_actuator_and_feed_options() {
    let directory = tempfile::tempdir().unwrap();
    let feeder = PHOTON_FEEDER.replace(
        r#"move-while-feeding="true""#,
        r#"move-while-feeding="true" feed-options="Disable""#,
    );
    let xml = machine_xml(
        9,
        &feeder,
        SLOTS,
        r#"<command type="ACTUATOR_READ_COMMAND" head-mountable-id="PA"><text>M485 {Value}</text></command>
           <command type="ACTUATOR_READ_REGEX" head-mountable-id="PA"><text>rs485-reply: (?&lt;Value&gt;.*)</text></command>"#,
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PA" name="PhotonFeederData" driver-id="D"/>"#,
    );
    let source = fixture_with_machine(directory.path(), 9, &xml);
    let output = directory.path().join("out.job.xml");
    let job = load_job(&source).unwrap();
    let count = preflight_live_job(
        &job,
        options(&source, directory.path(), &output),
        None,
        || false,
    )
    .unwrap();
    assert_eq!(count, 1);
    assert!(!output.exists());
}
