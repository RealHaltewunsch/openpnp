use std::time::Duration;

use openpnp::feeder::PhotonFeeder as SavedPhotonFeeder;
use openpnp::geometry::Pose;
use openpnp::photon::feeder::{
    FeederSearchState, IssueSeverity, PhotonFeederRuntime, PhotonProperties, feed_nozzle,
    feed_one_mm, find_all_feeders, find_by_hardware_id, find_by_slot_address, find_slot_address,
    initialize_if_needed, prepare_for_job, set_slot_address,
};
use openpnp::photon::protocol::{
    GetFeederAddress, GetFeederId, InitializeFeeder, MoveFeedForward, MoveFeedStatus,
};
use openpnp::photon::slots::{PhotonFeederSlots, Slot};

#[path = "support/photon.rs"]
mod support;

use support::{Responses, TestBus};

const HARDWARE_ID: &str = "00112233445566778899AABB";
const OTHER_HARDWARE_ID: &str = "445566778899AABBCCDDEEFF";
const FEEDER_ADDRESS: u8 = 5;

fn base_location() -> Pose {
    Pose {
        x_mm: 1.0,
        y_mm: 2.0,
        z_mm: 3.0,
        rotation_deg: 0.0,
    }
}

fn feeder_offset() -> Pose {
    Pose {
        x_mm: 1.0,
        y_mm: 1.0,
        z_mm: 0.0,
        rotation_deg: 45.0,
    }
}

fn runtime(hardware_id: Option<&str>) -> PhotonFeederRuntime {
    let mut feeder = PhotonFeederRuntime::new(hardware_id.map(str::to_owned));
    feeder.poll_interval = Duration::ZERO;
    feeder.move_while_feeding = false;
    feeder
}

fn configured_feeder() -> PhotonFeederRuntime {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    feeder.slot_address = Some(FEEDER_ADDRESS);
    feeder.part_pitch = 2;
    feeder
}

fn machine_xml(path: &std::path::Path, properties: &str) {
    let source = format!("<openpnp-machine><machine>{properties}</machine></openpnp-machine>");
    std::fs::write(path, source).expect("write machine xml");
}

#[test]
fn new_runtime_uses_java_defaults() {
    let feeder = PhotonFeederRuntime::new(Some(HARDWARE_ID.to_owned()));
    assert_eq!(feeder.hardware_id.as_deref(), Some(HARDWARE_ID));
    assert_eq!(feeder.part_pitch, 4);
    assert_eq!(feeder.slot_address, None);
    assert!(!feeder.initialized);
    assert_eq!(feeder.offset, None);
    assert!(feeder.move_while_feeding);
    assert_eq!(feeder.feed_options.as_str(), "Normal");
    assert_eq!(feeder.max_retries, 3);
    assert_eq!(feeder.poll_interval, Duration::from_millis(50));
    assert!(feeder.supports_feed_options());
    assert!(feeder.can_take_back_part());
    assert!(runtime(None).supports_feed_options());
}

#[test]
fn from_saved_copies_configuration_and_starts_uninitialized() {
    let saved = SavedPhotonFeeder::from_xml(&format!(
        r#"<feeder class="org.openpnp.machine.photon.PhotonFeeder" id="P1"
            hardwareId="{HARDWARE_ID}" partPitch="8" moveWhileFeeding="false" feed-options="SkipNext">
            <offset units="Millimeters" x="1" y="1" z="0" rotation="45"/>
        </feeder>"#
    ))
    .unwrap();
    let feeder = PhotonFeederRuntime::from_saved(&saved, 5);
    assert_eq!(feeder.hardware_id.as_deref(), Some(HARDWARE_ID));
    assert_eq!(feeder.part_pitch, 8);
    assert_eq!(feeder.slot_address, None);
    assert!(!feeder.initialized);
    assert_eq!(feeder.offset, Some(feeder_offset()));
    assert!(!feeder.move_while_feeding);
    assert_eq!(feeder.feed_options.as_str(), "SkipNext");
    assert_eq!(feeder.max_retries, 5);
    assert_eq!(feeder.poll_interval, Duration::from_millis(50));
    assert!(!feeder.can_take_back_part());
}

#[test]
fn display_name_matches_java_slot_suffix_behavior() {
    let unconfigured = runtime(None);
    assert_eq!(
        unconfigured.display_name("ignored"),
        "Unconfigured PhotonFeeder"
    );

    let mut feeder = runtime(Some(HARDWARE_ID));
    assert_eq!(
        feeder.display_name(HARDWARE_ID),
        format!("{HARDWARE_ID} (Slot: None)")
    );
    feeder.slot_address = Some(27);
    assert_eq!(
        feeder.display_name(HARDWARE_ID),
        format!("{HARDWARE_ID} (Slot: 27)")
    );
    assert_eq!(feeder.display_name("My Name"), "My Name (Slot: 27)");
}

