use std::{fs, path::Path};

use openpnp::{
    feeder::{
        FeedOptions, PushPullCalibrationTrigger, PushPullFeeder, PushPullOcrWrongPartAction,
        PushPullPipelineType, preview_push_pull_feeder,
    },
    job::load_job,
    machine::MachineConfiguration,
    simulation::{Operation, simulate},
};

const MACHINE_HEAD: &str = r#"<openpnp-machine>
  <machine class="org.openpnp.machine.reference.ReferenceMachine">
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1" __ATTRS__>
        <location units="Millimeters" x="10" y="20" z="-5" rotation="30"/>
        <hole-1-location units="Millimeters" x="0" y="0" z="0" rotation="0"/>
        <hole-2-location units="Millimeters" x="0" y="4" z="0" rotation="0"/>
        <feed-start-location units="Millimeters" x="1" y="2" z="-5" rotation="0"/>
        <feed-mid-1-location units="Millimeters" x="2" y="2" z="-5" rotation="0"/>
        <feed-mid-2-location units="Millimeters" x="3" y="2" z="-5" rotation="0"/>
        <feed-mid-3-location units="Millimeters" x="4" y="2" z="-5" rotation="0"/>
        <feed-end-location units="Millimeters" x="5" y="2" z="-5" rotation="0"/>
        <part-pitch value="2.0" units="Millimeters"/>
        <feed-pitch value="4.0" units="Millimeters"/>
      </feeder>
    </feeders>
  </machine>
</openpnp-machine>"#;

fn machine(attrs: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(&path, MACHINE_HEAD.replace("__ATTRS__", attrs)).unwrap();
    (directory, path)
}

fn minimal(attrs: &str) -> PushPullFeeder {
    PushPullFeeder::from_xml(&format!(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1" {attrs}>
            <location units="Millimeters" x="10" y="20" z="-5" rotation="30"/>
            <hole-1-location units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            <hole-2-location units="Millimeters" x="0" y="4" z="0" rotation="0"/>
            <part-pitch value="2.0" units="Millimeters"/>
            <feed-pitch value="4.0" units="Millimeters"/>
        </feeder>"#
    ))
    .unwrap()
}

