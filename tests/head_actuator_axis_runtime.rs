use std::{collections::HashMap, fs, path::Path};

use openpnp::{
    controller::{ActuatorQuery, ControllerQuery},
    gcode::GcodeConfiguration,
    geometry::Pose,
    job::{JobPlan, load_job},
    machine::MachineConfiguration,
    motion::{AxisCoordinate, AxisType, AxisUnit, Kinematics},
    runtime::{JobRun, PreviewEvent, PreviewOptions, RunState},
};

fn machine_dir(machine: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    (directory, path)
}

#[test]
fn gcode_configuration_uses_axis_and_nozzle_models_for_pre_move_commands() {
    let machine = r#"<openpnp-machine><machine>
      <drivers>
        <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters"
                supporting-pre-move="true" using-letter-variables="false">
          <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {Rotation:C%.4f}</text></command>
        </driver>
      </drivers>
      <heads><head id="H"><nozzles><nozzle id="N1" name="Nozzle One"/></nozzles></head></heads>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X"
              driver-id="D" letter="X" pre-move-command="M42 P9 S{Coordinate:%.3f}"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driver-id="D" letter="Y"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z"
              driver-id="D" letter="Z"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation"
              driver-id="D" letter="C"/>
      </axes>
    </machine></openpnp-machine>"#;
    let (_dir, path) = machine_dir(machine);
    let gcode = GcodeConfiguration::load(&path).unwrap();
    let coordinate = |id: &str, letter: &str, axis_type: AxisType, value: f64| AxisCoordinate {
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
        coordinate: value,
    };
    let previous = HashMap::from([("x".to_owned(), 11.0)]);
    let moves = gcode
        .preview_absolute_move_with_previous(
            "N1",
            &[
                coordinate("x", "X", AxisType::X, 30.0),
                coordinate("y", "Y", AxisType::Y, 3.0),
            ],
            600.0,
            &previous,
        )
        .unwrap();
    assert_eq!(moves[0].pre_move_commands, ["M42 P9 S11.000"]);

    let duplicate = machine.replace(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driver-id="D" letter="Y"/>"#,
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="Y"
              driver-id="D" letter="Y" pre-move-command="M43"/>"#,
    );
    assert_ne!(duplicate, machine);
    let (_dir, duplicate_path) = machine_dir(&duplicate);
    let error = match GcodeConfiguration::load(&duplicate_path) {
        Err(error) => error,
        Ok(_) => panic!("duplicate pre-move axis ID was accepted"),
    };
    assert!(
        format!("{error:#}").contains("duplicate pre-move command for axis x"),
        "{error:#}"
    );
}

#[test]
fn actuator_query_uses_reference_actuator_models() {
    let machine = r#"<openpnp-machine><machine>
      <heads><head id="H"><actuators>
        <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A2" name="Sensor"
                  driver-id="D" coordinated-before-read="false"/>
      </actuators></head></heads>
      <drivers>
        <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters"
                communications="tcp">
          <tcp ip-address="127.0.0.1" port="23"/>
          <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
          <command type="GET_POSITION_COMMAND"><text>M114</text></command>
          <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?)</text></command>
          <command type="ACTUATOR_READ_COMMAND" head-mountable-id="A2"><text>M105 P0</text></command>
          <command type="ACTUATOR_READ_REGEX" head-mountable-id="A2"><text>vacuum: (?&lt;Value&gt;[\\d.]+)</text></command>
        </driver>
      </drivers>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X"
              driver-id="D" letter="X"/>
      </axes>
    </machine></openpnp-machine>"#;
    let (_dir, path) = machine_dir(machine);
    let query = ActuatorQuery::load(&path, "A2").unwrap();
    assert_eq!(query.driver_id(), "D");
    query.validate_live("D").unwrap();

    let wrong_class = machine.replace(
        "org.openpnp.machine.reference.ReferenceActuator",
        "org.openpnp.machine.reference.ScriptActuator",
    );
    let (_dir, path) = machine_dir(&wrong_class);
    let error = match ActuatorQuery::load(&path, "A2") {
        Err(error) => error,
        Ok(_) => panic!("invalid actuator was accepted"),
    };
    assert!(
        format!("{error:#}").contains("unsupported actuator class"),
        "{error:#}"
    );

    let duplicate = machine.replace(
        "</actuators></head></heads>",
        r#"</actuators></head></heads>
      <actuators><actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A2" name="Other" driver-id="D"/></actuators>"#,
    );
    let (_dir, path) = machine_dir(&duplicate);
    let error = match ActuatorQuery::load(&path, "A2") {
        Err(error) => error,
        Ok(_) => panic!("duplicate actuator ID was accepted"),
    };
    assert!(
        format!("{error:#}").contains("duplicate actuator \"A2\""),
        "{error:#}"
    );

    let controller = ControllerQuery::load(&path, "D");
    assert!(controller.is_ok(), "{:?}", controller.err());
}

