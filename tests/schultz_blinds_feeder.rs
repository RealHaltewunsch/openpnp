use std::{fs, path::Path};

use openpnp::{
    feeder::{
        BlindsCoverActuation, BlindsCoverType, BlindsFeeder, BlindsOcrAction,
        BlindsOcrTextOrientation, SchultzFeeder, preview_blinds_feeder, preview_schultz_feeder,
    },
    job::load_job,
    machine::MachineConfiguration,
    simulation::{Operation, simulate},
};

fn machine_with(feeders: &str, properties: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    let xml = format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                {properties}
                <feeders>{feeders}</feeders>
            </machine>
        </openpnp-machine>"#
    );
    fs::write(&path, xml).unwrap();
    (directory, path)
}

fn parse_blinds(attrs: &str, children: &str) -> BlindsFeeder {
    BlindsFeeder::from_xml(&format!(
        r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="B1" {attrs}>
            <location units="Millimeters" x="0" y="0" z="-5" rotation="30"/>
            {children}
        </feeder>"#
    ))
    .unwrap()
}

#[test]
fn parses_full_schultz_and_slot_configuration() {
    let feeder = SchultzFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.SchultzFeeder"
            id="S1" version="1.0" retry-count="7" feed-options="SkipNext"
            actuator-name=" Advance " actuator-value="3.5" actuator-type="Double"
            post-pick-actuator-name="Reset" post-pick-actuator-type="Double"
            feed-count-actuator-name="Count" feed-count-actuator-type="Profile"
            clear-count-actuator-name="Clear" clear-count-actuator-type="Boolean"
            pitch-actuator-name="Pitch" pitch-actuator-type="String"
            toggle-pitch-actuator-name="Toggle" toggle-pitch-actuator-type="Double"
            status-actuator-name="Status" status-actuator-type="Boolean"
            id-actuator-name="ID" id-actuator-type="String"
            fiducial-part="FID" bank-id="BANK" feeder-id="F">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="15"/>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(feeder.location.unwrap().x_mm, 30.0);
    assert_eq!(feeder.actuator_name.as_deref(), Some("Advance"));
    assert_eq!(feeder.actuator_value, 3.5);
    assert_eq!(feeder.legacy_actuator_type.as_deref(), Some("Double"));
    assert_eq!(feeder.post_pick_actuator_name.as_deref(), Some("Reset"));
    assert_eq!(feeder.post_pick_actuator_value(), 3.5);
    assert_eq!(feeder.feed_count_actuator_name.as_deref(), Some("Count"));
    assert_eq!(feeder.clear_count_actuator_name.as_deref(), Some("Clear"));
    assert_eq!(feeder.pitch_actuator_name.as_deref(), Some("Pitch"));
    assert_eq!(feeder.toggle_pitch_actuator_name.as_deref(), Some("Toggle"));
    assert_eq!(feeder.status_actuator_name.as_deref(), Some("Status"));
    assert_eq!(feeder.id_actuator_name.as_deref(), Some("ID"));
    assert_eq!(feeder.fiducial_part.as_deref(), Some("FID"));
    assert_eq!(feeder.bank_id.as_deref(), Some("BANK"));
    assert_eq!(feeder.feeder_id.as_deref(), Some("F"));
    assert_eq!(feeder.retries.version, 1.1);
    assert_eq!(feeder.retries.feed_retry_count, 7);
    assert_eq!(feeder.retries.pick_retry_count, 0);
    assert!(!feeder.supports_feed_options());

    let defaults = SchultzFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.reference.feeder.SlotSchultzFeeder" id="SLOT"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.location, None);
    assert_eq!(defaults.actuator_value, 0.0);
    assert_eq!(defaults.actuator_value, defaults.post_pick_actuator_value());
    assert_eq!(defaults.retries.feed_retry_count, 3);
    assert_eq!(defaults.retries.pick_retry_count, 0);
}

