use std::{collections::HashMap, fs};

use openpnp::{
    gcode::GcodeConfiguration,
    motion::{AxisCoordinate, AxisType, AxisUnit},
};

fn load(machine: &str) -> GcodeConfiguration {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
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
fn gcode_configuration_derives_units_flags_feed_rate_and_commands_from_model() {
    let machine = r#"<openpnp-machine>
      <machine>
        <drivers>
          <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
                  units="Inches" usingLetterVariables="false" supportingPreMove="true"
                  maxFeedRate="1200" removeComments="true" future-field="kept-readable">
            <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {FeedRate:F%.1f} ; comment</text></command>
          </driver>
        </drivers>
        <heads><head><nozzles><nozzle id="N1" name="Nozzle"/></nozzles></head></heads>
        <axes>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x"
                type="X" driver-id="D" letter="X">
            <pre-move-command>M42 S{Coordinate:%.2f}</pre-move-command>
          </axis>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y"
                type="Y" driver-id="D" letter="Y"/>
        </axes>
      </machine>
    </openpnp-machine>"#;
    let gcode = load(machine);
    let coordinates = vec![
        axis("x", "X", AxisType::X, 25.4),
        axis("y", "Y", AxisType::Y, 50.8),
    ];
    let previous = HashMap::from([("x".to_owned(), 1.0)]);
    let moves = gcode
        .preview_absolute_move_with_previous("N1", &coordinates, 600.0, &previous)
        .unwrap();
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].commands, ["G1 X1.0000 Y2.0000 F23.6"]);
    assert_eq!(moves[0].pre_move_commands, ["M42 S0.04"]);
}

#[test]
fn omitted_max_feed_rate_keeps_legacy_unlimited_behavior() {
    let machine = r#"<openpnp-machine>
      <machine>
        <drivers>
          <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
                  units="Millimeters" using-letter-variables="false" supporting-pre-move="false">
            <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {FeedRate:F%.2f}</text></command>
          </driver>
        </drivers>
        <heads><head><nozzles><nozzle id="N1"/></nozzles></head></heads>
        <axes>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x"
                type="X" driver-id="D" letter="X"/>
        </axes>
      </machine>
    </openpnp-machine>"#;
    let gcode = load(machine);
    let moves = gcode
        .preview_absolute_move("N1", &[axis("x", "X", AxisType::X, 10.0)], 5000.0)
        .unwrap();
    assert_eq!(moves[0].commands, ["G1 X10.0000 F5000.00"]);
}

#[test]
fn model_errors_are_reported_for_invalid_driver_settings() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    let invalid = r#"<openpnp-machine>
      <machine>
        <drivers>
          <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
                  units="Parsecs"/>
        </drivers>
      </machine>
    </openpnp-machine>"#;
    fs::write(&path, invalid).unwrap();
    let error = GcodeConfiguration::load(&path).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("reading G-code driver D"), "{message}");
    assert!(message.contains("invalid units"), "{message}");
}
