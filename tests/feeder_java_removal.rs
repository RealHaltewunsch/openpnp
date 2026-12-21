//! Compatibility checks for saved XML that names the removed Java
//! `ReferenceDragFeeder` and `ReferenceLeverFeeder` classes.

use std::{fs, path::Path};

use openpnp::{
    feeder::{DragFeedStep, preview_lever_feeder},
    job::load_job,
    machine::{MachineConfiguration, preview_drag_feeder},
    simulation::{Operation, simulate},
};

const MACHINE: &str = r#"<openpnp-machine>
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
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" value-type="Boolean" driver-id="D1" index="0" axis-X-id="AX" axis-Y-id="AY" axis-Z-id="AZ">
            <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
          </actuator>
        </actuators>
      </head>
    </heads>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="D1" enabled="true" part-id="P" actuator-name="Advance">
        <location units="Millimeters" x="30" y="35" z="0"/>
        <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
        <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
        <part-pitch value="4.0" units="Millimeters"/>
        <feed-speed>1.5</feed-speed>
        <backoff-distance value="1.0" units="Millimeters"/>
        <vision enabled="false"/>
      </feeder>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceLeverFeeder" id="L1" enabled="true" part-id="P" actuator-name="Advance">
        <location units="Millimeters" x="30" y="35" z="0"/>
        <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
        <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
        <part-pitch value="4.0" units="Millimeters"/>
        <feed-speed>1.5</feed-speed>
        <vision enabled="false"/>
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

fn command_tokens(command: &str) -> Vec<&str> {
    command.split_whitespace().collect()
}

#[test]
fn legacy_drag_and_lever_xml_still_load_and_preview() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, MACHINE).unwrap();

    let drag = preview_drag_feeder(&path, "D1", 600.0, 1).unwrap();
    assert_eq!(drag.feeder_id, "D1");
    assert_eq!(drag.actuator_id, "ADV");
    assert!(!drag.skipped);
    assert_eq!(drag.steps.len(), 6);
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        commands,
        ..
    } = &drag.steps[0]
    else {
        panic!("expected drag feed-start-xy move");
    };
    assert_eq!(target, "feed-start-xy");
    assert_eq!(*feed_mm_per_min, 600.0);
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X10.0000", "Y20.0000", "F600.0"]
    );
    assert!(matches!(
        &drag.steps[1],
        DragFeedStep::Actuate { commands, on: true, .. } if commands == &["ACT ADV true"]
    ));

    let lever = preview_lever_feeder(&path, "L1", 600.0, 1).unwrap();
    assert_eq!(lever.feeder_id, "L1");
    assert_eq!(lever.actuator_id, "ADV");
    assert!(!lever.skipped);
    assert_eq!(lever.steps.len(), 5);
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        commands,
        ..
    } = &lever.steps[0]
    else {
        panic!("expected lever feed-start-xy move");
    };
    assert_eq!(target, "feed-start-xy");
    assert_eq!(*feed_mm_per_min, 600.0);
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X10.0000", "Y20.0000", "F600.0"]
    );
    assert!(matches!(
        &lever.steps.last(),
        Some(DragFeedStep::Actuate { commands, on: false, .. }) if commands == &["ACT ADV false"]
    ));
}

#[test]
fn simulation_uses_pick_locations_for_legacy_drag_and_lever_xml() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source =
        fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
            .unwrap();
    let marker =
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5""#;
    let start = source.find(marker).unwrap();
    let end = source[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();

    for (class, extra) in [
        (
            "ReferenceDragFeeder",
            r#"<backoff-distance value="1.0" units="Millimeters"/>"#,
        ),
        ("ReferenceLeverFeeder", ""),
    ] {
        let feeder = format!(
            r#"<feeder class="org.openpnp.machine.reference.feeder.{class}" id="F5" name="{class}" enabled="true" part-id="R0805-1K" actuator-name="Advance">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
            <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
            <part-pitch value="4.0" units="Millimeters"/>
            <feed-speed>1.0</feed-speed>
            {extra}
            <vision enabled="false"/>
        </feeder>"#
        );
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path();
        for file in ["parts.xml", "packages.xml"] {
            fs::copy(
                root.join("src/main/resources/config").join(file),
                config.join(file),
            )
            .unwrap();
        }
        fs::write(
            config.join("machine.xml"),
            format!("{}{}{}", &source[..start], feeder, &source[end..]),
        )
        .unwrap();
        let config = MachineConfiguration::load(config).unwrap();
        let result = simulate(&job, &config).unwrap();
        let poses: Vec<_> = result
            .operations
            .iter()
            .filter_map(|operation| match operation {
                Operation::Pick {
                    feeder_id: "F5",
                    nominal_pose: Some(pose),
                    ..
                } => Some(*pose),
                _ => None,
            })
            .collect();
        assert!(
            poses.len() >= 4,
            "{class}: expected four F5 picks, got {}",
            poses.len()
        );
        for pose in poses {
            assert_eq!(pose.x_mm, 30.0, "{class}");
            assert_eq!(pose.y_mm, 35.0, "{class}");
            assert_eq!(pose.z_mm, -10.0, "{class}");
            assert_eq!(pose.rotation_deg, 0.0, "{class}");
        }
    }
}