#[test]
fn clean_saved_name_strips_all_slot_suffixes_and_trims() {
    assert_eq!(PhotonFeederRuntime::clean_saved_name("My Name"), "My Name");
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name("Test Name (Slot: 13)"),
        "Test Name"
    );
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name("Test Name (Slot: None)"),
        "Test Name"
    );
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name("Test Name (Slot: 13)"),
        "Test Name"
    );
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name("Test Name (Slot: No"),
        "Test Name (Slot: No"
    );
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name("Test Name "),
        "Test Name"
    );
    assert_eq!(
        PhotonFeederRuntime::clean_saved_name(
            "This (Slot: 1) Is (Slot: 2) A (Slot: 3) Weird (Slot: None) Test"
        ),
        "This  Is  A  Weird  Test"
    );

    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(13);
    let cleaned = PhotonFeederRuntime::clean_saved_name("Test Name (Slot: None)");
    assert_eq!(cleaned, "Test Name");
    assert_eq!(feeder.display_name(&cleaned), "Test Name (Slot: 13)");

    let malformed = PhotonFeederRuntime::clean_saved_name("Test Name (Slot: No");
    assert_eq!(
        feeder.display_name(&malformed),
        "Test Name (Slot: No (Slot: 13)"
    );
}

#[test]
fn is_enabled_requires_every_dependency() {
    let mut feeder = configured_feeder();
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let location = slots.slot_location(FEEDER_ADDRESS);
    assert!(feeder.is_enabled(true, true, location.as_ref()));
    assert!(!feeder.is_enabled(false, true, location.as_ref()));

    let mut no_hardware = configured_feeder();
    no_hardware.hardware_id = None;
    assert!(!no_hardware.is_enabled(true, true, location.as_ref()));

    assert!(!feeder.is_enabled(true, false, location.as_ref()));

    let mut no_address = configured_feeder();
    no_address.slot_address = None;
    assert!(!no_address.is_enabled(true, true, location.as_ref()));

    let mut no_offset = configured_feeder();
    no_offset.offset = None;
    assert!(!no_offset.is_enabled(true, true, location.as_ref()));

    assert!(!feeder.is_enabled(true, true, None));

    // A configured slot without a location must disable the feeder too.
    let mut empty_slots = PhotonFeederSlots::default();
    let missing = empty_slots.get_slot(FEEDER_ADDRESS).location;
    assert!(missing.is_none());
    assert!(!feeder.is_enabled(true, true, missing.as_ref()));

    feeder.part_pitch = 4;
    assert!(feeder.is_enabled(true, true, location.as_ref()));
}

#[test]
fn pick_location_errors_and_offset_rotation() {
    let mut slots = PhotonFeederSlots::default();
    let mut feeder = configured_feeder();
    feeder.slot_address = None;
    let error = feeder.pick_location(&mut slots).unwrap_err();
    assert!(format!("{error:#}").contains("has no address"), "{error:#}");

    feeder.slot_address = Some(FEEDER_ADDRESS);
    let error = feeder.pick_location(&mut slots).unwrap_err();
    assert!(
        format!("{error:#}").contains("has no location configured"),
        "{error:#}"
    );

    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    feeder.offset = None;
    let error = feeder.pick_location(&mut slots).unwrap_err();
    assert!(
        format!("{error:#}").contains("has no location offset"),
        "{error:#}"
    );

    feeder.offset = Some(feeder_offset());
    let pose = feeder.pick_location(&mut slots).unwrap();
    assert!((pose.x_mm - 2.0).abs() < 1e-9);
    assert!((pose.y_mm - 3.0).abs() < 1e-9);
    assert!((pose.z_mm - 3.0).abs() < 1e-9);
    assert!((pose.rotation_deg - 45.0).abs() < 1e-9);
}

#[test]
fn find_issues_reports_missing_slot_and_offset() {
    let mut slots = PhotonFeederSlots::default();
    let mut feeder = configured_feeder();
    feeder.hardware_id = None;
    assert!(feeder.find_issues(&mut slots).is_empty());

    let mut feeder = configured_feeder();
    feeder.offset = Some(feeder_offset());
    let issues = feeder.find_issues(&mut slots);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].message, "Feeder slot has no configured location");
    assert_eq!(issues[0].severity, IssueSeverity::Error);

    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    feeder.offset = None;
    let issues = feeder.find_issues(&mut slots);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].message, "Feeder has no configured offset");
    assert_eq!(issues[0].severity, IssueSeverity::Error);

    let mut empty = PhotonFeederSlots::default();
    let issues = feeder.find_issues(&mut empty);
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].message, "Feeder slot has no configured location");
    assert_eq!(issues[1].message, "Feeder has no configured offset");
}

