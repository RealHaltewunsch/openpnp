#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use openpnp::{controller::ControllerQuery, gcode::DriverMove, routes::BooleanActuation};

const MACHINE: &str = include_str!("../src/test/resources/config/SampleJobTest/machine.xml");
const DRIVER: &str = "DRV165852d288e966d4";

fn query(port: u16, machine: &str) -> ControllerQuery {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machine.xml");
    let xml = machine.replace(
        "ip-address=\"GcodeServer\" port=\"23\"",
        &format!("ip-address=\"127.0.0.1\" port=\"{port}\""),
    );
    let xml = xml.replace(
        "<command type=\"POSITION_REPORT_REGEX\">",
        r#"<command type="COMMAND_ERROR_REGEX"><text>error:.*</text></command>
<command type="MOVE_TO_COMPLETE_REGEX"><text>idle</text></command>
<command type="POSITION_REPORT_REGEX">"#,
    );
    fs::write(&path, xml).unwrap();
    ControllerQuery::load(path, DRIVER).unwrap()
}

fn command(firmware: &mut BufReader<TcpStream>, expected: &str) {
    let mut line = String::new();
    firmware.read_line(&mut line).unwrap();
    assert_eq!(line, format!("{expected}\n"));
}

fn acknowledge(firmware: &mut BufReader<TcpStream>, expected: &str, response: &str) {
    command(firmware, expected);
    firmware.get_mut().write_all(response.as_bytes()).unwrap();
}

fn start_firmware(listener: TcpListener) -> BufReader<TcpStream> {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut firmware = BufReader::new(stream);
    acknowledge(&mut firmware, "G21", "ok\n");
    acknowledge(&mut firmware, "G90", "ok\n");
    acknowledge(&mut firmware, "M400", "ok\nidle\n");
    acknowledge(
        &mut firmware,
        "M114",
        "ok X:1.0000 Y:2.0000 Z:0.0000 C:0.0000\n",
    );
    firmware
}

fn boolean(on: bool, dwell_ms: u32) -> BooleanActuation {
    BooleanActuation {
        driver_id: DRIVER.to_owned(),
        actuator_id: "A1".to_owned(),
        on,
        commands: vec![format!("M42 P3 S{}", u8::from(on))],
        dwell_ms,
    }
}

fn movement() -> DriverMove {
    DriverMove {
        driver_id: DRIVER.to_owned(),
        commands: vec!["G1 Z3.0 F200 ; checked retract".to_owned()],
        pre_move_commands: Vec::new(),
    }
}

#[test]
fn live_motion_waits_for_idle_before_dispatching_confirmed_output() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let mut firmware = start_firmware(listener);
        acknowledge(&mut firmware, "G1 Z3.0 F200", "ok\n");
        acknowledge(&mut firmware, "M400", "ok\n");
        firmware
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let error = firmware.read_line(&mut String::new()).unwrap_err();
        assert!(matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ));
        firmware.get_mut().write_all(b"idle\n").unwrap();
        firmware
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        acknowledge(&mut firmware, "M42 P3 S1", "ok\n");
        let acknowledged = Instant::now();
        acknowledge(&mut firmware, "M42 P3 S0", "ok\n");
        assert!(acknowledged.elapsed() >= Duration::from_millis(40));
    });
    let query = query(port, MACHINE);
    query.validate_live_start().unwrap();
    let mut live = query.connect(None).unwrap();
    assert_eq!(live.begin_live().unwrap().axes.len(), 4);
    live.execute_move(&movement()).unwrap();
    live.execute_boolean(&boolean(true, 60)).unwrap();
    live.execute_boolean(&boolean(false, 0)).unwrap();
    peer.join().unwrap();
}

#[test]
fn live_move_sends_pre_move_commands_before_the_main_move() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let mut firmware = start_firmware(listener);
        acknowledge(&mut firmware, "M42 P9 S1", "ok\n");
        acknowledge(&mut firmware, "M42 P9 S0", "ok\n");
        acknowledge(&mut firmware, "G1 Z3.0 F200", "ok\n");
        acknowledge(&mut firmware, "M400", "ok\nidle\n");
    });
    let mut live = query(port, MACHINE).connect(None).unwrap();
    live.begin_live().unwrap();
    let movement = DriverMove {
        driver_id: DRIVER.to_owned(),
        commands: vec!["G1 Z3.0 F200".to_owned()],
        pre_move_commands: vec!["M42 P9 S1".to_owned(), "M42 P9 S0".to_owned()],
    };
    live.execute_move(&movement).unwrap();
    drop(live);
    peer.join().unwrap();
}

