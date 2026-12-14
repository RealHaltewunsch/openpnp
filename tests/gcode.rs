use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::Duration,
};

use openpnp::{
    gcode::{CommandSession, GcodeConfiguration, LineEnding, ResponsePatterns},
    geometry::Pose,
    motion::Kinematics,
};

#[test]
fn expands_axis_and_feed_variables_in_the_existing_move_template() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/test/resources/config/SampleJobTest/machine.xml");
    let gcode = GcodeConfiguration::load(&path).unwrap();
    let coordinates = Kinematics::load(path)
        .unwrap()
        .raw_from_nozzle(
            "N1",
            Pose {
                x_mm: 150.0,
                y_mm: 60.0,
                z_mm: -10.0,
                rotation_deg: 25.0,
            },
        )
        .unwrap();
    let commands = gcode
        .preview_absolute_move("N1", &coordinates, 600.0)
        .unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(
        commands[0].commands,
        ["G1 X148.8000 Y60.0000 Z-10.0000 C25.0000 F600.00"]
    );
}

#[test]
fn waits_for_complete_confirmation_and_invalidates_the_session_after_fault() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let firmware = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "M114\r\n");
        reader.get_mut().write_all(b"X:1 Y:2 Z:3\r\no").unwrap();
        reader.get_mut().write_all(b"k\r\n").unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "M400\r\n");
        reader
            .get_mut()
            .write_all(b"error: controller fault\n")
            .unwrap();
    });
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let patterns = ResponsePatterns::new("ok.*", Some("error:.*")).unwrap();
    let mut controller = CommandSession::new(stream, patterns, LineEnding::CrLf);

    assert_eq!(controller.send("M114").unwrap().lines, ["X:1 Y:2 Z:3"]);
    assert!(
        controller
            .send("M400")
            .unwrap_err()
            .to_string()
            .contains("controller fault")
    );
    assert!(
        controller
            .send("M114")
            .unwrap_err()
            .to_string()
            .contains("new connection")
    );
    firmware.join().unwrap();
}
