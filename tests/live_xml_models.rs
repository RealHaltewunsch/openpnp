use std::{fs, path::PathBuf};

use openpnp::{
    feeder::{preview_auto_feeder, preview_drag_feeder},
    model::ReferenceNozzle,
};

fn machine_path(machine: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    (directory, path)
}

#[test]
fn reference_nozzle_rejects_duplicate_vacuum_actuator_names() {
    let vacuum = r#"<nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1">
        <vacuum-actuator-name>Valve</vacuum-actuator-name>
        <vacuum-actuator-name>Other</vacuum-actuator-name>
    </nozzle>"#;
    let error = ReferenceNozzle::from_xml(vacuum).unwrap_err();
    assert!(
        format!("{error:#}").contains("ambiguous vacuum-actuator-name"),
        "{error:#}"
    );

    let sense = r#"<nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1">
        <vacuum-sense-actuator-name>Sensor</vacuum-sense-actuator-name>
        <vacuum-sense-actuator-name>Other</vacuum-sense-actuator-name>
    </nozzle>"#;
    let error = ReferenceNozzle::from_xml(sense).unwrap_err();
    assert!(
        format!("{error:#}").contains("duplicate vacuum-sense-actuator-name"),
        "{error:#}"
    );
}

const AUTO_MACHINE: &str = r#"<openpnp-machine>
  <machine speed="1.0">
    <heads>
      <head id="H1">
        __HEAD_EXTRA__
        <actuators>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" value-type="Boolean" driver-id="D1" index="0"/>
        </actuators>
      </head>
    </heads>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F1" name="Auto" enabled="true" part-id="P" actuator-name="Advance" actuator-value="1" feed-options="Normal">
        <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
      </feeder>
    </feeders>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1" units="Millimeters" using-letter-variables="true" supporting-pre-move="false" max-feed-rate="0" remove-comments="true">
        <command type="MOVE_TO_COMMAND"><text>G1 X{X:X%.4f} F{FeedRate:F%.1f}</text></command>
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>
      </driver>
    </drivers>
  </machine>
</openpnp-machine>"#;

#[test]
fn auto_feeder_preview_rejects_actuators_shared_with_pump_or_vacuum() {
    let pump = AUTO_MACHINE.replace(
        "__HEAD_EXTRA__",
        "<pump-actuator-name>Advance</pump-actuator-name>",
    );
    let (_directory, path) = machine_path(&pump);
    let error = preview_auto_feeder(&path, "F1", 1).unwrap_err();
    assert!(
        format!("{error:#}").contains("assigned to both feeder and pump"),
        "{error:#}"
    );

    let vacuum = AUTO_MACHINE.replace(
        "__HEAD_EXTRA__",
        r#"<nozzles><nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"><vacuum-actuator-name>Advance</vacuum-actuator-name></nozzle></nozzles>"#,
    );
    let (_directory, path) = machine_path(&vacuum);
    let error = preview_auto_feeder(&path, "F1", 1).unwrap_err();
    assert!(
        format!("{error:#}").contains("assigned to both feeder and vacuum valve"),
        "{error:#}"
    );

    let (_directory, path) = machine_path(&AUTO_MACHINE.replace("__HEAD_EXTRA__", ""));
    let preview = preview_auto_feeder(&path, "F1", 1).unwrap();
    assert!(preview.feed.is_some());
}

const DRAG_MACHINE: &str = r#"<openpnp-machine>
  <machine speed="1.0">
    <axes>
      <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AX" name="X" type="X" driver-id="D1" letter="X" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
        <soft-limit-low value="0" units="Millimeters"/>
        <soft-limit-high value="300" units="Millimeters"/>
      </axis>
      <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AY" name="Y" type="Y" driver-id="D1" letter="Y" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
        <soft-limit-low value="-100" units="Millimeters"/>
        <soft-limit-high value="300" units="Millimeters"/>
      </axis>
      <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AZ" name="Z" type="Z" driver-id="D1" letter="Z" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
        <soft-limit-low value="-20" units="Millimeters"/>
        <soft-limit-high value="10" units="Millimeters"/>
      </axis>
    </axes>
    <heads>
      <head id="H1">
        <actuators>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" value-type="Boolean" driver-id="D1" index="0" axisXId="AX" axisYId="AY" axisZId="AZ">
            <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
          </actuator>
        </actuators>
      </head>
    </heads>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F1" enabled="true" part-id="P" actuator-name="Advance">
        <location units="Millimeters" x="30" y="35" z="-11"/>
        <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
        <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
        <part-pitch value="4.0" units="Millimeters"/>
        <feed-speed>1.5</feed-speed>
        <backoff-distance value="1.0" units="Millimeters"/>
        <vision enabled="false" template-image-name="tmpl.png"/>
      </feeder>
    </feeders>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1" units="Millimeters" using-letter-variables="true" supporting-pre-move="false" max-feed-rate="0" remove-comments="true">
        <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {FeedRate:F%.1f}</text></command>
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>
      </driver>
    </drivers>
  </machine>
</openpnp-machine>"#;

#[test]
fn drag_feeder_preview_reads_actuator_axes_and_driver_from_models() {
    let (_directory, path) = machine_path(DRAG_MACHINE);
    let preview = preview_drag_feeder(&path, "F1", 600.0, 1).unwrap();
    assert_eq!(preview.actuator_id, "ADV");
    assert_eq!(preview.steps.len(), 6);
    let openpnp::machine::DragFeedStep::Move { axes, .. } = &preview.steps[0] else {
        panic!("expected start move");
    };
    assert_eq!(
        axes.iter()
            .map(|axis| (axis.axis.as_str(), axis.coordinate))
            .collect::<Vec<_>>(),
        vec![("X", 10.0), ("Y", 20.0)]
    );
}

#[test]
fn feeder_preview_uses_saved_machine_speed_and_axis_soft_limit_presence() {
    let invalid_speed = DRAG_MACHINE.replace(r#"speed="1.0""#, r#"speed="0""#);
    let (_directory, path) = machine_path(&invalid_speed);
    let error = preview_drag_feeder(&path, "F1", 600.0, 1).unwrap_err();
    assert!(format!("{error:#}").contains("machine speed must be finite and positive"));

    let missing_limit =
        DRAG_MACHINE.replace(r#"<soft-limit-low value="0" units="Millimeters"/>"#, "");
    let (_directory, path) = machine_path(&missing_limit);
    let error = preview_drag_feeder(&path, "F1", 600.0, 1).unwrap_err();
    assert!(
        format!("{error:#}")
            .contains("axis AX enables soft-limit-low-enabled without soft-limit-low")
    );
}