#[test]
fn live_firmware_fault_prevents_subsequent_moves_and_outputs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let mut firmware = start_firmware(listener);
        acknowledge(&mut firmware, "G1 Z3.0 F200", "ok\n");
        acknowledge(&mut firmware, "M400", "ok\nError: stalled\n");
        assert_eq!(firmware.read_line(&mut String::new()).unwrap(), 0);
    });
    let mut live = query(port, MACHINE).connect(None).unwrap();
    live.begin_live().unwrap();
    let error = live.execute_move(&movement()).unwrap_err();
    assert!(format!("{error:#}").contains("Error: stalled"));
    assert!(live.execute_boolean(&boolean(true, 0)).is_err());
    assert!(live.execute_move(&movement()).is_err());
    drop(live);
    peer.join().unwrap();
}

#[test]
fn live_configuration_and_driver_mismatch_are_rejected() {
    for (from, to) in [("G90 ;", "G91 ;"), ("M114 ;", "G28 ;"), ("M400 ;", "G28 ;")] {
        let machine = MACHINE.replace(from, to);
        assert!(query(1, &machine).validate_live_start().is_err());
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = thread::spawn(move || {
        let mut firmware = start_firmware(listener);
        assert_eq!(firmware.read_line(&mut String::new()).unwrap(), 0);
    });
    let mut live = query(port, MACHINE).connect(None).unwrap();
    live.begin_live().unwrap();
    let mut movement = movement();
    movement.driver_id = "other".to_owned();
    let error = live.execute_move(&movement).unwrap_err();
    assert!(format!("{error:#}").contains("move belongs to driver other"));
    drop(live);
    peer.join().unwrap();
}

#[test]
fn setup_home_verifies_raw_xyz_and_preserves_unrelated_rotation() {
    let machine = MACHINE.replace(
        "<command type=\"HOME_COMMAND\">",
        "<command type=\"HOME_COMMAND\">\n<text><![CDATA[{Acceleration:M204 S%.2f ; Initialize acceleration}]]></text>",
    );
    for (reported_z, valid) in [("0.0000", true), ("0.1000", false)] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut firmware = BufReader::new(stream);
            acknowledge(&mut firmware, "G21", "ok\n");
            acknowledge(&mut firmware, "G90", "ok\n");
            acknowledge(&mut firmware, "M400", "ok\nidle\n");
            acknowledge(&mut firmware, "G28", "ok\n");
            acknowledge(&mut firmware, "M400", "ok\nidle\n");
            acknowledge(
                &mut firmware,
                "M114",
                &format!("ok X:1.0000 Y:0.0000 Z:{reported_z} C:720.0000\n"),
            );
            if valid {
                acknowledge(&mut firmware, "G1 X2 Y3 F200", "ok\n");
                acknowledge(&mut firmware, "M400", "ok\nidle\n");
            } else {
                assert_eq!(firmware.read_line(&mut String::new()).unwrap(), 0);
            }
        });
        let query = query(port, &machine);
        query.validate_home_for_setup().unwrap();
        let mut controller = query.connect(None).unwrap();
        let home = controller.home_for_setup();
        let xy = DriverMove {
            driver_id: DRIVER.to_owned(),
            commands: vec!["G1 X2 Y3 F200".to_owned()],
            pre_move_commands: Vec::new(),
        };
        if valid {
            assert_eq!(home.unwrap().axes[3].coordinate, 720.0);
            controller.execute_move(&xy).unwrap();
        } else {
            assert!(format!("{:#}", home.unwrap_err()).contains("post-home raw Z"));
            assert!(controller.execute_move(&xy).is_err());
        }
        drop(controller);
        peer.join().unwrap();
    }
}

