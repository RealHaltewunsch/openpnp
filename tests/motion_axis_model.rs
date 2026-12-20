use std::fs;

use openpnp::{geometry::Pose, motion::Kinematics};

fn load_machine(machine: &str) -> (tempfile::TempDir, Kinematics) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    let kinematics = Kinematics::load(&path).unwrap();
    (directory, kinematics)
}

#[test]
fn kinematics_use_reference_axis_model_legacy_names_and_units() {
    let machine = r#"<openpnp-machine><machine>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X"
              driverId="D" letter="X" softLimitLowEnabled="true" softLimitHighEnabled="true">
          <softLimitLow value="-1" units="Inches"/>
          <softLimitHigh value="1" units="Inches"/>
        </axis>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driverId="D" letter="Y"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z"
              driverId="D" letter="Z"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation"
              driverId="D" letter="C"/>
      </axes>
      <heads><head><nozzles>
        <nozzle id="N1" axis-X-id="x" axis-Y-id="y" axis-Z-id="z" axis-rotation-id="c"/>
      </nozzles></head></heads>
    </machine></openpnp-machine>"#;
    let (_directory, kinematics) = load_machine(machine);
    let coordinates = kinematics
        .raw_from_nozzle(
            "N1",
            Pose {
                x_mm: 25.4,
                ..Pose::default()
            },
        )
        .unwrap();
    let x = coordinates
        .iter()
        .find(|axis| axis.letter.as_deref() == Some("X"))
        .unwrap();
    assert!((x.coordinate - 25.4).abs() < 1e-8);
    let error = kinematics
        .raw_from_nozzle(
            "N1",
            Pose {
                x_mm: 26.0,
                ..Pose::default()
            },
        )
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("exceeds soft limits"),
        "{error:#}"
    );
}

#[test]
fn kinematics_use_model_transform_offsets_and_virtual_home_units() {
    let machine = r#"<openpnp-machine><machine>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="raw" type="X"
              driver-id="D" letter="X"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceLinearTransformAxis" id="lin" type="X"
              input-axis-X-id="raw" factor-x="1">
          <offset value="1" units="Inches"/>
        </axis>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driver-id="D" letter="Y"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceVirtualAxis" id="virt" type="Z">
          <home-coordinate value="0.5" units="Inches"/>
        </axis>
        <axis class="org.openpnp.machine.reference.axis.ReferenceVirtualAxis" id="vrot" type="Rotation"/>
      </axes>
      <heads><head><nozzles>
        <nozzle id="N1" axis-X-id="lin" axis-Y-id="y" axis-Z-id="virt" axis-rotation-id="vrot"/>
      </nozzles></head></heads>
    </machine></openpnp-machine>"#;
    let (_directory, kinematics) = load_machine(machine);
    let coordinates = kinematics
        .raw_from_nozzle(
            "N1",
            Pose {
                z_mm: 12.7,
                ..Pose::default()
            },
        )
        .unwrap();
    let x = coordinates.iter().find(|axis| axis.id == "raw").unwrap();
    assert!((x.coordinate + 25.4).abs() < 1e-8);
    let z = coordinates.iter().find(|axis| axis.id == "virt").unwrap();
    assert!((z.coordinate - 12.7).abs() < 1e-8);
    assert!((kinematics.traverse_z("N1", 0.0).unwrap() - 12.7).abs() < 1e-8);
}

#[cfg(feature = "controller")]
#[test]
fn controller_query_loads_camel_case_axis_model_bindings() {
    use openpnp::controller::ControllerQuery;

    let machine = r#"<openpnp-machine><machine>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X"
              driverId="D" letter="X"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y"
              driverId="D" letter="Y"/>
      </axes>
      <drivers>
        <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
                communications="tcp" timeout-milliseconds="5000" units="Millimeters"
                using-letter-variables="true">
          <tcp ip-address="127.0.0.1" port="23"/>
          <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
          <command type="GET_POSITION_COMMAND"><text>M114</text></command>
          <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?)</text></command>
        </driver>
      </drivers>
    </machine></openpnp-machine>"#;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    ControllerQuery::load(&path, "D").unwrap();

    let missing_letter = machine.replace("letter=\"Y\"", "");
    fs::write(&path, missing_letter).unwrap();
    let error = ControllerQuery::load(&path, "D")
        .err()
        .expect("axis without a letter was accepted");
    assert!(
        format!("{error:#}").contains("missing letter attribute"),
        "{error:#}"
    );
}