#[test]
fn find_helpers_and_slot_assignment_clear_conflicts() {
    let mut feeders = vec![
        runtime(Some(HARDWARE_ID)),
        runtime(Some(OTHER_HARDWARE_ID)),
        runtime(None),
    ];
    assert_eq!(find_by_hardware_id(&feeders, Some(HARDWARE_ID)), Some(0));
    assert_eq!(
        find_by_hardware_id(&feeders, Some(OTHER_HARDWARE_ID)),
        Some(1)
    );
    assert_eq!(find_by_hardware_id(&feeders, None), Some(2));
    assert_eq!(find_by_hardware_id(&feeders, Some("missing")), None);

    feeders[0].slot_address = Some(1);
    feeders[0].initialized = true;
    feeders[1].slot_address = Some(2);
    feeders[1].initialized = true;
    assert_eq!(find_by_slot_address(&feeders, 1), Some(0));
    assert_eq!(find_by_slot_address(&feeders, 2), Some(1));
    assert_eq!(find_by_slot_address(&feeders, 3), None);

    set_slot_address(&mut feeders, 1, Some(1));
    assert_eq!(feeders[1].slot_address, Some(1));
    assert_eq!(feeders[0].slot_address, None);
    assert!(!feeders[0].initialized);
    set_slot_address(&mut feeders, 1, None);
    assert_eq!(feeders[1].slot_address, None);
}

#[test]
fn prepare_for_job_finds_feeder_address_and_initializes() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(FEEDER_ADDRESS));
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();

    assert_eq!(feeders[0].slot_address, Some(FEEDER_ADDRESS));
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_initializes_if_slot_address_is_set() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();

    assert_eq!(feeders[0].slot_address, Some(FEEDER_ADDRESS));
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_does_not_initialize_if_slot_cannot_be_found() {
    let mut feeders = vec![runtime(Some(HARDWARE_ID))];
    let mut slots = PhotonFeederSlots::default();
    let mut bus = TestBus::new();
    let command = GetFeederAddress::new(HARDWARE_ID);
    bus.when(&command).timeout();

    let error = prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to find and initialize the feeder"
    );
    assert!(!feeders[0].initialized);
    assert_eq!(feeders[0].slot_address, None);

    let mut verification = bus.verify(&command).unwrap();
    for _ in 0..feeders[0].max_retries {
        verification.then(&command).unwrap();
    }
    verification.nothing_else_sent().unwrap();
}

#[test]
fn prepare_for_job_finds_feeder_again_if_lost_to_timeout() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(11, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .timeout();
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();

    assert_eq!(feeders[0].slot_address, Some(11));
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_wrong_uuid_creates_new_feeder() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(11, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(
            responses
                .errors
                .wrong_feeder_uuid(FEEDER_ADDRESS, OTHER_HARDWARE_ID),
        );
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();

    assert_eq!(feeders[0].slot_address, Some(11));
    assert!(feeders[0].initialized);
    assert_eq!(feeders.len(), 2);
    let other_index = find_by_hardware_id(&feeders, Some(OTHER_HARDWARE_ID)).unwrap();
    assert_ne!(other_index, 0);
    assert!(!feeders[other_index].initialized);
    assert_eq!(feeders[other_index].slot_address, Some(FEEDER_ADDRESS));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_wrong_uuid_reuses_existing_feeder() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.offset = Some(feeder_offset());
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let other = runtime(Some(OTHER_HARDWARE_ID));
    let mut feeders = vec![feeder, other];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(11, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(
            responses
                .errors
                .wrong_feeder_uuid(FEEDER_ADDRESS, OTHER_HARDWARE_ID),
        );
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();

    assert_eq!(feeders[0].slot_address, Some(11));
    assert!(feeders[0].initialized);
    assert_eq!(feeders.len(), 2);
    assert_eq!(
        find_by_hardware_id(&feeders, Some(OTHER_HARDWARE_ID)),
        Some(1)
    );
    assert!(!feeders[1].initialized);
    assert_eq!(feeders[1].slot_address, Some(FEEDER_ADDRESS));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_errors_if_new_slot_has_no_location() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .timeout();
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));

    let error = prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap_err();
    assert!(
        format!("{error:#}").contains("The slot at address 11 has no location configured."),
        "{error:#}"
    );
    assert!(feeders[0].initialized);
    assert_eq!(feeders[0].slot_address, Some(11));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_errors_if_feeder_has_no_offset() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(FEEDER_ADDRESS);
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));

    let error = prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap_err();
    assert!(
        format!("{error:#}").contains("has no location offset"),
        "{error:#}"
    );
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_errors_after_one_retry() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(FEEDER_ADDRESS);
    feeder.max_retries = 1;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.errors.wrong_feeder_uuid(11, HARDWARE_ID));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.errors.wrong_feeder_uuid(12, HARDWARE_ID));

    let error = prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to find and initialize the feeder"
    );
    assert_eq!(feeders[0].slot_address, Some(12));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn prepare_for_job_errors_after_no_retries() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(FEEDER_ADDRESS);
    feeder.max_retries = 0;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.errors.wrong_feeder_uuid(11, HARDWARE_ID));

    let error = prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to find and initialize the feeder"
    );
    assert_eq!(feeders[0].slot_address, Some(11));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn initialize_if_needed_noops_when_initialized_or_without_slot() {
    let mut feeders = vec![runtime(Some(HARDWARE_ID))];
    let mut bus = TestBus::new();
    initialize_if_needed(&mut feeders, 0, &mut bus).unwrap();
    feeders[0].slot_address = Some(FEEDER_ADDRESS);
    feeders[0].initialized = true;
    initialize_if_needed(&mut feeders, 0, &mut bus).unwrap();
    bus.verify_nothing_sent().unwrap();
}