#[test]
fn kinematics_use_nozzle_and_axis_models_for_offsets_and_legacy_limits() {
    let machine = r#"<openpnp-machine><machine>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X"
              driver-id="D" letter="X"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driver-id="D" letter="Y"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z"
              driver-id="D" letter="Z"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation"
              driver-id="D" letter="C" version="1.0"
              soft-limit-low-enabled="true" soft-limit-high-enabled="true">
          <soft-limit-low value="-90" units="Millimeters"/>
          <soft-limit-high value="90" units="Millimeters"/>
        </axis>
      </axes>
      <heads><head id="H"><nozzles>
        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"
                rotation-mode="PlacementAngle"
                axis-X-id="x" axis-Y-id="y" axis-Z-id="z" axis-rotation-id="c">
          <head-offsets units="Millimeters" x="1" y="0" z="0" rotation="0"/>
        </nozzle>
      </nozzles></head></heads>
    </machine></openpnp-machine>"#;
    let (_dir, path) = machine_dir(machine);
    let kinematics = Kinematics::load(&path).unwrap();
    let coordinates = kinematics
        .raw_from_nozzle(
            "N1",
            Pose {
                x_mm: 3.0,
                rotation_deg: 45.0,
                ..Pose::default()
            },
        )
        .unwrap();
    let x = coordinates.iter().find(|axis| axis.id == "x").unwrap();
    assert!((x.coordinate - 2.0).abs() < 1e-8);
    let error = kinematics
        .raw_from_nozzle(
            "N1",
            Pose {
                x_mm: 3.0,
                rotation_deg: 100.0,
                ..Pose::default()
            },
        )
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("exceeds soft limits"),
        "{error:#}"
    );
    kinematics.nozzle_pose_from_raw("N1", &coordinates).unwrap();

    let invalid = machine.replace("PlacementAngle", "UnknownRotationMode");
    let (_dir, path) = machine_dir(&invalid);
    let error = Kinematics::load(&path).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("unsupported nozzle rotation mode"),
        "{message}"
    );
    assert!(message.contains("N1"), "{message}");
    assert!(message.contains("UnknownRotationMode"), "{message}");
}

fn sample_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            config.join(file),
        )
        .unwrap();
    }
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        config.join("machine.xml"),
    )
    .unwrap();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let xml = fs::read_to_string(config.join("machine.xml")).unwrap();
    (directory, job, xml)
}

fn head_pump_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let (directory, job, xml) = sample_fixture();
    let xml = xml
        .replace(
            "id=\"H1\"",
            "id=\"H1\" pump-on-wait-milliseconds=\"275\" vacuum-pump-control=\"PartOn\"",
        )
        .replace("<nozzles>", "<pump-actuator-name>Supply</pump-actuator-name><nozzles>")
        .replacen(
            "<actuators>",
            r#"<actuators>
           <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="AP1" name="Supply" value-type="Boolean" driver-id="DRV165852d288e966d4"/>"#,
            1,
        )
        .replace(
            "</driver>",
            r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A1"><text>M42 P0 {True:S255}{False:S0}</text></command>
           <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="AP1"><text>M42 P1 {True:S255}{False:S0}</text></command>
           </driver>"#,
        );
    (directory, job, xml)
}

#[test]
fn runtime_vacuum_uses_head_pump_model_settings() {
    let (directory, job, xml) = head_pump_fixture();
    fs::write(directory.path().join("machine.xml"), &xml).unwrap();
    let mut run = JobRun::preview(
        &job,
        directory.path(),
        600.0,
        PreviewOptions {
            vacuum: true,
            auto_feed: false,
        },
    )
    .unwrap();
    run.start().unwrap();
    let mut saw_pump = false;
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            for event in step.events() {
                if let PreviewEvent::Pump(pump) = event {
                    if pump.on {
                        assert_eq!(pump.commands, ["M42 P1 S255"]);
                        assert_eq!(pump.dwell_ms, 275);
                        saw_pump = true;
                    } else {
                        assert_eq!(pump.commands, ["M42 P1 S0"]);
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    }
    assert!(saw_pump);

    for (input, message) in [
        (
            xml.replace(
                "<pump-actuator-name>Supply</pump-actuator-name>",
                "<pump-actuator-name>Supply</pump-actuator-name><pump-actuator-name>Other</pump-actuator-name>",
            ),
            "ambiguous pump-actuator-name",
        ),
        (
            xml.replace(
                "vacuum-pump-control=\"PartOn\"",
                "vacuum-pump-control=\"TaskDuration\"",
            ),
            "unsupported vacuum-pump-control",
        ),
        (
            xml.replace(
                "pump-on-wait-milliseconds=\"275\"",
                "pump-on-wait-milliseconds=\"-1\"",
            ),
            "invalid pump-on-wait-milliseconds",
        ),
    ] {
        fs::write(directory.path().join("machine.xml"), input).unwrap();
        let error = match JobRun::preview(
            &job,
            directory.path(),
            600.0,
            PreviewOptions {
                vacuum: true,
                auto_feed: false,
            },
        ) {
            Err(error) => error,
            Ok(_) => panic!("invalid pump configuration was accepted"),
        };
        let error = format!("{error:#}");
        assert!(error.contains(message), "{error}");
    }
    fs::write(directory.path().join("machine.xml"), &xml).unwrap();
    MachineConfiguration::load(directory.path()).unwrap();
}
