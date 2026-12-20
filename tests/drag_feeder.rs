use std::{fs, path::Path};

use openpnp::{
    job::load_job,
    machine::{DragFeedStep, MachineConfiguration, preview_drag_feeder},
    runtime::{JobRun, PreviewOptions},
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
          __EXTRA_ACTUATORS__
        </actuators>
      </head>
    </heads>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F1" __FEEDER_ATTRS__>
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
        <command type="MOVE_TO_COMMAND"><text>{Acceleration:M204 S%.1f} G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {FeedRate:F%.1f} ; move</text></command>
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>
        __DRIVER_COMMANDS__
      </driver>
    </drivers>
  </machine>
</openpnp-machine>"#;

fn machine_with(extra_actuators: &str, driver_commands: &str) -> String {
    machine_attrs(
        r#"enabled="true" part-id="P" actuator-name="Advance""#,
        extra_actuators,
        driver_commands,
    )
}

fn machine_attrs(feeder_attrs: &str, extra_actuators: &str, driver_commands: &str) -> String {
    MACHINE
        .replace("__FEEDER_ATTRS__", feeder_attrs)
        .replace("__EXTRA_ACTUATORS__", extra_actuators)
        .replace("__DRIVER_COMMANDS__", driver_commands)
}

fn machine() -> String {
    machine_with("", "")
}

fn command_tokens(command: &str) -> Vec<&str> {
    command.split_whitespace().collect()
}

fn preview(machine: &str, feed_number: u64) -> openpnp::machine::DragFeedPreview {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    preview_drag_feeder(&path, "F1", 600.0, feed_number).unwrap()
}

fn move_axes(step: &DragFeedStep) -> Vec<(&str, f64)> {
    let DragFeedStep::Move { axes, .. } = step else {
        panic!("expected a move step, got {step:?}");
    };
    axes.iter()
        .map(|axis| (axis.axis.as_str(), axis.coordinate))
        .collect()
}

#[test]
fn previews_the_java_drag_feed_sequence_with_backoff_and_feed_speed() {
    let preview = preview(&machine(), 1);
    assert_eq!(preview.feeder_id, "F1");
    assert_eq!(preview.actuator_id, "ADV");
    assert!(!preview.skipped);
    assert_eq!(preview.steps.len(), 6);
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        axes,
        commands,
        ..
    } = &preview.steps[0]
    else {
        panic!("expected start move");
    };
    assert_eq!(target, "feed-start-xy");
    assert_eq!(*feed_mm_per_min, 600.0);
    assert_eq!(
        axes.iter()
            .map(|axis| (axis.axis.as_str(), axis.coordinate))
            .collect::<Vec<_>>(),
        vec![("X", 10.0), ("Y", 20.0)]
    );
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X10.0000", "Y20.0000", "F600.0"]
    );
    let DragFeedStep::Actuate {
        on,
        commands,
        value,
        ..
    } = &preview.steps[1]
    else {
        panic!("expected actuator on");
    };
    assert!(*on);
    assert_eq!(*value, None);
    assert_eq!(commands, &["ACT ADV true"]);
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        commands,
        ..
    } = &preview.steps[2]
    else {
        panic!("expected feed-start move");
    };
    assert_eq!(target, "feed-start");
    assert_eq!(*feed_mm_per_min, 600.0);
    assert_eq!(
        move_axes(&preview.steps[2]),
        vec![("X", 10.0), ("Y", 20.0), ("Z", -10.0)]
    );
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X10.0000", "Y20.0000", "Z-10.0000", "F600.0"]
    );
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        commands,
        ..
    } = &preview.steps[3]
    else {
        panic!("expected feed-end move");
    };
    assert_eq!(target, "feed-end");
    assert_eq!(*feed_mm_per_min, 900.0);
    assert_eq!(
        move_axes(&preview.steps[3]),
        vec![("X", 14.0), ("Y", 20.0), ("Z", -10.0)]
    );
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X14.0000", "Y20.0000", "Z-10.0000", "F900.0"]
    );
    let DragFeedStep::Move {
        target,
        feed_mm_per_min,
        commands,
        ..
    } = &preview.steps[4]
    else {
        panic!("expected backoff move");
    };
    assert_eq!(target, "backoff");
    assert_eq!(*feed_mm_per_min, 900.0);
    assert_eq!(
        move_axes(&preview.steps[4]),
        vec![("X", 13.0), ("Y", 20.0), ("Z", -10.0)]
    );
    assert_eq!(
        command_tokens(&commands[0]),
        ["G1", "X13.0000", "Y20.0000", "Z-10.0000", "F900.0"]
    );
    let DragFeedStep::Actuate { on, commands, .. } = &preview.steps[5] else {
        panic!("expected actuator off");
    };
    assert!(!*on);
    assert_eq!(commands, &["ACT ADV false"]);
}