#[test]
fn find_slot_address_forces_find_and_clears_on_timeout() {
    let mut feeders = vec![runtime(Some(HARDWARE_ID))];
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let command = GetFeederAddress::new(HARDWARE_ID);
    bus.when(&command)
        .reply(responses.get_feeder_address.ok(FEEDER_ADDRESS));
    find_slot_address(&mut feeders, 0, &mut bus).unwrap();
    assert_eq!(feeders[0].slot_address, Some(FEEDER_ADDRESS));
    bus.when(&command)
        .reply(responses.get_feeder_address.ok(11));
    find_slot_address(&mut feeders, 0, &mut bus).unwrap();
    assert_eq!(feeders[0].slot_address, Some(11));
    bus.verify_in_mocked_order().unwrap();

    let mut feeders = vec![configured_feeder()];
    let mut bus = TestBus::new();
    bus.when(&command).timeout();
    find_slot_address(&mut feeders, 0, &mut bus).unwrap();
    assert_eq!(feeders[0].slot_address, None);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_moves_part_forward_by_pitch() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20))
        .reply(responses.move_feed_forward.ok(FEEDER_ADDRESS, 0));
    bus.when(&MoveFeedStatus::new(FEEDER_ADDRESS))
        .reply(responses.move_feed_status.ok(FEEDER_ADDRESS));

    let mut moved_while_feeding = false;
    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || {
        moved_while_feeding = true;
        Ok(())
    })
    .unwrap();

    assert!(!moved_while_feeding);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_calls_move_while_feeding_callback_once() {
    let mut feeder = configured_feeder();
    feeder.move_while_feeding = true;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20))
        .reply(responses.move_feed_forward.ok(FEEDER_ADDRESS, 0));
    bus.when(&MoveFeedStatus::new(FEEDER_ADDRESS))
        .reply(responses.move_feed_status.ok(FEEDER_ADDRESS));

    let mut calls = 0;
    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || {
        calls += 1;
        Ok(())
    })
    .unwrap();

    assert_eq!(calls, 1);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_honors_skip_next_and_disable_without_bus_calls() {
    let mut feeder = configured_feeder();
    feeder.feed_options = openpnp::feeder::FeedOptions::SkipNext;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();

    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap();
    assert_eq!(feeders[0].feed_options.as_str(), "Normal");
    bus.verify_nothing_sent().unwrap();

    feeders[0].feed_options = openpnp::feeder::FeedOptions::Disable;
    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap();
    assert_eq!(feeders[0].feed_options.as_str(), "Disable");
    bus.verify_nothing_sent().unwrap();
}

#[test]
fn take_back_part_sets_skip_next() {
    let mut feeder = configured_feeder();
    feeder.take_back_part();
    assert_eq!(feeder.feed_options.as_str(), "SkipNext");
    assert!(!feeder.can_take_back_part());
}