#[test]
fn previews_schultz_and_resolves_slot_offsets() {
    let (_directory, path) = machine_with(
        r#"<feeder class="org.openpnp.machine.reference.feeder.SchultzFeeder" id="S1"
                enabled="true" part-id="P" actuator-name="Advance" actuator-value="2.25"
                post-pick-actuator-name="Reset" fiducial-part="FID">
                <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
            </feeder>
            <feeder class="org.openpnp.machine.reference.feeder.SlotSchultzFeeder" id="SLOT"
                enabled="true" bank-id="B1" feeder-id="BANKF">
                <location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
            </feeder>"#,
        r#"<properties><entry><string>SchultzFeederSlot.banks</string><object><banks>
            <bank id="B1"><feeders><feeder id="BANKF" part-id="P">
                <offsets units="Millimeters" x="1" y="2" z="0" rotation="90"/>
            </feeder></feeders></bank>
        </banks></object></entry></properties>"#,
    );
    let preview = preview_schultz_feeder(&path, "S1").unwrap();
    assert_eq!(preview.model.actuator_value, 2.25);
    assert_eq!(preview.model.post_pick_actuator_value(), 2.25);
    assert_eq!(preview.pick_location.unwrap().x_mm, 30.0);
    assert_eq!(preview.model.fiducial_part.as_deref(), Some("FID"));

    let slot = preview_schultz_feeder(&path, "SLOT").unwrap();
    let pose = slot.pick_location.unwrap();
    assert!((pose.x_mm - 11.0).abs() < 1e-9);
    assert!((pose.y_mm - 22.0).abs() < 1e-9);
    assert_eq!(pose.z_mm, -5.0);
    assert_eq!(pose.rotation_deg, 90.0);
    assert_eq!(slot.model.bank_id.as_deref(), Some("B1"));
    assert_eq!(slot.model.feeder_id.as_deref(), Some("BANKF"));

    let error = preview_schultz_feeder(&path, "MISSING").unwrap_err();
    assert!(format!("{error:#}").contains("missing feeder entry"));
}

