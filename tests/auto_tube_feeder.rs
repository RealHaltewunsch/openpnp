use std::{fs, path::Path};

use openpnp::{
    feeder::{
        AutoFeeder, FeedOptions, FeederRetries, TubeFeeder, preview_auto_feeder,
        preview_tube_feeder,
    },
    job::load_job,
    machine::MachineConfiguration,
    routes::FeederActuation,
    simulation::{Operation, simulate},
};

const MACHINE: &str = r#"<openpnp-machine>
  <machine speed="1.0">
    <heads>
      <head id="H1">
        <actuators>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Advance" value-type="Boolean" driver-id="D1" index="0"/>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="RST" name="Reset" value-type="Boolean" driver-id="D1" index="1"/>
        </actuators>
      </head>
    </heads>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F1" name="Auto" enabled="true" part-id="P" actuator-name="Advance" actuator-value="1" post-pick-actuator-name="Reset" post-pick-actuator-value="0" move-before-feed="true" recycle-support="true" feed-options="Normal">
        <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
      </feeder>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="T1" name="Tube" enabled="true" part-id="P">
        <location units="Millimeters" x="12" y="13" z="-4" rotation="45"/>
      </feeder>
    </feeders>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1" units="Millimeters" using-letter-variables="true" supporting-pre-move="false" max-feed-rate="0" remove-comments="true">
        <command type="MOVE_TO_COMMAND"><text>G1 X{X:X%.4f} F{FeedRate:F%.1f}</text></command>
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>
        <command type="ACTUATE_DOUBLE_COMMAND" head-mountable-id="*"><text>SET {Id} {DoubleValue:%.1f}</text></command>
      </driver>
    </drivers>
  </machine>
</openpnp-machine>"#;

fn machine_path(machine: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, machine).unwrap();
    (directory, path)
}

#[test]
fn parses_auto_feeder_fields_and_migrates_legacy_retry_settings() {
    let feeder = AutoFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder"
            id="F1" version="1.0" retry-count="7" feed-options="SkipNext"
            actuator-name=" Advance " actuator-value="2.5" actuator-type="Double"
            post-pick-actuator-name="Reset" post-pick-actuator-value="0"
            post-pick-actuator-type="Boolean" move-before-feed="true"
            recycle-support="true">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="15"/>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(feeder.actuator_name.as_deref(), Some("Advance"));
    assert_eq!(feeder.actuator_value, 2.5);
    assert_eq!(feeder.legacy_actuator_type.as_deref(), Some("Double"));
    assert_eq!(feeder.post_pick_actuator_name.as_deref(), Some("Reset"));
    assert_eq!(feeder.post_pick_actuator_value, 0.0);
    assert_eq!(
        feeder.legacy_post_pick_actuator_type.as_deref(),
        Some("Boolean")
    );
    assert!(feeder.move_before_feed);
    assert!(feeder.recycle_support);
    assert_eq!(feeder.feed_options, FeedOptions::SkipNext);
    assert_eq!(
        feeder.retries,
        FeederRetries {
            version: 1.1,
            feed_retry_count: 7,
            pick_retry_count: 0,
        }
    );
    let location = feeder.location.unwrap();
    assert_eq!(location.x_mm, 30.0);
    assert_eq!(location.y_mm, 35.0);
    assert_eq!(location.z_mm, -10.0);
    assert_eq!(location.rotation_deg, 15.0);
    assert!(feeder.supports_feed_options());
}

#[test]
fn auto_feeder_retry_defaults_follow_java_version_handling() {
    let modern = AutoFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F1"/>"#,
    )
    .unwrap();
    assert_eq!(modern.retries.feed_retry_count, 3);
    assert_eq!(modern.retries.pick_retry_count, 0);
    assert_eq!(modern.retries.version, 1.1);
    assert_eq!(modern.feed_options, FeedOptions::Normal);
    assert_eq!(modern.actuator_name, None);
    assert_eq!(modern.location, None);
    assert!(!modern.move_before_feed);
    assert!(!modern.recycle_support);

    let current = AutoFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder"
            id="F1" version="1.1" feed-retry-count="5" pick-retry-count="2"/>"#,
    )
    .unwrap();
    assert_eq!(current.retries.feed_retry_count, 5);
    assert_eq!(current.retries.pick_retry_count, 2);
    assert_eq!(current.retries.version, 1.1);

    let defaults = AutoFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder"
            id="F1" version="1.1"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.retries.feed_retry_count, 3);
    assert_eq!(defaults.retries.pick_retry_count, 3);
}