#[test]
fn peel_off_runs_toward_off_before_backoff_and_head_offsets_apply() {
    let machine = machine_attrs(
        r#"enabled="true" part-id="P" actuator-name="Advance" peel-off-actuator-name="Peel""#,
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="PEEL" name="Peel" value-type="Boolean" driver-id="D1" index="1"/>"#,
        "",
    )
    .replace(
        r#"<head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>"#,
        r#"<head-offsets units="Millimeters" x="1" y="2" z="0.5" rotation="0"/>"#,
    );
    let preview = preview(&machine, 1);
    assert_eq!(preview.steps.len(), 8);
    assert_eq!(move_axes(&preview.steps[0]), vec![("X", 9.0), ("Y", 18.0)]);
    assert_eq!(
        move_axes(&preview.steps[2]),
        vec![("X", 9.0), ("Y", 18.0), ("Z", -10.5)]
    );
    assert_eq!(
        move_axes(&preview.steps[3]),
        vec![("X", 13.0), ("Y", 18.0), ("Z", -10.5)]
    );
    let DragFeedStep::Actuate {
        actuator_id,
        on,
        commands,
        ..
    } = &preview.steps[4]
    else {
        panic!("expected peel-off on");
    };
    assert_eq!(actuator_id, "PEEL");
    assert!(*on);
    assert_eq!(commands, &["ACT PEEL true"]);
    let DragFeedStep::Actuate {
        actuator_id,
        on,
        commands,
        ..
    } = &preview.steps[5]
    else {
        panic!("expected peel-off off");
    };
    assert_eq!(actuator_id, "PEEL");
    assert!(!*on);
    assert_eq!(commands, &["ACT PEEL false"]);
    assert_eq!(
        move_axes(&preview.steps[6]),
        vec![("X", 12.0), ("Y", 18.0), ("Z", -10.5)]
    );
    let DragFeedStep::Actuate {
        actuator_id,
        on,
        commands,
        ..
    } = &preview.steps[7]
    else {
        panic!("expected actuator off");
    };
    assert_eq!(actuator_id, "ADV");
    assert!(!*on);
    assert_eq!(commands, &["ACT ADV false"]);
}

#[test]
fn two_mm_part_pitch_skips_every_second_drag() {
    let machine = machine().replace(
        r#"<part-pitch value="4.0" units="Millimeters"/>"#,
        r#"<part-pitch value="2.0" units="Millimeters"/>"#,
    );
    assert!(!preview(&machine, 1).skipped);
    let skipped = preview(&machine, 2);
    assert!(skipped.skipped);
    assert!(skipped.steps.is_empty());
    assert!(!preview(&machine, 3).skipped);
}

#[test]
fn renders_double_actuator_default_on_and_off_values() {
    let machine = machine_with(
        "",
        r#"<command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="*"><text>SET {Id} {DoubleValue:%.1f}</text></command>"#,
    )
    .replace(
        r#"value-type="Boolean" driver-id="D1" index="0" axis-X-id"#,
        r#"value-type="Double" default-off-double="0" default-on-double="2.5" driver-id="D1" index="0" axis-X-id"#,
    );
    let preview = preview(&machine, 1);
    let DragFeedStep::Actuate {
        on,
        value,
        commands,
        ..
    } = &preview.steps[1]
    else {
        panic!("expected actuator on");
    };
    assert!(*on);
    assert_eq!(*value, Some(2.5));
    assert_eq!(commands, &["SET ADV 2.5"]);
    let DragFeedStep::Actuate {
        on,
        value,
        commands,
        ..
    } = &preview.steps[5]
    else {
        panic!("expected actuator off");
    };
    assert!(!*on);
    assert_eq!(*value, Some(0.0));
    assert_eq!(commands, &["SET ADV 0.0"]);
}