#[test]
fn rejects_invalid_schultz_configuration() {
    for (source, message) in [
        (
            r#"<feeder id="S" actuator-value="NaN"/>"#,
            "non-finite actuator-value",
        ),
        (
            r#"<feeder id="S" actuator-type="Sideways"/>"#,
            "invalid legacy actuator-type",
        ),
        (
            r#"<feeder id="S" feed-options="Paused"/>"#,
            "unknown feed option",
        ),
        (
            r#"<feeder id="S" version="1.1" feed-retry-count="many"/>"#,
            "invalid feed-retry-count",
        ),
        (
            r#"<feeder id="S"><location units="Millimeters" x="NaN"/></feeder>"#,
            "non-finite x",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="S"/>"#,
            "expected a SchultzFeeder",
        ),
    ] {
        let error = SchultzFeeder::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn parses_blinds_configuration_and_defaults() {
    let blinds = parse_blinds(
        r#"normalize="false" vision-enabled="false" feed-count="4" feeder-no="2"
            feeders-total="5" feeder-group-name="Group" pocket-count="12" first-pocket="2"
            last-pocket="10" push-speed="0.25" cover-type="PushCover"
            cover-actuation="CheckOpen" ocr-action="CheckCorrect"
            ocr-font-name="Mono" ocr-font-size-pt="9.5"
            ocr-text-orientation="TowardsTape" fid-loc-max-passes="4"
            fid-loc-tolerance-mm="0.75" pocket-pos-tolerance-mm="0.2"
            max-label-size-mm="12" tape-center-offset-mm="-2.5""#,
        r#"<fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <fiducial-3-location units="Millimeters" x="100" y="60" z="0" rotation="0"/>
            <tape-length value="40" units="Millimeters"/>
            <feeder-extent value="25" units="Millimeters"/>
            <pocket-centerline value="3" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>
            <pocket-size value="3.5" units="Millimeters"/>
            <sprocket-pitch value="4" units="Millimeters"/>
            <edge-open-distance value="1.5" units="Millimeters"/>
            <edge-closed-distance value="2.5" units="Millimeters"/>
            <push-z-offset value="0.5" units="Millimeters"/>
            <ocr-margin value="15" units="Millimeters"/>"#,
    );
    assert!(!blinds.normalize);
    assert!(!blinds.vision_enabled);
    assert_eq!(blinds.feed_count, 4);
    assert_eq!(blinds.feeder_no, 2);
    assert_eq!(blinds.feeders_total, 5);
    assert_eq!(blinds.feeder_group_name, "Group");
    assert_eq!(blinds.pocket_count, 12);
    assert_eq!(blinds.first_pocket, 2);
    assert_eq!(blinds.last_pocket, 10);
    assert_eq!(blinds.tape_length_mm, 40.0);
    assert_eq!(blinds.feeder_extent_mm, 25.0);
    assert_eq!(blinds.pocket_centerline_mm, 3.0);
    assert_eq!(blinds.pocket_pitch_mm, 4.0);
    assert_eq!(blinds.pocket_size_mm, 3.5);
    assert_eq!(blinds.sprocket_pitch_mm, 4.0);
    assert_eq!(blinds.edge_open_distance_mm, 1.5);
    assert_eq!(blinds.edge_closed_distance_mm, 2.5);
    assert_eq!(blinds.push_z_offset_mm, 0.5);
    assert_eq!(blinds.push_speed, 0.25);
    assert_eq!(blinds.cover_type, BlindsCoverType::PushCover);
    assert_eq!(blinds.cover_actuation, BlindsCoverActuation::CheckOpen);
    assert_eq!(blinds.ocr_action, BlindsOcrAction::CheckCorrect);
    assert_eq!(blinds.ocr_margin_mm, 15.0);
    assert_eq!(blinds.ocr_font_name, "Mono");
    assert_eq!(blinds.ocr_font_size_pt, 9.5);
    assert_eq!(
        blinds.ocr_text_orientation,
        BlindsOcrTextOrientation::TowardsTape
    );
    assert_eq!(blinds.fid_loc_max_passes, 4);
    assert_eq!(blinds.fid_loc_tolerance_mm, 0.75);
    assert_eq!(blinds.pocket_pos_tolerance_mm, 0.2);
    assert_eq!(blinds.max_label_size_mm, 12.0);
    assert_eq!(blinds.tape_center_offset_mm, -2.5);
    assert!(!blinds.supports_feed_options());
    // The Java default pipeline is used when no custom pipeline is saved.
    assert!(
        blinds
            .pipeline
            .as_ref()
            .is_some_and(|pipeline| pipeline.stages.len() > 5)
    );

    let defaults = parse_blinds("", "");
    assert_eq!(defaults.location.rotation_deg, 30.0);
    assert_eq!(defaults.location.z_mm, -5.0);
    assert!(defaults.normalize);
    assert!(defaults.vision_enabled);
    assert_eq!(defaults.feed_count, 0);
    assert_eq!(defaults.feeder_group_name, "Default");
    assert_eq!(defaults.first_pocket, 1);
    assert_eq!(defaults.last_pocket, 0);
    assert_eq!(defaults.sprocket_pitch_mm, 4.0);
    assert_eq!(defaults.edge_open_distance_mm, 2.0);
    assert_eq!(defaults.edge_closed_distance_mm, 2.0);
    assert_eq!(defaults.push_z_offset_mm, 0.25);
    assert_eq!(defaults.push_speed, 0.1);
    assert_eq!(defaults.cover_type, BlindsCoverType::BlindsCover);
    assert_eq!(
        defaults.cover_actuation,
        BlindsCoverActuation::OpenOnJobStart
    );
    assert_eq!(defaults.ocr_action, BlindsOcrAction::None);
    assert_eq!(defaults.ocr_margin_mm, 20.0);
    assert_eq!(defaults.ocr_font_name, "Liberation Mono");
    assert_eq!(defaults.ocr_font_size_pt, 7.0);
    assert_eq!(
        defaults.ocr_text_orientation,
        BlindsOcrTextOrientation::AwayFromTape
    );
    assert_eq!(defaults.fid_loc_max_passes, 3);
    assert_eq!(defaults.fid_loc_tolerance_mm, 0.5);
    assert_eq!(defaults.pocket_pos_tolerance_mm, 0.1);
    assert_eq!(defaults.max_label_size_mm, 10.0);
    assert_eq!(defaults.tape_center_offset_mm, -1.0625);
    assert!(!defaults.can_take_back_part());
}

#[test]
fn calculates_blinds_geometry_pick_locations_and_cover_state() {
    let feeder = parse_blinds(
        r#"first-pocket="1" last-pocket="5""#,
        r#"<fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <tape-length value="10" units="Millimeters"/>
            <pocket-centerline value="3" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>"#,
    );
    let geometry = feeder.recalculate_geometry();
    assert_eq!(geometry.pocket_count, 2);
    assert!((geometry.pocket_distance_mm - 2.0).abs() < 1e-9);
    assert!(!feeder.is_small_pitch());
    // Before the first feed, Java's fed pocket number is 0.
    let before = feeder.pick_location().unwrap();
    assert!((before.x_mm - 98.0).abs() < 1e-9);
    assert!((before.y_mm - 53.0).abs() < 1e-9);
    assert_eq!(before.z_mm, -5.0);
    assert!((before.rotation_deg - 210.0).abs() < 1e-9);
    // After feeding once, pocket number 1 is centered at packet distance 2.
    let after = feeder.pick_location_for_feed_count(1).unwrap();
    assert!((after.x_mm - 102.0).abs() < 1e-9);
    let next = feeder.pick_location_for_feed_count(2).unwrap();
    assert!((next.x_mm - 106.0).abs() < 1e-9);
    assert_eq!(feeder.pick_rotation_in_tape(), 210.0);
    assert_eq!(feeder.effective_last_pocket(), 5);
    assert!(!feeder.is_empty_at_feed_count(4));
    assert!(feeder.is_empty_at_feed_count(5));

    // 2 mm pocket pitch with 4 mm sprocket holes uses the EIA small-pitch
    // alignment and yields one extra pocket.
    let small = parse_blinds(
        "first-pocket=\"1\" last-pocket=\"0\"",
        r#"<fiducial-1-location units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="10" y="0" z="0" rotation="0"/>
            <tape-length value="10" units="Millimeters"/>
            <pocket-pitch value="2" units="Millimeters"/>"#,
    );
    assert!(small.is_small_pitch());
    let geometry = small.recalculate_geometry();
    assert_eq!(geometry.pocket_count, 6);
    assert!((geometry.pocket_distance_mm - 0.0).abs() < 1e-9);
    assert_eq!(small.effective_last_pocket(), 6);
    assert!((small.pick_location_for_pocket(1.0).unwrap().x_mm).abs() < 1e-9);

    let cover = parse_blinds(
        r#"cover-type="BlindsCover" pocket-pos-tolerance-mm="0.1""#,
        r#"<fiducial-1-location units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="10" y="0" z="0" rotation="0"/>
            <tape-length value="10" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>"#,
    );
    assert!(cover.is_cover_open_state(Some(2.0), true).unwrap());
    assert!(!cover.is_cover_open_state(Some(2.0), false).unwrap());
    assert!(cover.is_cover_open_state(Some(4.0), false).unwrap());
    assert!(!cover.is_cover_open_state(None, true).unwrap());
    let no_cover = parse_blinds(r#"cover-type="NoCover""#, "");
    assert!(no_cover.is_cover_open_state(None, true).unwrap());
    assert!(!no_cover.is_cover_open_state(None, false).unwrap());
    let push = parse_blinds(r#"cover-type="PushCover""#, "");
    assert!(push.is_cover_open_state(Some(1.0), true).unwrap());
    assert!(!push.is_cover_open_state(Some(0.0), true).unwrap());
    assert!(push.is_cover_open_state(Some(0.0), false).unwrap());
}

#[test]
fn rejects_invalid_blinds_configuration() {
    for (source, message) in [
        (
            r#"<feeder id="B" feed-count="-1"/>"#,
            "feed-count must not be negative",
        ),
        (
            r#"<feeder id="B" cover-type="Curtain"/>"#,
            "invalid cover-type",
        ),
        (
            r#"<feeder id="B" cover-actuation="Auto"/>"#,
            "invalid cover-actuation",
        ),
        (
            r#"<feeder id="B" ocr-action="Read"/>"#,
            "invalid ocr-action",
        ),
        (
            r#"<feeder id="B" ocr-text-orientation="Sideways"/>"#,
            "invalid ocr-text-orientation",
        ),
        (
            r#"<feeder id="B" push-speed="0"/>"#,
            "push-speed must be positive",
        ),
        (
            r#"<feeder id="B" ocr-font-size-pt="-1"/>"#,
            "ocr-font-size-pt must be positive",
        ),
        (
            r#"<feeder id="B" first-pocket="0"/>"#,
            "pocket range is invalid",
        ),
        (
            r#"<feeder id="B"><sprocket-pitch value="0" units="Millimeters"/></feeder>"#,
            "sprocket-pitch must be positive",
        ),
        (
            r#"<feeder id="B"><pocket-pitch value="4" units="Parsecs"/></feeder>"#,
            "unsupported length unit",
        ),
        (
            r#"<feeder id="B"><location units="Millimeters" x="NaN"/></feeder>"#,
            "non-finite x",
        ),
        (
            r#"<feeder class="org.openpnp.machine.reference.feeder.SchultzFeeder" id="B"/>"#,
            "expected a BlindsFeeder",
        ),
    ] {
        let error = BlindsFeeder::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn previews_blinds_feeder_and_reports_empty_range() {
    let blinds = r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="B1"
            enabled="true" part-id="P" first-pocket="1" last-pocket="2"
            feed-count="0" vision-enabled="true">
            <location units="Millimeters" x="0" y="0" z="-5" rotation="30"/>
            <fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <tape-length value="10" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>
            <pocket-centerline value="3" units="Millimeters"/>
        </feeder>"#;
    let (_directory, path) = machine_with(blinds, "");
    let preview = preview_blinds_feeder(&path, "B1", 1).unwrap();
    assert_eq!(preview.feed_count_before, 0);
    assert_eq!(preview.feed_count_after, 1);
    assert_eq!(preview.pocket_count, 2);
    assert_eq!(preview.first_pocket, 1);
    assert_eq!(preview.last_pocket, 2);
    assert!((preview.pick_location.x_mm - 102.0).abs() < 1e-9);
    assert_eq!(preview.pick_rotation_in_tape, 210.0);
    assert!(preview.vision_calibration_required);
    assert!(preview.pipeline_stages > 5);

    let second = preview_blinds_feeder(&path, "B1", 2).unwrap();
    assert_eq!(second.feed_count_after, 2);
    assert!((second.pick_location.x_mm - 106.0).abs() < 1e-9);
    let error = preview_blinds_feeder(&path, "B1", 3).unwrap_err();
    assert!(format!("{error:#}").contains("is empty"));
    let error = preview_blinds_feeder(&path, "B1", 0).unwrap_err();
    assert!(format!("{error:#}").contains("one-based"));
    let error = preview_blinds_feeder(&path, "NOPE", 1).unwrap_err();
    assert!(format!("{error:#}").contains("missing feeder entry"));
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
fn simulation_advances_blinds_pockets_and_stops_when_empty() {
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
    let feeders = [
        r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="F5" name="Blinds" enabled="true" part-id="R0805-1K" first-pocket="1" last-pocket="20" feed-count="0">
            <location units="Millimeters" x="0" y="0" z="-10" rotation="0"/>
            <fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <tape-length value="100" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>
            <pocket-centerline value="0" units="Millimeters"/>
         </feeder>"#,
        r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="F5" name="Blinds" enabled="true" part-id="R0805-1K" first-pocket="1" last-pocket="2" feed-count="0">
            <location units="Millimeters" x="0" y="0" z="-10" rotation="0"/>
            <fiducial-1-location units="Millimeters" x="100" y="50" z="0" rotation="0"/>
            <fiducial-2-location units="Millimeters" x="110" y="50" z="0" rotation="0"/>
            <tape-length value="100" units="Millimeters"/>
            <pocket-pitch value="4" units="Millimeters"/>
            <pocket-centerline value="0" units="Millimeters"/>
         </feeder>"#,
    ];
    fs::write(config.join("machine.xml"), simulation_machine(feeders[0])).unwrap();
    let loaded = MachineConfiguration::load(config).unwrap();
    let result = simulate(&job, &loaded).unwrap();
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
    for (index, x) in xs.iter().take(4).enumerate() {
        let expected = 102.0 + index as f64 * 4.0;
        assert!(
            (x - expected).abs() < 1e-8,
            "pick {index}: {x} != {expected}"
        );
    }

    fs::write(config.join("machine.xml"), simulation_machine(feeders[1])).unwrap();
    let loaded = MachineConfiguration::load(config).unwrap();
    let result = simulate(&job, &loaded).unwrap();
    let f5_picks = result
        .operations
        .iter()
        .filter(|operation| {
            matches!(
                operation,
                Operation::Pick {
                    feeder_id: "F5",
                    ..
                }
            )
        })
        .count();
    assert_eq!(f5_picks, 2);
}

#[test]
fn simulation_resolves_slot_schultz_pick_pose() {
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
    let slot = r#"<feeder class="org.openpnp.machine.reference.feeder.SlotSchultzFeeder" id="F5" name="Slot" enabled="true" bank-id="B1" feeder-id="BANKF">
            <location units="Millimeters" x="10" y="20" z="-10" rotation="0"/>
         </feeder>"#;
    let machine = simulation_machine(slot).replacen(
        "</properties>",
        r#"<entry><string>SchultzFeederSlot.banks</string><object><banks>
            <bank id="B1"><feeders><feeder id="BANKF" part-id="R0805-1K">
                <offsets units="Millimeters" x="20" y="15" z="0" rotation="0"/>
            </feeder></feeders></bank>
        </banks></object></entry></properties>"#,
        1,
    );
    fs::write(config.join("machine.xml"), machine).unwrap();
    let loaded = MachineConfiguration::load(config).unwrap();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let result = simulate(&job, &loaded).unwrap();
    let pose = result
        .operations
        .iter()
        .find_map(|operation| match operation {
            Operation::Pick {
                feeder_id: "F5",
                nominal_pose: Some(pose),
                ..
            } => Some(*pose),
            _ => None,
        });
    let pose = pose.expect("expected F5 slot pick");
    assert!((pose.x_mm - 30.0).abs() < 1e-9);
    assert!((pose.y_mm - 35.0).abs() < 1e-9);
    assert_eq!(pose.z_mm, -10.0);
}