#[test]
fn live_rebase_requires_equivalent_reported_rotation_and_sends_only_g92() {
    use openpnp::motion::{AxisCoordinate, AxisType, AxisUnit};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, MACHINE).unwrap();
    let gcode = openpnp::gcode::GcodeConfiguration::load(&path).unwrap();

    for (reported, valid) in [(720, true), (719, false)] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = thread::spawn(move || {
            let mut firmware = start_firmware(listener);
            acknowledge(&mut firmware, "M400", "ok\nidle\n");
            acknowledge(
                &mut firmware,
                "M114",
                &format!("ok X:1.0000 Y:2.0000 Z:0.0000 C:{reported}.0000\n"),
            );
            if valid {
                acknowledge(&mut firmware, "G92 C0.0000", "ok\n");
                acknowledge(&mut firmware, "M400", "ok\nidle\n");
            } else {
                assert_eq!(firmware.read_line(&mut String::new()).unwrap(), 0);
            }
        });
        let mut controller = query(port, MACHINE).connect(None).unwrap();
        let report = controller.begin_live().unwrap();
        let axes = [AxisCoordinate {
            id: report.axes[3].axis_id.clone(),
            name: "rotation".to_owned(),
            driver_id: Some(DRIVER.to_owned()),
            letter: Some("C".to_owned()),
            unit: AxisUnit::Degrees,
            axis_type: AxisType::Rotation,
            coordinate: 0.0,
        }];
        let movement = gcode.preview_rotation_rebase(DRIVER, &axes).unwrap();
        assert_eq!(
            movement.commands[0]
                .split(';')
                .next()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["G92", "C0.0000"],
        );
        let movement = DriverMove {
            driver_id: DRIVER.to_owned(),
            commands: vec!["G92 C0.0000".to_owned()],
            pre_move_commands: Vec::new(),
        };
        assert_eq!(controller.rebase_rotation(&movement, &axes).is_ok(), valid);
        drop(controller);
        peer.join().unwrap();
    }
}

#[test]
fn live_xy_rebase_checks_exposure_and_preserves_z_and_rotation() {
    use openpnp::{
        gcode::GcodeConfiguration,
        motion::{AxisCoordinate, AxisType, AxisUnit},
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, MACHINE).unwrap();
    let gcode = GcodeConfiguration::load(&path).unwrap();

    for (fresh_x, final_z, valid) in [(1.0, 0.0, true), (1.1, 0.0, false), (1.0, 0.1, false)] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = thread::spawn(move || {
            let mut firmware = start_firmware(listener);
            acknowledge(&mut firmware, "M400", "ok\nidle\n");
            acknowledge(
                &mut firmware,
                "M114",
                &format!("ok X:{fresh_x:.4} Y:2.0000 Z:0.0000 C:0.0000\n"),
            );
            if fresh_x == 1.0 {
                acknowledge(&mut firmware, "G92 X1.2500 Y1.5000", "ok\n");
                acknowledge(&mut firmware, "M400", "ok\nidle\n");
                acknowledge(
                    &mut firmware,
                    "M114",
                    &format!("ok X:1.2500 Y:1.5000 Z:{final_z:.4} C:0.0000\n"),
                );
            }
            assert_eq!(firmware.read_line(&mut String::new()).unwrap(), 0);
        });
        let mut controller = query(port, MACHINE).connect(None).unwrap();
        let before = controller.begin_live().unwrap();
        let axes = before.axes[..2]
            .iter()
            .zip([(AxisType::X, 1.25), (AxisType::Y, 1.5)])
            .map(|(reported, (axis_type, coordinate))| AxisCoordinate {
                id: reported.axis_id.clone(),
                name: reported.letter.clone(),
                driver_id: Some(DRIVER.to_owned()),
                letter: Some(reported.letter.clone()),
                unit: AxisUnit::Millimeters,
                axis_type,
                coordinate,
            })
            .collect::<Vec<_>>();
        let mut command = gcode.preview_xy_rebase(DRIVER, &axes).unwrap();
        let code = command.commands[0]
            .split(';')
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        assert_eq!(code, ["G92", "X1.2500", "Y1.5000"]);
        command.commands[0] = code.join(" ");
        assert_eq!(
            controller.rebase_xy(&command, &axes, &before).is_ok(),
            valid
        );
        if !valid {
            assert!(controller.read_position().is_err());
        }
        drop(controller);
        peer.join().unwrap();
    }
}
