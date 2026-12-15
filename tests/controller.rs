#![cfg(feature = "controller")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::Command,
    thread,
    time::Duration,
};

use openpnp::controller::{ActuatorQuery, ControllerQuery};

const MACHINE: &str = include_str!("../src/test/resources/config/SampleJobTest/machine.xml");

#[test]
fn queries_a_controller_with_inline_and_delayed_position_reports() {
    for reply in [
        "ok C: X:101.0000 Y:42.0000 Z:0.0000 C:-90.0000\r\n",
        "ok\r\nX:101.0000 Y:42.0000 Z:0.0000 C:-90.0000\r\n",
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let firmware = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut command = String::new();
            reader.read_line(&mut command).unwrap();
            assert_eq!(command, "M114\n");
            reader.get_mut().write_all(reply.as_bytes()).unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("machine.xml");
        let output = dir.path().join("configured.xml");
        fs::write(&source, MACHINE).unwrap();
        let edit = Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("configure-controller")
            .arg(&source)
            .args(["--driver", "DRV165852d288e966d4", "--output"])
            .arg(&output)
            .args(["tcp", "--host", "127.0.0.1", "--port", &port.to_string()])
            .output()
            .unwrap();
        assert!(
            edit.status.success(),
            "{}",
            String::from_utf8_lossy(&edit.stderr)
        );
        assert_eq!(fs::read_to_string(source).unwrap(), MACHINE);
        assert_eq!(
            fs::read_to_string(&output).unwrap(),
            MACHINE.replace(
                "ip-address=\"GcodeServer\" port=\"23\"",
                &format!("ip-address=\"127.0.0.1\" port=\"{port}\"")
            )
        );
        let status = ControllerQuery::load(output, "DRV165852d288e966d4")
            .unwrap()
            .read_position(None)
            .unwrap();
        let values = status
            .axes
            .iter()
            .map(|axis| (axis.letter.as_str(), axis.coordinate))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![("X", 101.0), ("Y", 42.0), ("Z", 0.0), ("C", -90.0)]
        );
        firmware.join().unwrap();
    }
}

#[test]
fn serial_setup_escapes_attributes_adds_defaults_and_refuses_to_replace_files() {
    use openpnp::controller::{ControllerEndpoint, write_controller_configuration};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("machine.xml");
    let output = dir.path().join("configured.xml");
    let original = MACHINE.replace(" port-name=\"\" baud=\"115200\"", "");
    fs::write(&source, &original).unwrap();
    let edit = |path| {
        write_controller_configuration(
            &source,
            path,
            "DRV165852d288e966d4",
            ControllerEndpoint::Serial {
                port: "fixture & 'port'",
                baud: 57600,
            },
        )
    };
    edit(&output).unwrap();
    let expected = original.replace("communications=\"tcp\"", "communications=\"serial\"").replace(
        "<serial line-ending-type=\"LF\"", "<serial port-name=\"fixture &amp; &apos;port&apos;\" baud=\"57600\" line-ending-type=\"LF\"",
    );
    assert_eq!(fs::read_to_string(&output).unwrap(), expected);
    assert!(edit(&output).is_err());
    assert!(edit(&source).is_err());
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(fs::read_to_string(&output).unwrap(), expected);
}

#[test]
fn waits_for_a_late_motion_completion_and_invalidates_the_stream_after_an_error() {
    for (response, success) in [("idle\n", true), ("firmware fault\n", false)] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let firmware = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut command = String::new();
            reader.read_line(&mut command).unwrap();
            assert_eq!(command, "M400\n");
            reader.get_mut().write_all(b"ok\n").unwrap();
            reader
                .get_ref()
                .set_read_timeout(Some(Duration::from_millis(150)))
                .unwrap();
            command.clear();
            let error = reader.read_line(&mut command).unwrap_err();
            assert!(matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ));
            reader.get_mut().write_all(response.as_bytes()).unwrap();
            reader
                .get_ref()
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            if success {
                for x in [101, 102] {
                    reader.read_line(&mut command).unwrap();
                    assert_eq!(command, "M114\n");
                    command.clear();
                    writeln!(
                        reader.get_mut(),
                        "ok X:{x}.0000 Y:42.0000 Z:0.0000 C:-90.0000"
                    )
                    .unwrap();
                }
                reader.read_line(&mut command).unwrap();
                assert_eq!(command, "M400\n");
                command.clear();
                reader.get_mut().write_all(b"idle\nok\n").unwrap();
                reader.read_line(&mut command).unwrap();
                assert_eq!(command, "M105 P0\n");
                reader.get_mut().write_all(b"ok\nvacuum: 27.5\n").unwrap();
            } else {
                assert_eq!(reader.read_line(&mut command).unwrap(), 0);
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let machine = MACHINE.replace(
            "ip-address=\"GcodeServer\" port=\"23\"",
            &format!("ip-address=\"127.0.0.1\" port=\"{port}\""),
        );
        let machine = machine.replace("<command type=\"POSITION_REPORT_REGEX\">", "<command type=\"MOVE_TO_COMPLETE_REGEX\"><text>idle</text></command>\n<command type=\"COMMAND_ERROR_REGEX\"><text>firmware fault</text></command>\n<command type=\"POSITION_REPORT_REGEX\">");
        let actuator_commands = r#"<command type="ACTUATOR_READ_COMMAND" head-mountable-id="A1"><text>M105 {Index:P%d}</text></command>
<command type="ACTUATOR_READ_REGEX" head-mountable-id="A1"><text>vacuum: (?&lt;Value&gt;[\d.]+)</text></command>"#;
        fs::write(
            &path,
            machine.replace(
                "<command type=\"GET_POSITION_COMMAND\">",
                &format!("{actuator_commands}\n<command type=\"GET_POSITION_COMMAND\">"),
            ),
        )
        .unwrap();
        let actuator = ActuatorQuery::load(&path, "A1").unwrap();
        let mut connection = ControllerQuery::load(&path, "DRV165852d288e966d4")
            .unwrap()
            .connect(None)
            .unwrap();
        let result = connection.wait_for_motion_completion();
        if success {
            result.unwrap();
            for x in [101.0, 102.0] {
                assert_eq!(connection.read_position().unwrap().axes[0].coordinate, x);
            }
            let reading = connection.read_actuator(&actuator).unwrap();
            assert_eq!(reading.actuator_id, "A1");
            assert_eq!(reading.value, "27.5");
        } else {
            assert!(format!("{:#}", result.unwrap_err()).contains("firmware fault"));
            assert!(
                format!("{:#}", connection.read_position().unwrap_err()).contains("new connection")
            );
        }
        drop(connection);
        firmware.join().unwrap();
    }
}