#[test]
fn rejects_invalid_drag_feeder_configuration_with_clear_errors() {
    let cases = [
        (
            machine().replace(
                r#"<feed-start-location units="Millimeters" x="10" y="20" z="-10"/>"#,
                "",
            ),
            "requires feed-start-location",
        ),
        (
            machine().replace(
                r#"<feed-end-location units="Millimeters" x="14" y="20" z="-10"/>"#,
                r#"<feed-end-location units="Millimeters" x="NaN" y="20" z="-10"/>"#,
            ),
            "non-finite x",
        ),
        (
            machine().replace(r#" actuator-name="Advance""#, ""),
            "requires actuator-name",
        ),
        (
            machine().replace("<feed-speed>1.5</feed-speed>", "<feed-speed>0</feed-speed>"),
            "feed-speed must be finite and positive",
        ),
        (
            machine().replace(
                r#"<backoff-distance value="1.0" units="Millimeters"/>"#,
                r#"<backoff-distance value="-1.0" units="Millimeters"/>"#,
            ),
            "backoff-distance",
        ),
        (
            machine().replace(r#"enabled="false""#, r#"enabled="true""#),
            "vision is unsupported",
        ),
        (
            machine().replace(
                r#"class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AX""#,
                r#"class="org.openpnp.machine.reference.axis.ReferenceLinearTransformAxis" id="AX""#,
            ),
            "requires a direct ReferenceControllerAxis",
        ),
        (
            machine().replace(
                r#"supporting-pre-move="false""#,
                r#"supporting-pre-move="true""#,
            ),
            "supporting-pre-move",
        ),
        (
            machine().replace(
                r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>"#,
                "",
            ),
            "missing ACTUATE_BOOLEAN_COMMAND",
        ),
        (
            machine().replace(r#"x="14" y="20" z="-10""#, r#"x="400" y="20" z="-10""#),
            "above soft limit",
        ),
        (
            machine()
                .replace(
                    r#"<feed-end-location units="Millimeters" x="14" y="20" z="-10"/>"#,
                    r#"<feed-end-location units="Millimeters" x="10" y="20" z="-10"/>"#,
                ),
            "requires distinct feed start and end",
        ),
        (
            machine_with(
                "",
                r#"<command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="*"><text>SET {Id} {DoubleValue:%.1f}</text></command>"#,
            )
            .replace(
                r#"value-type="Boolean" driver-id="D1" index="0" axis-X-id"#,
                r#"value-type="Double" default-off-double="0" default-on-double="0" driver-id="D1" index="0" axis-X-id"#,
            ),
            "distinct default on/off",
        ),
    ];
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    for (input, message) in cases {
        fs::write(&path, input).unwrap();
        let error = preview_drag_feeder(&path, "F1", 600.0, 1).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

fn simulation_machine() -> String {
    let source = fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let marker =
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5""#;
    let start = source.find(marker).unwrap();
    let end = source[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    let drag = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F5" name="Drag" enabled="true" part-id="R0805-1K" actuator-name="Advance">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
            <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
            <part-pitch value="2.0" units="Millimeters"/>
            <feed-speed>1.0</feed-speed>
            <backoff-distance value="0.0" units="Millimeters"/>
            <vision enabled="false"/>
         </feeder>"#;
    format!("{}{}{}", &source[..start], drag, &source[end..])
}

#[test]
fn simulation_offsets_the_first_of_two_parts_for_two_mm_pitch() {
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
    fs::write(config.join("machine.xml"), simulation_machine()).unwrap();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let config = MachineConfiguration::load(config).unwrap();
    let result = simulate(&job, &config).unwrap();
    let xs: Vec<f64> = result
        .operations
        .iter()
        .filter_map(|operation| match operation {
            Operation::Pick {
                feeder_id: "F5",
                nominal_pose: Some(pose),
                ..
            } => Some(pose.x_mm),
            _ => None,
        })
        .collect();
    assert!(xs.len() >= 4, "expected four F5 picks, got {}", xs.len());
    for (index, x) in xs.iter().enumerate() {
        let expected = if index % 2 == 0 { 28.0 } else { 30.0 };
        assert!(
            (x - expected).abs() < 1e-8,
            "pick {index}: {x} != {expected}"
        );
    }
}

#[test]
fn auto_feed_preview_emits_drag_actuator_move_and_actuation_commands() {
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
    let machine = fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
        .unwrap()
        .replace("ReferenceStripFeeder\"", "ReferenceDragFeeder\"")
        .replace(
            r#"tape-type="WhitePaper""#,
            r#"tape-type="WhitePaper" actuator-name="Advance""#,
        )
        .replace(
            "</feeder>",
            r#"<feed-start-location units="Millimeters" x="5" y="6" z="-10"/>
            <feed-end-location units="Millimeters" x="9" y="6" z="-10"/>
            <feed-speed>1.0</feed-speed>
            </feeder>"#,
        )
        .replace(
            r#"<location units="Millimeters" x="0.0" y="0.0" z="-10.0" rotation="0.0"/>"#,
            r#"<location units="Millimeters" x="30.0" y="35.0" z="-10.0" rotation="0.0"/>"#,
        )
        .replacen(
            "<actuators>",
            r#"<actuators>
            <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" value-type="Boolean" driver-id="DRV165852d288e966d4" index="0" axis-X-id="AXS160eec8a16c57c98" axis-Y-id="AXS160eec8a16d00578" axis-Z-id="AXS160eec8a16d12a0c">
               <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            </actuator>"#,
            1,
        );
    let machine = machine.replacen(
        "</driver>",
        r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>MOCK {Id} {BooleanValue}</text></command>
         </driver>"#,
        1,
    );
    fs::write(config.join("machine.xml"), machine).unwrap();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let mut run = JobRun::preview(
        &job,
        config,
        600.0,
        PreviewOptions {
            vacuum: false,
            auto_feed: true,
        },
    )
    .unwrap();
    run.start().unwrap();
    let mut commands = Vec::new();
    while run.state() == openpnp::runtime::RunState::Running {
        run.step_with_preview(|step| {
            for event in step.events() {
                if let openpnp::runtime::PreviewEvent::Feed(
                    openpnp::routes::FeederActuation::Numeric(action),
                ) = event
                {
                    commands.extend(action.commands.iter().cloned());
                }
            }
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(
        command_tokens(commands.first().unwrap()),
        ["G1", "X5.0000", "Y6.0000", "F600.00"]
    );
    assert_eq!(commands.get(1).map(String::as_str), Some("MOCK ADV true"));
    assert!(commands.iter().any(|command| {
        command_tokens(command) == ["G1", "X9.0000", "Y6.0000", "Z-10.0000", "F600.00"]
    }));
    assert_eq!(commands.last().map(String::as_str), Some("MOCK ADV false"));
}