#[test]
fn parses_full_sample_push_pull_feeder_configuration() {
    let machine_xml =
        fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let marker = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder""#;
    let start = machine_xml.find(marker).unwrap();
    let end = machine_xml[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    let feeder = PushPullFeeder::from_xml(&machine_xml[start..end]).unwrap();
    assert_eq!(feeder.location.x_mm, 0.0);
    assert_eq!(feeder.feed_count, 0);
    assert_eq!(feeder.part_pitch_mm, 4.0);
    assert_eq!(feeder.feed_pitch_mm, 4.0);
    assert!(feeder.normalize_pick_location);
    assert!(feeder.snap_to_axis);
    assert!(feeder.calibrate_motion_x);
    assert!(feeder.calibrate_motion_y);
    assert_eq!(feeder.feed_multiplier, 1);
    assert_eq!(feeder.feed_speed_push1, 1.0);
    assert_eq!(feeder.feed_speed_pull0, 1.0);
    assert!(!feeder.included_push1);
    assert!(feeder.included_push_end);
    assert!(feeder.included_multi0);
    assert!(feeder.included_multi_end);
    assert!(feeder.included_pull0);
    assert!(feeder.additive_rotation);
    assert_eq!(
        feeder.calibration_trigger,
        PushPullCalibrationTrigger::UntilConfident
    );
    assert_eq!(
        feeder.ocr_wrong_part_action,
        PushPullOcrWrongPartAction::SwapOrCreate
    );
    assert_eq!(feeder.ocr_font_name, "Liberation Mono");
    assert_eq!(feeder.ocr_font_size_pt, 7.0);
    assert_eq!(feeder.pipeline_type, PushPullPipelineType::ColorKeyed);
    assert_eq!(feeder.precision_wanted_mm, 0.1);
    assert_eq!(feeder.calibration_tolerance_mm, 1.95);
    assert_eq!(feeder.sprocket_hole_tolerance_mm, 0.3);
    assert_eq!(feeder.row_location_tolerance_mm, 4.0);
    assert_eq!(feeder.row_z_location_tolerance_mm, 1.0);
    assert_eq!(feeder.calibrate_max_passes, 3);
    assert_eq!(feeder.calibrate_tolerance_mm, 0.3);
    assert_eq!(feeder.calibrate_min_statistic, 2);
    let pipeline = feeder.pipeline.as_ref().expect("sample feeder pipeline");
    assert_eq!(pipeline.stages.len(), 18);
    assert!(pipeline.stage("OCR").is_some());
    assert!(pipeline.stage("results").is_some());
    assert!(feeder.is_vision_enabled());
}

#[test]
fn defaults_and_enums_follow_java() {
    let defaults = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F0"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.part_pitch_mm, 4.0);
    assert_eq!(defaults.feed_pitch_mm, 4.0);
    assert_eq!(defaults.parts_per_feed_cycle().unwrap(), 1);
    let feeder = minimal("");
    assert_eq!(feeder.rotation_in_feeder, 0.0);
    assert!(feeder.normalize_pick_location);
    assert!(feeder.snap_to_axis);
    assert!(!feeder.used_as_template);
    assert!(feeder.calibrate_motion_x);
    assert!(feeder.calibrate_motion_y);
    assert_eq!(feeder.part_pitch_mm, 2.0);
    assert_eq!(feeder.feed_pitch_mm, 4.0);
    assert_eq!(feeder.feed_multiplier, 1);
    assert!(feeder.pipeline_type == PushPullPipelineType::ColorKeyed);
    assert!(feeder.calibration_trigger == PushPullCalibrationTrigger::UntilConfident);
    assert!(feeder.ocr_wrong_part_action == PushPullOcrWrongPartAction::SwapOrCreate);
    assert!(!feeder.included_push1);
    assert!(!feeder.included_push2);
    assert!(!feeder.included_push3);
    assert!(feeder.included_push_end);
    assert!(feeder.included_multi0);
    assert!(!feeder.included_multi1);
    assert!(feeder.included_multi_end);
    assert!(feeder.included_pull0);
    assert!(!feeder.included_pull1);
    assert_eq!(feeder.delay0, 0);
    assert!(feeder.additive_rotation);
    assert!(feeder.supports_feed_options());
    assert!(feeder.can_take_back_part());
    assert!(!feeder.is_precision_sufficient());

    let custom = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F2"
            rotation-in-feeder="45" normalize-pick-location="false" snap-to-axis="false"
            used-as-template="true" calibrate-motion-x="false" calibrate-motion-y="false"
            feed-multiplier="2" feed-speed-push-1="1.5" feed-speed-push-2="2"
            included-push-1="true" included-push-2="true" included-multi-1="true"
            included-pull-1="true" delay-1="25" additive-rotation="false"
            feed-count="3" pipeline-type="CircularSymmetry"
            feed-options="SkipNext" calibration-trigger="OnFirstUse"
            ocr-wrong-part-action="ChangePartAndClone" actuator-name="Advance"
            peel-off-actuator-name="Peel">
          <location units="Millimeters" x="10" y="20" z="-5" rotation="30"/>
          <ocr-region rectify="true">
            <upper-left-corner units="Millimeters" x="1" y="2" z="0" rotation="0"/>
            <upper-right-corner units="Millimeters" x="3" y="2" z="0" rotation="0"/>
            <lower-left-corner units="Millimeters" x="1" y="4" z="0" rotation="0"/>
            <offsets units="Millimeters" x="0.5" y="0.5" z="0" rotation="0"/>
          </ocr-region>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(custom.rotation_in_feeder, 45.0);
    assert!(!custom.normalize_pick_location);
    assert!(!custom.snap_to_axis);
    assert!(custom.used_as_template);
    assert!(!custom.calibrate_motion_x);
    assert!(!custom.calibrate_motion_y);
    assert_eq!(custom.feed_multiplier, 2);
    assert_eq!(custom.feed_speed_push1, 1.5);
    assert_eq!(custom.feed_speed_push2, 2.0);
    assert!(custom.included_push1);
    assert!(custom.included_push2);
    assert!(custom.included_multi1);
    assert!(custom.included_pull1);
    assert_eq!(custom.delay1, 25);
    assert!(!custom.additive_rotation);
    assert_eq!(custom.feed_count, 3);
    assert_eq!(custom.pipeline_type, PushPullPipelineType::CircularSymmetry);
    assert_eq!(custom.feed_options, FeedOptions::SkipNext);
    assert_eq!(
        custom.calibration_trigger,
        PushPullCalibrationTrigger::OnFirstUse
    );
    assert_eq!(
        custom.ocr_wrong_part_action,
        PushPullOcrWrongPartAction::ChangePartAndClone
    );
    assert_eq!(custom.actuator_name.as_deref(), Some("Advance"));
    assert_eq!(custom.peel_off_actuator_name.as_deref(), Some("Peel"));
    assert!(!custom.can_take_back_part());
    let region = custom.ocr_region.unwrap();
    assert!(region.rectify);
    assert_eq!(region.upper_right_corner.x_mm, 3.0);
    assert_eq!(region.offsets.unwrap().x_mm, 0.5);
}

#[test]
fn rejects_invalid_push_pull_configuration() {
    let cases = [
        (r#"feed-options="Paused""#, "unknown feed option"),
        (r#"pipeline-type="Unknown""#, "invalid pipeline-type"),
        (
            r#"calibration-trigger="Always""#,
            "unsupported calibration-trigger",
        ),
        (
            r#"ocr-wrong-part-action="Remove""#,
            "invalid ocr-wrong-part-action",
        ),
        (r#"feed-multiplier="0""#, "feed-multiplier must be positive"),
        (r#"feed-count="-1""#, "invalid feed-count"),
        (
            r#"calibration-count="-1""#,
            "calibration-count must not be negative",
        ),
        (
            r#"calibration-tolerance-mm="NaN""#,
            "non-finite calibration-tolerance-mm",
        ),
    ];
    for (attrs, message) in cases {
        let error = PushPullFeeder::from_xml(&format!(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1" {attrs}/>"#
        ))
        .unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
    let bad_pitch = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1">
             <part-pitch value="0" units="Millimeters"/>
             <feed-pitch value="4" units="Millimeters"/>
           </feeder>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_pitch:#}").contains("part-pitch must be finite and positive"));
    let bad_location = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1">
             <location units="Millimeters" x="NaN" y="0" z="0"/>
           </feeder>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_location:#}").contains("non-finite x"));
    let wrong_class = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F1"/>"#,
    )
    .unwrap_err();
    assert!(format!("{wrong_class:#}").contains("expected a ReferencePushPullFeeder"));
}

#[test]
fn computes_parts_per_cycle_and_rotated_pick_locations() {
    let feeder = minimal("");
    assert_eq!(feeder.parts_per_feed_cycle().unwrap(), 2);
    assert_eq!(feeder.feeds_per_cycle().unwrap(), 1);
    let base = feeder.pick_location_for_feed_count(0, None).unwrap();
    assert!((base.x_mm - 10.0).abs() < 1e-9);
    assert!((base.y_mm - 20.0).abs() < 1e-9);
    assert!((base.z_mm + 5.0).abs() < 1e-9);
    assert!((base.rotation_deg - 90.0).abs() < 1e-9);

    let first = feeder.pick_location_for_feed_count(1, None).unwrap();
    assert!((first.x_mm - 10.0).abs() < 1e-9);
    assert!((first.y_mm - 22.0).abs() < 1e-9);
    assert!((first.rotation_deg - 90.0).abs() < 1e-9);
    let second = feeder.pick_location_for_feed_count(2, None).unwrap();
    assert!((second.x_mm - 10.0).abs() < 1e-9);
    assert!((second.y_mm - 20.0).abs() < 1e-9);
    let third = feeder.pick_location_for_feed_count(3, None).unwrap();
    assert!((third.y_mm - 22.0).abs() < 1e-9);

    let with_offset = feeder
        .pick_location_for_feed_count(
            0,
            Some(openpnp::geometry::Pose {
                x_mm: 1.0,
                y_mm: 2.0,
                z_mm: 0.0,
                rotation_deg: 5.0,
            }),
        )
        .unwrap();
    assert!((with_offset.x_mm - 9.0).abs() < 1e-9);
    assert!((with_offset.y_mm - 18.0).abs() < 1e-9);
    assert!((with_offset.rotation_deg - 85.0).abs() < 1e-9);

    let multiplier = PushPullFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F1"
            feed-multiplier="3" rotation-in-feeder="10">
          <location units="Millimeters" x="10" y="20" z="0" rotation="0"/>
          <hole-1-location units="Millimeters" x="0" y="0" z="0"/>
          <hole-2-location units="Millimeters" x="4" y="0" z="0"/>
          <part-pitch value="4" units="Millimeters"/>
          <feed-pitch value="4" units="Millimeters"/>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(multiplier.parts_per_feed_cycle().unwrap(), 3);
    assert_eq!(multiplier.feeds_per_cycle().unwrap(), 3);
    let pick = multiplier.pick_location_for_feed_count(1, None).unwrap();
    assert!((pick.x_mm - 18.0).abs() < 1e-9);
    assert!((pick.rotation_deg - 10.0).abs() < 1e-9);
}

#[test]
fn precision_statistics_follow_java_formula() {
    let mut feeder = minimal(r#"calibrate-min-statistic="2""#);
    feeder.add_calibration_error_mm(0.01);
    assert!(!feeder.is_precision_sufficient());
    feeder.add_calibration_error_mm(0.01);
    assert!((feeder.precision_average_mm() - 0.01).abs() < 1e-9);
    let confidence = feeder.precision_confidence_limit_mm();
    let expected = (0.0002_f64 / (1.0 * 2.0_f64.sqrt())).sqrt() * 1.64;
    assert!((confidence - expected).abs() < 1e-9);
    assert!(confidence < feeder.precision_wanted_mm);
    assert!(feeder.is_precision_sufficient());
    feeder.reset_calibration_statistics();
    assert_eq!(feeder.calibration_count, 0);
    assert_eq!(feeder.precision_average_mm(), 0.0);
    assert_eq!(feeder.precision_confidence_limit_mm(), 0.0);
    assert!(!feeder.is_precision_sufficient());
}

#[test]
fn previews_feed_count_skip_and_disable_state() {
    let (_directory, path) = machine(r#"feed-count="1""#);
    let first = preview_push_pull_feeder(&path, "F1", 1).unwrap();
    assert!(!first.skipped);
    assert!(!first.physical_feed);
    assert_eq!(first.feed_count_before, 1);
    assert_eq!(first.feed_count_after, 2);
    assert_eq!(first.parts_per_feed_cycle, 2);
    assert_eq!(first.feeds_per_cycle, 1);
    assert!(first.vision_calibration_required);
    assert!((first.pick_location_before.y_mm - 22.0).abs() < 1e-9);
    assert!((first.pick_location.y_mm - 20.0).abs() < 1e-9);

    let second = preview_push_pull_feeder(&path, "F1", 2).unwrap();
    assert!(second.physical_feed);
    assert_eq!(second.feed_count_before, 2);
    assert_eq!(second.feed_count_after, 3);
    assert!((second.pick_location.y_mm - 22.0).abs() < 1e-9);

    let (_directory, path) = machine(r#"feed-count="1" feed-options="SkipNext""#);
    let skipped = preview_push_pull_feeder(&path, "F1", 1).unwrap();
    assert!(skipped.skipped);
    assert!(!skipped.physical_feed);
    assert_eq!(skipped.feed_count_before, 1);
    assert_eq!(skipped.feed_count_after, 1);
    let next = preview_push_pull_feeder(&path, "F1", 2).unwrap();
    assert!(!next.skipped);
    assert_eq!(next.feed_count_before, 1);
    assert_eq!(next.feed_count_after, 2);

    let (_directory, path) = machine(r#"feed-count="1" feed-options="Disable""#);
    let disabled = preview_push_pull_feeder(&path, "F1", 4).unwrap();
    assert!(disabled.skipped);
    assert!(!disabled.physical_feed);
    assert_eq!(disabled.feed_count_before, 1);
    assert_eq!(disabled.feed_count_after, 1);

    let error = preview_push_pull_feeder(&path, "F1", 0).unwrap_err();
    assert!(format!("{error:#}").contains("one-based"));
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
fn simulation_uses_push_pull_pick_cycle_and_respects_skip_next() {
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
    let feeder = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F5" name="PushPull" enabled="true" part-id="R0805-1K" feed-options="Normal">
        <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
        <hole-1-location units="Millimeters" x="0" y="0" z="0"/>
        <hole-2-location units="Millimeters" x="0" y="4" z="0"/>
        <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
        <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
        <part-pitch value="2.0" units="Millimeters"/>
        <feed-pitch value="4.0" units="Millimeters"/>
        <precision-wanted value="0.1" units="Millimeters"/>
      </feeder>"#;
    fs::write(config.join("machine.xml"), simulation_machine(feeder)).unwrap();
    let machine = MachineConfiguration::load(config).unwrap();
    let result = simulate(&job, &machine).unwrap();
    let ys: Vec<f64> = result
        .operations
        .iter()
        .filter_map(|operation| match operation {
            Operation::Pick {
                feeder_id: "F5",
                nominal_pose: Some(pose),
                ..
            } => Some(pose.y_mm),
            _ => None,
        })
        .collect();
    assert!(ys.len() >= 4, "expected four F5 picks, got {}", ys.len());
    for (index, y) in ys.iter().enumerate() {
        let expected = if index % 2 == 0 { 37.0 } else { 35.0 };
        assert!(
            (y - expected).abs() < 1e-8,
            "pick {index}: {y} != {expected}"
        );
    }
}
