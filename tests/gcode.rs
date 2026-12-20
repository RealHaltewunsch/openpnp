use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::Duration,
};

use openpnp::{
    gcode::{CommandSession, GcodeConfiguration, LineEnding, ResponsePatterns},
    geometry::Pose,
    motion::{AxisCoordinate, AxisType, AxisUnit, Kinematics},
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
    assert!(commands[0].pre_move_commands.is_empty());
}

const PRE_MOVE_MACHINE: &str = r#"<openpnp-machine>
<machine>
  <drivers>
    <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters"
            supporting-pre-move="true" using-letter-variables="false">
      <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {Rotation:C%.4f} {FeedRate:F%.2f}</text></command>
    </driver>
  </drivers>
  <heads><head><nozzles><nozzle id="N1" name="Nozzle"/></nozzles></head></heads>
  <axes>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"><pre-move-command>M42 P9 S{Coordinate:%.3f}</pre-move-command></axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"><pre-move-command>G4 P{Coordinate:%.1f}&#10;M42 P8 S1</pre-move-command></axis>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z"/>
    <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
  </axes>
</machine>
</openpnp-machine>"#;

fn pre_move_configuration(source: &str) -> GcodeConfiguration {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    std::fs::write(&path, source).unwrap();
    GcodeConfiguration::load(&path).unwrap()
}

fn axis(id: &str, letter: &str, axis_type: AxisType, coordinate: f64) -> AxisCoordinate {
    AxisCoordinate {
        id: id.to_owned(),
        name: id.to_owned(),
        driver_id: Some("D".to_owned()),
        letter: Some(letter.to_owned()),
        unit: if matches!(axis_type, AxisType::Rotation) {
            AxisUnit::Degrees
        } else {
            AxisUnit::Millimeters
        },
        axis_type,
        coordinate,
    }
}

#[test]
fn renders_pre_move_commands_in_type_order_with_previous_decimal_precision() {
    let gcode = pre_move_configuration(PRE_MOVE_MACHINE);
    let coordinates = vec![
        axis("y", "Y", AxisType::Y, 3.0),
        axis("x", "X", AxisType::X, 30.0),
        axis("c", "C", AxisType::Rotation, 90.0),
        axis("z", "Z", AxisType::Z, 1.0),
    ];
    let previous = HashMap::from([("x".to_owned(), 11.0), ("y".to_owned(), 2.0)]);
    let moves = gcode
        .preview_absolute_move_with_previous("N1", &coordinates, 600.0, &previous)
        .unwrap();
    assert_eq!(moves.len(), 1);
    assert_eq!(
        moves[0].commands,
        ["G1 X30.0000 Y3.0000 Z1.0000 C90.0000 F600.00"]
    );
    assert_eq!(
        moves[0].pre_move_commands,
        ["M42 P9 S11.000", "G4 P2.0", "M42 P8 S1"]
    );
}

#[test]
fn skips_pre_move_for_axes_within_resolution_and_requires_previous_positions() {
    let gcode = pre_move_configuration(PRE_MOVE_MACHINE);
    let coordinates = vec![
        axis("x", "X", AxisType::X, 30.0),
        axis("y", "Y", AxisType::Y, 3.0),
    ];
    let previous = HashMap::from([("x".to_owned(), 29.99999), ("y".to_owned(), 2.0)]);
    let moves = gcode
        .preview_absolute_move_with_previous("N1", &coordinates, 600.0, &previous)
        .unwrap();
    assert_eq!(moves[0].pre_move_commands, ["G4 P2.0", "M42 P8 S1"]);

    let error = gcode
        .preview_absolute_move_with_previous("N1", &coordinates, 600.0, &HashMap::new())
        .unwrap_err();
    assert!(
        format!("{error:#}")
            .contains("pre-move command for axis x requires its previous coordinate")
    );

    let fallback = gcode
        .preview_absolute_move("N1", &coordinates, 600.0)
        .unwrap();
    assert!(fallback[0].pre_move_commands.is_empty());
}

#[test]
fn rejects_letter_variables_with_pre_move_and_ignores_commands_when_disabled() {
    let coordinates = vec![axis("x", "X", AxisType::X, 30.0)];
    let conflict = pre_move_configuration(&PRE_MOVE_MACHINE.replace(
        r#"using-letter-variables="false""#,
        r#"using-letter-variables="true""#,
    ));
    let previous = HashMap::from([("x".to_owned(), 11.0)]);
    let error = conflict
        .preview_absolute_move_with_previous("N1", &coordinates, 600.0, &previous)
        .unwrap_err();
    assert!(
        format!("{error:#}")
            .contains("cannot enable both using-letter-variables and supporting-pre-move")
    );

    let disabled = pre_move_configuration(&PRE_MOVE_MACHINE.replace(
        r#"supporting-pre-move="true""#,
        r#"supporting-pre-move="false""#,
    ));
    let moves = disabled
        .preview_absolute_move("N1", &coordinates, 600.0)
        .unwrap();
    assert!(moves[0].pre_move_commands.is_empty());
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
