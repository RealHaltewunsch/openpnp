use std::{fs, path::Path};

use openpnp::{
    feeder::{
        AdvancedLoosePartFeeder, FeedOptions, FeederRetries, HeapFeeder, LoosePartFeeder,
        PhotonFeeder, preview_advanced_loose_part_feeder, preview_heap_feeder,
        preview_loose_part_feeder, preview_photon_feeder,
    },
    geometry::Pose,
    job::load_job,
    machine::MachineConfiguration,
    simulation::{Operation, simulate},
};

fn machine_with(feeders: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    fs::write(
        &path,
        format!(
            r#"<openpnp-machine>
                <machine class="org.openpnp.machine.reference.ReferenceMachine">
                    <feeders>{feeders}</feeders>
                </machine>
            </openpnp-machine>"#
        ),
    )
    .unwrap();
    (directory, path)
}

#[test]
fn parses_loose_part_feeder_with_custom_and_default_pipelines() {
    let custom = LoosePartFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder"
            id="L1" version="1.0" retry-count="6" feed-options="SkipNext">
            <location units="Millimeters" x="12" y="34" z="-8" rotation="45"/>
            <pipeline>
                <stages>
                    <cv-stage class="org.openpnp.vision.pipeline.stages.ImageCapture" name="capture"/>
                    <cv-stage class="org.openpnp.vision.pipeline.stages.FindContours" name="parts"/>
                </stages>
            </pipeline>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(custom.location.unwrap().x_mm, 12.0);
    assert_eq!(custom.location.unwrap().rotation_deg, 45.0);
    assert_eq!(custom.pipeline.stages.len(), 2);
    assert_eq!(custom.feed_options, FeedOptions::SkipNext);
    assert_eq!(
        custom.retries,
        FeederRetries {
            version: 1.1,
            feed_retry_count: 6,
            pick_retry_count: 0,
        }
    );
    assert!(!custom.supports_feed_options());
    assert!(custom.part_height_above_pick_location());
    assert!(!custom.can_take_back_part(false));
    assert!(custom.can_take_back_part(true));

    let defaults = LoosePartFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="L2"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.location, None);
    assert!(defaults.pipeline.stages.len() > 5);
    assert_eq!(defaults.feed_options, FeedOptions::Normal);
    assert_eq!(defaults.retries.feed_retry_count, 3);
    assert_eq!(defaults.retries.pick_retry_count, 0);
    assert_eq!(defaults.pick_location(), None);
}

#[test]
fn parses_advanced_loose_part_feeder_and_checks_initial_camera_view() {
    let feeder = AdvancedLoosePartFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder"
            id="A1" feed-through="ignored">
            <location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
            <pipeline><stages><cv-stage class="example.Custom" name="part"/></stages></pipeline>
            <trainingPipeline><stages><cv-stage class="example.Train" name="train"/></stages></trainingPipeline>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(feeder.pipeline.stages.len(), 1);
    assert_eq!(
        feeder.training_pipeline.stages[0].class_name,
        "example.Train"
    );
    assert_eq!(feeder.pipeline.stages[0].class_name, "example.Custom");

    let defaults = AdvancedLoosePartFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="A2"/>"#,
    )
    .unwrap();
    assert!(defaults.pipeline.stages.len() > 5);
    assert!(defaults.training_pipeline.stages.len() > 2);
    assert!(defaults.part_height_above_pick_location());

    let feeder = AdvancedLoosePartFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="A3">
            <location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
        </feeder>"#,
    )
    .unwrap();
    let inside = Pose {
        x_mm: 15.0,
        y_mm: 22.0,
        z_mm: -5.0,
        rotation_deg: 0.0,
    };
    assert_eq!(
        feeder
            .check_if_in_initial_view(inside, 0.1, 0.1, 640, 480)
            .unwrap(),
        Some(inside)
    );
    let outside = Pose {
        x_mm: 50.0,
        ..inside
    };
    assert_eq!(
        feeder
            .check_if_in_initial_view(outside, 0.1, 0.1, 640, 480)
            .unwrap(),
        None
    );
    assert!(
        feeder
            .check_if_in_initial_view(inside, 0.0, 0.1, 640, 480)
            .is_err()
    );
}

