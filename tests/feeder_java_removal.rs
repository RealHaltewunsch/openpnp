//! Compatibility checks for retired Java feeders: the source classes and
//! wizards are gone, but saved XML using their legacy class names still loads
//! and previews or simulates through the Rust models.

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

const REMOVED_FEEDER_JAVA: &[&str] = &[
    "src/main/java/org/openpnp/machine/reference/ReferenceFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/AdvancedLoosePartFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/BlindsFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferenceAutoFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferenceHeapFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferenceLoosePartFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferencePushPullFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferenceStripFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/ReferenceTubeFeeder.java",
    "src/main/java/org/openpnp/machine/reference/feeder/StripTapeHoleDetector.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/AbstractReferenceFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/AdvancedLoosePartFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/BlindsFeederArrayConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/BlindsFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferenceAutoFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferenceFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferenceHeapFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferenceLoosePartFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferencePushPullFeederConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferencePushPullMotionConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/feeder/wizards/ReferenceStripFeederConfigurationWizard.java",
    "src/test/java/BlindsFeederTest.java",
    "src/test/java/org/openpnp/machine/reference/feeder/StripTapeAutoSetupTest.java",
    "src/test/java/org/openpnp/machine/reference/feeder/StripTapeHoleDetectorTest.java",
];

const REMOVED_FEEDER_CLASSES: &[&str] = &[
    "AdvancedLoosePartFeeder",
    "BlindsFeeder",
    "ReferenceAutoFeeder",
    "ReferenceHeapFeeder",
    "ReferenceLoosePartFeeder",
    "ReferencePushPullFeeder",
    "ReferenceStripFeeder",
    "ReferenceTubeFeeder",
    "StripTapeHoleDetector",
    "ReferenceFeeder",
    "AbstractReferenceFeederConfigurationWizard",
    "AdvancedLoosePartFeederConfigurationWizard",
    "BlindsFeederArrayConfigurationWizard",
    "BlindsFeederConfigurationWizard",
    "ReferenceAutoFeederConfigurationWizard",
    "ReferenceFeederConfigurationWizard",
    "ReferenceHeapFeederConfigurationWizard",
    "ReferenceLoosePartFeederConfigurationWizard",
    "ReferencePushPullFeederConfigurationWizard",
    "ReferencePushPullMotionConfigurationWizard",
    "ReferenceStripFeederConfigurationWizard",
];

/// Remove Java comments and string/char literals so resource keys and prose
/// do not look like class references.
fn java_code_without_comments_or_literals(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' {
            match chars.peek().copied() {
                Some('/') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\n' {
                            output.push('\n');
                            break;
                        }
                    }
                }
                Some('*') => {
                    chars.next();
                    let mut previous = ' ';
                    for next in chars.by_ref() {
                        if previous == '*' && next == '/' {
                            break;
                        }
                        if next == '\n' {
                            output.push('\n');
                        }
                        previous = next;
                    }
                }
                _ => output.push(c),
            }
        } else if c == '"' || c == '\'' {
            let quote = c;
            loop {
                match chars.next() {
                    Some('\\') => {
                        chars.next();
                    }
                    Some(next) if next == quote => break,
                    Some('\n') => {
                        output.push('\n');
                        break;
                    }
                    Some(_) => {}
                    None => break,
                }
            }
        } else {
            output.push(c);
        }
    }
    output
}

fn collect_java_files(directory: &Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_java_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "java") {
            files.push(path);
        }
    }
}

#[test]
fn removed_feeder_java_sources_are_gone_and_unreferenced() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in REMOVED_FEEDER_JAVA {
        assert!(
            !root.join(path).exists(),
            "retired feeder Java source still exists: {path}"
        );
    }
    assert!(
        !root
            .join("src/main/java/org/openpnp/machine/reference/feeder")
            .exists(),
        "retired reference feeder Java package still exists"
    );

    let mut files = Vec::new();
    collect_java_files(&root.join("src/main/java"), &mut files);
    collect_java_files(&root.join("src/test/java"), &mut files);
    let mut references = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        let code = java_code_without_comments_or_literals(&source);
        for token in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')) {
            if REMOVED_FEEDER_CLASSES.contains(&token) {
                references.push(format!("{}: {token}", file.display()));
            }
        }
    }
    assert!(
        references.is_empty(),
        "Java source still references removed feeder classes:\n{}",
        references.join("\n")
    );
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
fn retired_feeder_class_names_remain_readable_in_legacy_machine_xml() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source =
        fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
            .unwrap();
    let marker =
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5""#;
    let start = source.find(marker).unwrap();
    let end = source[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let feeders = [
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5" name="Strip" enabled="true" part-id="R0805-1K" vision-enabled="false" standard-eia-481="true">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            <reference-hole-location units="Millimeters" x="25" y="35" z="-10"/>
            <last-hole-location units="Millimeters" x="25" y="25" z="-10"/>
            <part-pitch value="4" units="Millimeters"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F5" name="Auto" enabled="true" part-id="R0805-1K" feed-options="Normal">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F5" name="Tube" enabled="true" part-id="R0805-1K">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="F5" name="Loose" enabled="true" part-id="R0805-1K">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="F5" name="AdvancedLoose" enabled="true" part-id="R0805-1K">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="F5" name="Heap" enabled="true" part-id="R0805-1K">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="F5" name="Blinds" enabled="true" part-id="R0805-1K" first-pocket="1" last-pocket="20" feed-count="0">
            <location units="Millimeters" x="0" y="0" z="-10" rotation="0"/>
            <fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <tape-length value="100" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>
            <pocket-centerline value="0" units="Millimeters"/>
        </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F5" name="PushPull" enabled="true" part-id="R0805-1K" feed-options="Normal">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            <hole-1-location units="Millimeters" x="0" y="0" z="0"/>
            <hole-2-location units="Millimeters" x="0" y="4" z="0"/>
            <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
            <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
            <part-pitch value="2.0" units="Millimeters"/>
            <feed-pitch value="4.0" units="Millimeters"/>
            <precision-wanted value="0.1" units="Millimeters"/>
        </feeder>"#,
    ];
    for feeder in feeders {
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
        let loaded = MachineConfiguration::load(config).unwrap();
        let result = simulate(&job, &loaded).unwrap();
        assert!(result.operations.iter().any(|operation| matches!(
            operation,
            Operation::Pick {
                feeder_id: "F5",
                nominal_pose: Some(_),
                ..
            }
        )));
    }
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