#[test]
fn auto_feeder_feed_options_skip_and_recycle_follow_java() {
    let parse = |options| {
        AutoFeeder::from_xml(&format!(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder"
                id="F1" feed-options="{options}" recycle-support="true"/>"#
        ))
        .unwrap()
    };
    let normal = parse("Normal");
    assert!(!normal.feed_is_skipped(1));
    assert!(!normal.feed_is_skipped(2));
    assert!(normal.can_take_back_part());

    let skip = parse("SkipNext");
    assert!(skip.feed_is_skipped(1));
    assert!(!skip.feed_is_skipped(2));
    assert!(!skip.can_take_back_part());

    let disabled = parse("Disable");
    assert!(disabled.feed_is_skipped(1));
    assert!(disabled.feed_is_skipped(2));
    assert!(disabled.can_take_back_part());
}

#[test]
fn parses_tube_feeder_location_and_rejects_malformed_values() {
    let tube = TubeFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder"
            id="T1" version="1.1" feed-options="Normal" feed-retry-count="2" pick-retry-count="1">
            <location units="Millimeters" x="1" y="2" z="-3" rotation="45"/>
        </feeder>"#,
    )
    .unwrap();
    assert!(tube.location.is_some());
    assert_eq!(tube.feed_options, FeedOptions::Normal);
    assert_eq!(tube.retries.feed_retry_count, 2);
    assert_eq!(tube.retries.pick_retry_count, 1);
    assert!(!tube.supports_feed_options());

    let empty = TubeFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="T1"/>"#,
    )
    .unwrap();
    assert_eq!(empty.location, None);

    for (source, message) in [
        (
            r#"<feeder id="F"><location units="Millimeters" x="NaN" y="0" z="0"/></feeder>"#,
            "non-finite x",
        ),
        (
            r#"<feeder id="F" feed-options="Paused"/>"#,
            "unknown feed option",
        ),
        (r#"<feeder id="F" version="current"/>"#, "invalid version"),
        (
            r#"<feeder id="F" version="1.1" feed-retry-count="three"/>"#,
            "invalid feed-retry-count",
        ),
    ] {
        let error = AutoFeeder::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
    for (source, message) in [
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F"/>"#,
            "expected a ReferenceTubeFeeder",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F"><location x="1"/></feeder>"#,
            "requires units",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" version="current"/>"#,
            "invalid version",
        ),
    ] {
        let error = TubeFeeder::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn previews_auto_feeder_actuators_and_retains_post_pick_when_feed_skips() {
    let (_directory, path) = machine_path(MACHINE);
    let preview = preview_auto_feeder(&path, "F1", 1).unwrap();
    assert!(!preview.skipped);
    assert!(preview.move_before_feed);
    assert!(preview.recycle_support);
    assert_eq!(preview.feed_options, FeedOptions::Normal);
    assert_eq!(preview.location.unwrap().x_mm, 30.0);
    let Some(FeederActuation::Boolean(feed)) = &preview.feed else {
        panic!("expected boolean feed actuation");
    };
    assert!(feed.on);
    assert_eq!(feed.actuator_id, "ADV");
    assert_eq!(feed.commands, ["ACT ADV true"]);
    let Some(FeederActuation::Boolean(post)) = &preview.post_pick else {
        panic!("expected boolean post-pick actuation");
    };
    assert!(!post.on);
    assert_eq!(post.actuator_id, "RST");
    assert_eq!(post.commands, ["ACT RST false"]);

    let (_directory, path) =
        machine_path(&MACHINE.replace(r#"feed-options="Normal""#, r#"feed-options="SkipNext""#));
    let first = preview_auto_feeder(&path, "F1", 1).unwrap();
    assert!(first.skipped);
    assert!(first.feed.is_none());
    assert!(first.post_pick.is_some());
    let second = preview_auto_feeder(&path, "F1", 2).unwrap();
    assert!(!second.skipped);
    assert!(second.feed.is_some());

    let (_directory, path) = machine_path(
        &MACHINE
            .replace(r#"actuator-name="Advance""#, "")
            .replace(r#"feed-options="Normal""#, r#"feed-options="Disable""#),
    );
    let disabled = preview_auto_feeder(&path, "F1", 1).unwrap();
    assert!(disabled.skipped);
    assert!(disabled.feed.is_none());
    assert!(disabled.post_pick.is_some());
}

#[test]
fn previews_numeric_auto_feeder_and_tube_pick() {
    let numeric = MACHINE
        .replace(
            r#"id="ADV" name="Advance" value-type="Boolean""#,
            r#"id="ADV" name="Advance" value-type="Double""#,
        )
        .replace(r#"actuator-value="1""#, r#"actuator-value="2.5""#);
    let (_directory, path) = machine_path(&numeric);
    let preview = preview_auto_feeder(&path, "F1", 1).unwrap();
    let Some(FeederActuation::Numeric(feed)) = &preview.feed else {
        panic!("expected numeric feed actuation");
    };
    assert_eq!(feed.value, 2.5);
    assert_eq!(feed.commands, ["SET ADV 2.5"]);

    let tube = preview_tube_feeder(&path, "T1").unwrap();
    assert_eq!(tube.location.unwrap().x_mm, 12.0);
    assert_eq!(tube.location.unwrap().rotation_deg, 45.0);
    assert_eq!(tube.feed_options, FeedOptions::Normal);
    let error = preview_tube_feeder(&path, "F1").unwrap_err();
    assert!(format!("{error:#}").contains("not a ReferenceTubeFeeder"));
}

#[test]
fn auto_feeder_preview_rejects_invalid_configuration() {
    let cases = [
        (
            MACHINE.replace(
                r#"actuator-value="1""#,
                r#"actuator-type="Double" actuator-value="1""#,
            ),
            "unsupported legacy actuator-type",
        ),
        (
            MACHINE.replace(r#" actuator-name="Advance""#, ""),
            "requires actuator-name",
        ),
        (
            MACHINE.replace(
                r#"actuator-name="Advance""#,
                r#"actuator-name="Missing""#,
            ),
            "missing actuators entry",
        ),
        (
            MACHINE.replace(
                r#"post-pick-actuator-name="Reset" post-pick-actuator-value="0""#,
                r#"post-pick-actuator-value="1""#,
            ),
            "missing post-pick-actuator-name",
        ),
        (
            MACHINE.replace(r#"recycle-support="true""#, r#"recycle-support="yes""#),
            "invalid boolean",
        ),
        (
            MACHINE.replace(
                "<feeders>",
                r#"<feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F1"/>"#,
            ),
            "duplicate feeder ID",
        ),
    ];
    for (machine, message) in cases {
        let (_directory, path) = machine_path(&machine);
        let error = preview_auto_feeder(&path, "F1", 1).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

fn simulation_machine(feeder: &str) -> String {
    let source = fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let marker =
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5""#;
    let start = source.find(marker).unwrap();
    let end = source[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    format!("{}{}{}", &source[..start], feeder, &source[end..])
}

#[test]
fn simulation_uses_saved_pick_locations_for_auto_and_tube_feeders() {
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
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    for feeder in [
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F5" name="Auto" enabled="true" part-id="R0805-1K" feed-options="SkipNext">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
         </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F5" name="Tube" enabled="true" part-id="R0805-1K">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
         </feeder>"#,
    ] {
        fs::write(config.join("machine.xml"), simulation_machine(feeder)).unwrap();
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
            "expected four F5 picks, got {}",
            poses.len()
        );
        for pose in poses {
            assert_eq!(pose.x_mm, 30.0);
            assert_eq!(pose.y_mm, 35.0);
            assert_eq!(pose.z_mm, -10.0);
            assert_eq!(pose.rotation_deg, 0.0);
        }
    }
}