#[test]
fn feed_one_mm_moves_one_millimeter() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 10))
        .reply(responses.move_feed_forward.ok(FEEDER_ADDRESS, 0));
    bus.when(&MoveFeedStatus::new(FEEDER_ADDRESS))
        .reply(responses.move_feed_status.ok(FEEDER_ADDRESS));

    feed_one_mm(&mut feeders, 0, &mut bus, &mut slots).unwrap();
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_initializes_if_uninitialized_error_is_returned() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    slots.set_slot_location(11, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20)).reply(
        responses
            .errors
            .uninitialized_feeder(FEEDER_ADDRESS, HARDWARE_ID),
    );
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(11, 20))
        .reply(responses.move_feed_forward.ok(11, 0));
    bus.when(&MoveFeedStatus::new(11))
        .reply(responses.move_feed_status.ok(11));

    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap();

    assert_eq!(feeders[0].slot_address, Some(11));
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_throws_after_one_retry() {
    let mut feeder = configured_feeder();
    feeder.max_retries = 1;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let initialize = InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID);
    let get_address = GetFeederAddress::new(HARDWARE_ID);
    let move_forward = MoveFeedForward::new(FEEDER_ADDRESS, 20);
    bus.when(&initialize)
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&get_address)
        .reply(responses.get_feeder_address.ok(FEEDER_ADDRESS));
    bus.when(&move_forward).timeout();

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feed command timed out");
    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feed command timed out");

    let mut verification = bus.verify(&initialize).unwrap();
    verification.then(&move_forward).unwrap();
    verification.then(&get_address).unwrap();
    verification.then(&initialize).unwrap();
    verification.then(&move_forward).unwrap();
    verification.nothing_else_sent().unwrap();
}

#[test]
fn feed_throws_after_no_retries() {
    let mut feeder = configured_feeder();
    feeder.max_retries = 0;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20))
        .timeout();

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feed command timed out");
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_throws_when_feeder_cannot_be_initialized() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(FEEDER_ADDRESS);
    feeder.part_pitch = 2;
    feeder.max_retries = 1;
    let mut feeders = vec![feeder];
    let mut slots = PhotonFeederSlots::default();
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let initialize = InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID);
    let get_address = GetFeederAddress::new(HARDWARE_ID);
    bus.when(&initialize).timeout();
    bus.when(&get_address)
        .reply(responses.get_feeder_address.ok(FEEDER_ADDRESS));

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to feed for an unknown reason. Is the feeder inserted?"
    );

    let mut verification = bus.verify(&initialize).unwrap();
    verification.then(&get_address).unwrap();
    verification.then(&initialize).unwrap();
    verification.nothing_else_sent().unwrap();
}

#[test]
fn feed_throws_if_feed_times_out() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20))
        .timeout();

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feed command timed out");
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_checks_status_at_least_three_times_before_failing() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let initialize = InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID);
    let move_forward = MoveFeedForward::new(FEEDER_ADDRESS, 20);
    let status = MoveFeedStatus::new(FEEDER_ADDRESS);
    bus.when(&initialize)
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&move_forward)
        .reply(responses.move_feed_forward.ok(FEEDER_ADDRESS, 0));
    bus.when(&status).timeout();

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Feeder timed out when we requested a feed status update."
    );

    let mut verification = bus.verify(&initialize).unwrap();
    verification.then(&move_forward).unwrap();
    let mut count = 0;
    while verification.has_more() {
        verification.then(&status).unwrap();
        count += 1;
    }
    assert!(count >= 3, "expected at least 3 status polls, got {count}");
    verification.nothing_else_sent().unwrap();
}