#[test]
fn parses_heap_feeder_defaults_full_fields_and_legacy_names() {
    let heap = HeapFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder"
            id="H1" version="1.1" feed-retry-count="4" pick-retry-count="2"
            feed-options="Disable" dropBoxId="BOX" boxDepth="-18.5" lastFeedDepth="2.25"
            throwAwayDropBoxContentAfterFailedFeeds="4" requiredVacuumDifference="80">
            <location units="Millimeters" x="1" y="2" z="-3" rotation="15"/>
            <way1 units="Millimeters" x="4" y="5" z="0" rotation="0"/>
            <way2 units="Millimeters" x="6" y="7" z="0" rotation="0"/>
            <way3 units="Millimeters" x="8" y="9" z="0" rotation="0"/>
            <pokeForParts>true</pokeForParts>
            <feederPipeline><stages><cv-stage class="example.Part" name="part"/></stages></feederPipeline>
            <training-pipeline><stages><cv-stage class="example.Train" name="train"/></stages></training-pipeline>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(heap.location.unwrap().z_mm, -3.0);
    assert_eq!(heap.drop_box_id.as_deref(), Some("BOX"));
    assert_eq!(heap.box_depth_mm, -18.5);
    assert_eq!(heap.last_feed_depth_mm, 2.25);
    assert_eq!(heap.way1.x_mm, 4.0);
    assert_eq!(heap.way2.y_mm, 7.0);
    assert_eq!(heap.way3.x_mm, 8.0);
    assert_eq!(heap.throw_away_drop_box_content_after_failed_feeds, 4);
    assert_eq!(heap.required_vacuum_difference, 80);
    assert!(heap.poke_for_parts);
    assert_eq!(heap.feed_options, FeedOptions::Disable);
    assert_eq!(heap.retries.feed_retry_count, 4);
    assert_eq!(heap.retries.pick_retry_count, 2);
    assert_eq!(heap.feeder_pipeline.stages.len(), 1);
    assert_eq!(heap.training_pipeline.stages.len(), 1);
    assert!(heap.can_take_back_part());

    let defaults = HeapFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="H2"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.location, None);
    assert_eq!(defaults.drop_box_id, None);
    assert_eq!(defaults.box_depth_mm, -25.0);
    assert_eq!(defaults.last_feed_depth_mm, 0.0);
    assert_eq!(defaults.way1, Pose::default());
    assert_eq!(defaults.throw_away_drop_box_content_after_failed_feeds, 9);
    assert_eq!(defaults.required_vacuum_difference, 150);
    assert!(!defaults.poke_for_parts);
    assert!(!defaults.feeder_pipeline.stages.is_empty());
    assert!(!defaults.training_pipeline.stages.is_empty());
}

#[test]
fn parses_photon_feeder_and_applies_offset_to_slot_location() {
    let photon = PhotonFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P1"
            hardwareId="PH-123" partPitch="8" moveWhileFeeding="false" feed-options="SkipNext">
            <location units="Millimeters" x="100" y="200" z="-10" rotation="0"/>
            <offset units="Millimeters" x="5" y="0" z="-2" rotation="90"/>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(photon.hardware_id.as_deref(), Some("PH-123"));
    assert_eq!(photon.part_pitch, 8);
    assert!(!photon.move_while_feeding);
    assert_eq!(photon.offset.unwrap().x_mm, 5.0);
    assert_eq!(photon.feed_options, FeedOptions::SkipNext);
    assert!(!photon.supports_feed_options());
    // Rotating the offset by the slot rotation matches offsetWithRotationFrom.
    let pose = photon
        .pick_location_from_slot(Pose {
            x_mm: 10.0,
            y_mm: 20.0,
            z_mm: -3.0,
            rotation_deg: 90.0,
        })
        .unwrap();
    assert!((pose.x_mm - 10.0).abs() < 1e-9);
    assert!((pose.y_mm - 25.0).abs() < 1e-9);
    assert!((pose.z_mm - -5.0).abs() < 1e-9);
    assert!((pose.rotation_deg - 180.0).abs() < 1e-9);

    let defaults = PhotonFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P2"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.hardware_id, None);
    assert_eq!(defaults.part_pitch, 4);
    assert!(defaults.move_while_feeding);
    assert_eq!(defaults.location, None);
    assert_eq!(defaults.offset, None);
    assert!(
        defaults
            .pick_location_from_slot(Pose::default())
            .unwrap_err()
            .to_string()
            .contains("no saved location offset")
    );
}