#[test]
fn feed_fails_if_motor_could_not_reach_destination() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20))
        .reply(responses.move_feed_forward.ok(FEEDER_ADDRESS, 0));
    bus.when(&MoveFeedStatus::new(FEEDER_ADDRESS))
        .reply(responses.errors.could_not_reach(FEEDER_ADDRESS));

    let error = feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feeder could not reach its destination.");
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn feed_initializes_on_uninitialized_feeder_status() {
    let mut feeders = vec![configured_feeder()];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    slots.set_slot_location(11, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    bus.when(&InitializeFeeder::new(FEEDER_ADDRESS, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(FEEDER_ADDRESS, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(FEEDER_ADDRESS, 20)).reply(
        responses
            .errors
            .uninitialized_feeder(FEEDER_ADDRESS, OTHER_HARDWARE_ID),
    );
    bus.when(&GetFeederAddress::new(HARDWARE_ID))
        .reply(responses.get_feeder_address.ok(11));
    bus.when(&InitializeFeeder::new(11, HARDWARE_ID))
        .reply(responses.initialize_feeder.ok(11, HARDWARE_ID));
    bus.when(&MoveFeedForward::new(11, 20))
        .reply(responses.move_feed_forward.ok(11, 0));
    bus.when(&MoveFeedStatus::new(11))
        .reply(responses.move_feed_status.ok(11));

    feed_nozzle(&mut feeders, 0, &mut bus, &mut slots, || Ok(())).unwrap();

    assert_eq!(feeders[0].slot_address, Some(11));
    assert!(feeders[0].initialized);
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn two_feeders_cannot_have_the_same_address() {
    let mut feeder_a = runtime(Some("445566778899AABBCCDDEEFF"));
    feeder_a.offset = Some(feeder_offset());
    feeder_a.slot_address = Some(1);
    let mut feeder_b = runtime(Some("FFEEDDCCBBAA998877665544"));
    feeder_b.offset = Some(feeder_offset());
    feeder_b.slot_address = Some(2);
    feeder_b.part_pitch = 2;
    let mut feeders = vec![feeder_a, feeder_b];
    let mut slots = PhotonFeederSlots::default();
    slots.set_slot_location(1, Some(base_location()));
    slots.set_slot_location(2, Some(base_location()));
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let hardware_b = "FFEEDDCCBBAA998877665544";
    bus.when(&InitializeFeeder::new(1, "445566778899AABBCCDDEEFF"))
        .reply(responses.initialize_feeder.ok(1, HARDWARE_ID));
    bus.when(&InitializeFeeder::new(2, hardware_b))
        .reply(responses.initialize_feeder.ok(2, hardware_b));
    let move_slot2 = MoveFeedForward::new(2, 20);
    bus.when(&move_slot2).timeout();
    bus.when(&GetFeederAddress::new(hardware_b))
        .reply(responses.get_feeder_address.ok(1));
    bus.when(&InitializeFeeder::new(1, hardware_b))
        .reply(responses.initialize_feeder.ok(1, hardware_b));
    bus.when(&MoveFeedForward::new(1, 20))
        .reply(responses.move_feed_forward.ok(1, 0));
    bus.when(&MoveFeedStatus::new(1))
        .reply(responses.move_feed_status.ok(1));

    prepare_for_job(&mut feeders, 0, &mut bus, &mut slots).unwrap();
    prepare_for_job(&mut feeders, 1, &mut bus, &mut slots).unwrap();

    let error = feed_nozzle(&mut feeders, 1, &mut bus, &mut slots, || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "Feed command timed out");

    feed_nozzle(&mut feeders, 1, &mut bus, &mut slots, || Ok(())).unwrap();

    assert!(!feeders[0].initialized);
    assert_eq!(feeders[0].slot_address, None);
    assert!(feeders[1].initialized);
    assert_eq!(feeders[1].slot_address, Some(1));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn find_all_feeders_uses_max_address_and_reports_progress() {
    let mut feeders = Vec::new();
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let mut uuids = Vec::new();
    for address in 1..=5u8 {
        let uuid = format!("{address:024X}");
        bus.when(&GetFeederId::new(address))
            .reply(responses.get_feeder_id.ok(address, &uuid));
        uuids.push(uuid);
    }
    let mut progress = Vec::new();
    find_all_feeders(&mut feeders, &mut bus, 5, |address, state| {
        progress.push((address, state));
    })
    .unwrap();

    assert_eq!(feeders.len(), 5);
    for (index, uuid) in uuids.iter().enumerate() {
        let address = (index + 1) as u8;
        let by_uuid = find_by_hardware_id(&feeders, Some(uuid)).unwrap();
        let by_address = find_by_slot_address(&feeders, address).unwrap();
        assert_eq!(by_uuid, by_address);
        assert_eq!(feeders[by_uuid].slot_address, Some(address));
        assert_eq!(
            feeders[by_address].hardware_id.as_deref(),
            Some(uuid.as_str())
        );
        assert_eq!(feeders[by_uuid].part_pitch, 4);
    }
    assert_eq!(progress.len(), 10);
    for address in 1..=5u8 {
        let base = usize::from(address - 1) * 2;
        assert_eq!(progress[base], (address, FeederSearchState::Searching));
        assert_eq!(progress[base + 1], (address, FeederSearchState::Found));
    }
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn find_all_feeders_finds_new_and_existing_feeders() {
    let mut existing = runtime(Some(HARDWARE_ID));
    existing.slot_address = Some(1);
    let mut feeders = vec![existing];
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let new_uuid = "FFEEDDCCBBAA998877665544";
    bus.when(&GetFeederId::new(1))
        .reply(responses.get_feeder_id.ok(1, new_uuid));
    bus.when(&GetFeederId::new(2))
        .reply(responses.get_feeder_id.ok(2, HARDWARE_ID));
    for address in 3..=5u8 {
        bus.when(&GetFeederId::new(address)).timeout();
    }

    find_all_feeders(&mut feeders, &mut bus, 5, |_, _| {}).unwrap();

    assert_eq!(feeders.len(), 2);
    assert_eq!(feeders[0].slot_address, Some(2));
    assert_eq!(
        feeders[0].display_name(HARDWARE_ID),
        format!("{HARDWARE_ID} (Slot: 2)")
    );
    let new_index = find_by_hardware_id(&feeders, Some(new_uuid)).unwrap();
    assert_eq!(new_index, 1);
    assert_eq!(feeders[new_index].slot_address, Some(1));
    assert_eq!(
        feeders[new_index].display_name(new_uuid),
        format!("{new_uuid} (Slot: 1)")
    );
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn find_all_feeders_fills_null_hardware_id_feeders_before_creating_new_ones() {
    let feeders_existing = runtime(None);
    let mut feeders = vec![feeders_existing];
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let new_uuid = "FFEEDDCCBBAA998877665544";
    bus.when(&GetFeederId::new(1))
        .reply(responses.get_feeder_id.ok(1, HARDWARE_ID));
    bus.when(&GetFeederId::new(2))
        .reply(responses.get_feeder_id.ok(2, new_uuid));

    find_all_feeders(&mut feeders, &mut bus, 2, |_, _| {}).unwrap();

    assert_eq!(feeders.len(), 2);
    assert_eq!(feeders[0].slot_address, Some(1));
    assert_eq!(feeders[0].hardware_id.as_deref(), Some(HARDWARE_ID));
    assert_eq!(
        feeders[0].display_name(HARDWARE_ID),
        format!("{HARDWARE_ID} (Slot: 1)")
    );
    let new_index = find_by_hardware_id(&feeders, Some(new_uuid)).unwrap();
    assert_eq!(feeders[new_index].slot_address, Some(2));
    assert_eq!(feeders[new_index].hardware_id.as_deref(), Some(new_uuid));
    assert_eq!(
        feeders[new_index].display_name(new_uuid),
        format!("{new_uuid} (Slot: 2)")
    );
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn find_all_feeders_removes_address_on_timeout() {
    let mut feeder = runtime(Some(HARDWARE_ID));
    feeder.slot_address = Some(1);
    feeder.initialized = true;
    let mut feeders = vec![feeder];
    let mut bus = TestBus::new();
    for address in 1..=5u8 {
        bus.when(&GetFeederId::new(address)).timeout();
    }
    let mut states = Vec::new();
    find_all_feeders(&mut feeders, &mut bus, 5, |_, state| states.push(state)).unwrap();
    assert_eq!(feeders[0].slot_address, None);
    assert!(!feeders[0].initialized);
    assert!(states.contains(&FeederSearchState::Missing));
    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn slots_are_created_on_demand_and_loaded_from_machine_xml() {
    let mut slots = PhotonFeederSlots::default();
    let slot = slots.get_slot(FEEDER_ADDRESS);
    assert_eq!(slot.address, FEEDER_ADDRESS);
    assert_eq!(slot.location, None);
    assert_eq!(slot.identifier(), format!("PHOTON-SLOT-{FEEDER_ADDRESS}"));
    assert_eq!(
        Slot {
            address: 5,
            location: None,
        }
        .identifier(),
        "PHOTON-SLOT-5"
    );
    slots.set_slot_location(FEEDER_ADDRESS, Some(base_location()));
    assert_eq!(
        slots.slot(FEEDER_ADDRESS).unwrap().location,
        Some(base_location())
    );
    assert_eq!(slots.slot_location(FEEDER_ADDRESS), Some(base_location()));
    assert_eq!(slots.slots().count(), 1);

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    machine_xml(
        &path,
        r#"<properties>
            <entry>
                <string>PhotonFeeder.FeederSlots</string>
                <object class="org.openpnp.machine.photon.PhotonFeederSlots">
                    <slots>
                        <slot address="7">
                            <location units="Millimeters" x="10" y="20" z="-3" rotation="90"/>
                        </slot>
                        <slot address="8"/>
                    </slots>
                </object>
            </entry>
        </properties>"#,
    );
    let loaded = PhotonFeederSlots::from_machine_xml(&path).unwrap();
    assert_eq!(loaded.slots().count(), 2);
    assert_eq!(
        loaded.slot_location(7),
        Some(Pose {
            x_mm: 10.0,
            y_mm: 20.0,
            z_mm: -3.0,
            rotation_deg: 90.0,
        })
    );
    assert_eq!(loaded.slot(8).unwrap().location, None);
    assert_eq!(loaded.slot_location(9), None);

    machine_xml(&path, "");
    let empty = PhotonFeederSlots::from_machine_xml(&path).unwrap();
    assert_eq!(empty.slots().count(), 0);
}

#[test]
fn slots_reject_duplicates_and_invalid_locations() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    machine_xml(
        &path,
        r#"<properties><entry><string>PhotonFeeder.FeederSlots</string>
            <object class="org.openpnp.machine.photon.PhotonFeederSlots"><slots>
                <slot address="1"/><slot address="1"/>
            </slots></object></entry></properties>"#,
    );
    let error = PhotonFeederSlots::from_machine_xml(&path).unwrap_err();
    assert!(
        format!("{error:#}").contains("duplicate Photon slot address 1"),
        "{error:#}"
    );

    machine_xml(
        &path,
        r#"<properties><entry><string>PhotonFeeder.FeederSlots</string>
            <object class="org.openpnp.machine.photon.PhotonFeederSlots"><slots>
                <slot address="1"><location units="Millimeters" x="NaN" y="0" z="0" rotation="0"/></slot>
            </slots></object></entry></properties>"#,
    );
    let error = PhotonFeederSlots::from_machine_xml(&path).unwrap_err();
    assert!(format!("{error:#}").contains("finite"), "{error:#}");

    machine_xml(
        &path,
        r#"<properties><entry><string>PhotonFeeder.FeederSlots</string>
            <object class="org.openpnp.machine.photon.PhotonFeederSlots"><slots>
                <slot address="wide"/>
            </slots></object></entry></properties>"#,
    );
    let error = PhotonFeederSlots::from_machine_xml(&path).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid Photon slot address"),
        "{error:#}"
    );
}

#[test]
fn properties_default_and_parse_machine_values() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine.xml");
    machine_xml(&path, "");
    let mut properties = PhotonProperties::from_machine_xml(&path).unwrap();
    assert_eq!(properties.feeder_communication_max_retry(), 3);
    assert_eq!(properties.max_feeder_address(), 50);
    assert!(properties.slots().slot(5).is_none());
    properties
        .slots_mut()
        .set_slot_location(5, Some(base_location()));
    assert_eq!(properties.slots().slot_location(5), Some(base_location()));
    properties.set_feeder_communication_max_retry(7);
    properties.set_max_feeder_address(12);
    assert_eq!(properties.feeder_communication_max_retry(), 7);
    assert_eq!(properties.max_feeder_address(), 12);

    machine_xml(
        &path,
        r#"<properties>
            <entry><string>PhotonFeeder.FeederCommunicationMaxRetry</string>
                <object class="java.lang.Integer">4</object></entry>
            <entry><string>PhotonFeeder.MaxFeederAddress</string>
                <object class="java.lang.Integer">9</object></entry>
            <entry><string>PhotonFeeder.FeederSlots</string>
                <object class="org.openpnp.machine.photon.PhotonFeederSlots"><slots>
                    <slot address="3"><location units="Millimeters" x="1" y="2" z="0" rotation="0"/></slot>
                </slots></object></entry>
        </properties>"#,
    );
    let properties = PhotonProperties::from_machine_xml(&path).unwrap();
    assert_eq!(properties.feeder_communication_max_retry(), 4);
    assert_eq!(properties.max_feeder_address(), 9);
    assert_eq!(
        properties.slots().slot_location(3),
        Some(Pose {
            x_mm: 1.0,
            y_mm: 2.0,
            z_mm: 0.0,
            rotation_deg: 0.0,
        })
    );

    machine_xml(
        &path,
        r#"<properties><entry><string>PhotonFeeder.MaxFeederAddress</string>
            <object class="java.lang.Integer">many</object></entry></properties>"#,
    );
    let error = PhotonProperties::from_machine_xml(&path).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid integer"),
        "{error:#}"
    );

    machine_xml(
        &path,
        r#"<properties><entry><string>PhotonFeeder.MaxFeederAddress</string>
            <object class="java.lang.Integer">999</object></entry></properties>"#,
    );
    let error = PhotonProperties::from_machine_xml(&path).unwrap_err();
    assert!(
        format!("{error:#}").contains("between 0 and 255"),
        "{error:#}"
    );
}