#[test]
fn rejects_invalid_vision_and_photon_feeder_configuration() {
    for (source, message) in [
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="L">
                <location units="Millimeters" x="NaN" y="0" z="0"/></feeder>"#,
            "finite",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="L">
                <pipeline><stages><cv-stage class="example.A"/></stages></pipeline></feeder>"#,
            "requires name",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="L" version="1.1" feed-retry-count="x"/>"#,
            "invalid feed-retry-count",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="A">
                <training-pipeline><stages><cv-stage class="example.A"/></stages></training-pipeline></feeder>"#,
            "requires name",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="H"
                throw-away-drop-box-content-after-failed-feeds="-1"/>"#,
            "must not be negative",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="H"
                required-vacuum-difference="-2"/>"#,
            "must not be negative",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="H">
                <poke-for-parts>maybe</poke-for-parts></feeder>"#,
            "invalid boolean",
        ),
        (
            r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P" part-pitch="0"/>"#,
            "part-pitch must be positive",
        ),
        (
            r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P" part-pitch="wide"/>"#,
            "invalid part-pitch",
        ),
        (
            r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P">
                <offset units="Millimeters" x="NaN" y="0" z="0"/></feeder>"#,
            "finite",
        ),
    ] {
        let error = match source.contains("ReferenceHeapFeeder") {
            true => HeapFeeder::from_xml(source).unwrap_err(),
            false if source.contains("AdvancedLoosePartFeeder") => {
                AdvancedLoosePartFeeder::from_xml(source).unwrap_err()
            }
            false if source.contains("PhotonFeeder") => PhotonFeeder::from_xml(source).unwrap_err(),
            false => LoosePartFeeder::from_xml(source).unwrap_err(),
        };
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }

    for (source, message) in [
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="L"/>"#,
            "expected a ReferenceLoosePartFeeder",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="H"/>"#,
            "expected a ReferenceHeapFeeder",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="P"/>"#,
            "expected a PhotonFeeder",
        ),
    ] {
        let error = if source.contains("ReferenceHeapFeeder") || message.contains("Heap") {
            HeapFeeder::from_xml(source).unwrap_err()
        } else if message.contains("Photon") {
            PhotonFeeder::from_xml(source).unwrap_err()
        } else {
            LoosePartFeeder::from_xml(source).unwrap_err()
        };
        assert!(format!("{error:#}").contains(message));
    }
}

#[test]
fn previews_and_machine_load_read_all_new_feeder_classes() {
    let (_directory, path) = machine_with(
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="L1"
                enabled="true" part-id="P" feed-options="SkipNext">
                <location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
            </feeder>
            <feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="A1"
                enabled="true" part-id="P">
                <location units="Millimeters" x="11" y="21" z="-5" rotation="0"/>
            </feeder>
            <feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="H1"
                enabled="true" part-id="P">
                <location units="Millimeters" x="12" y="22" z="-5" rotation="0"/>
            </feeder>
            <feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P1"
                enabled="true" part-id="P" hardware-id="PH-1" part-pitch="8">
                <location units="Millimeters" x="13" y="23" z="-5" rotation="0"/>
                <offset units="Millimeters" x="1" y="0" z="0" rotation="0"/>
            </feeder>"#,
    );
    let loose = preview_loose_part_feeder(&path, "L1").unwrap();
    assert_eq!(loose.class_name, "ReferenceLoosePartFeeder");
    assert_eq!(loose.pick_location.unwrap().x_mm, 10.0);
    assert_eq!(loose.feed_options, FeedOptions::SkipNext);
    assert!(loose.vision_required);
    assert!(loose.pipeline_stages > 5);
    assert_eq!(loose.training_pipeline_stages, None);

    let advanced = preview_advanced_loose_part_feeder(&path, "A1").unwrap();
    assert_eq!(advanced.pick_location.unwrap().x_mm, 11.0);
    assert!(advanced.pipeline_stages > 5);
    assert!(advanced.training_pipeline_stages.is_some());

    let heap = preview_heap_feeder(&path, "H1").unwrap();
    assert_eq!(heap.pick_location.unwrap().x_mm, 12.0);
    assert!(heap.pipeline_stages > 5);
    assert!(heap.training_pipeline_stages.is_some());

    let photon = preview_photon_feeder(&path, "P1").unwrap();
    assert_eq!(photon.hardware_id.as_deref(), Some("PH-1"));
    assert_eq!(photon.part_pitch, 8);
    assert_eq!(photon.offset.unwrap().x_mm, 1.0);
    assert_eq!(photon.location.unwrap().x_mm, 13.0);

    let wrong_class = preview_loose_part_feeder(&path, "A1").unwrap_err();
    assert!(
        format!("{wrong_class:#}").contains("not a ReferenceLoosePartFeeder"),
        "{wrong_class:#}"
    );
    let missing = preview_heap_feeder(&path, "MISSING").unwrap_err();
    assert!(
        format!("{missing:#}").contains("missing feeder entry"),
        "{missing:#}"
    );
}

#[test]
fn simulation_uses_saved_pick_locations_for_new_feeders() {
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
    let source = fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let marker =
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F5""#;
    let start = source.find(marker).unwrap();
    let end = source[start..].find("</feeder>").unwrap() + start + "</feeder>".len();
    for feeder in [
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder" id="F5"
                name="Loose" enabled="true" part-id="R0805-1K" feed-options="SkipNext">
                <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder" id="F5"
                name="Advanced" enabled="true" part-id="R0805-1K">
                <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" id="F5"
                name="Heap" enabled="true" part-id="R0805-1K">
                <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
            </feeder>"#,
        r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="F5"
                name="Photon" enabled="true" part-id="R0805-1K">
                <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
                <offset units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            </feeder>"#,
    ] {
        let machine = format!("{}{}{}", &source[..start], feeder, &source[end..]);
        fs::write(config.join("machine.xml"), machine).unwrap();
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
