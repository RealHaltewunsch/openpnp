use std::{fs, path::Path};

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{JobOrderHint, JobPlannerStrategy, ReferencePnpJobProcessor};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(processor: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                {processor}
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn parses_full_reference_job_processor_and_planner() {
    let processor = ReferencePnpJobProcessor::from_xml(
        r#"<pnp-job-processor class="org.openpnp.machine.reference.ReferencePnpJobProcessor"
            job-order="PickPlaceLocation" max-vision-retries="4" max-placement-retries="7"
            feeder-fault-limit="2" feeder-fault-window-size="9"
            stepping-to-next-motion="false" optimize-multiple-nozzles="false"
            allow-immediate-nozzle-tip-calibration="true" fiducial-level="3"
            pre-rotate-all-nozzles="false">
            <planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner"
                strategy="FullyAsPlanned"/>
            <future-element keep="true"/>
        </pnp-job-processor>"#,
    )
    .unwrap();
    assert_eq!(
        processor.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferencePnpJobProcessor")
    );
    assert_eq!(processor.job_order, JobOrderHint::PickPlaceLocation);
    assert_eq!(processor.max_vision_retries, 4);
    assert_eq!(processor.max_placement_retries, 7);
    assert_eq!(processor.feeder_fault_limit, 2);
    assert_eq!(processor.feeder_fault_window_size, 9);
    assert!(!processor.stepping_to_next_motion);
    assert!(!processor.optimize_multiple_nozzles);
    assert!(processor.allow_immediate_nozzle_tip_calibration);
    assert_eq!(processor.fiducial_level, 3);
    assert!(!processor.pre_rotate_all_nozzles);
    let planner = processor.planner.as_ref().unwrap();
    assert_eq!(
        planner.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner")
    );
    assert_eq!(planner.strategy, JobPlannerStrategy::FullyAsPlanned);
}

#[test]
fn applies_java_defaults_and_reads_legacy_camel_case_fields() {
    let defaults = ReferencePnpJobProcessor::from_xml("<pnp-job-processor/>").unwrap();
    assert_eq!(defaults.class_name, None);
    assert_eq!(defaults.job_order, JobOrderHint::NozzleTips);
    assert_eq!(defaults.max_vision_retries, 3);
    assert_eq!(defaults.max_placement_retries, 5);
    assert_eq!(defaults.feeder_fault_limit, 3);
    assert_eq!(defaults.feeder_fault_window_size, 6);
    assert!(defaults.stepping_to_next_motion);
    assert!(defaults.optimize_multiple_nozzles);
    assert!(!defaults.allow_immediate_nozzle_tip_calibration);
    assert_eq!(defaults.fiducial_level, 1);
    assert!(defaults.pre_rotate_all_nozzles);
    assert_eq!(defaults.planner, None);

    let legacy = ReferencePnpJobProcessor::from_xml(
        r#"<pnp-job-processor jobOrder="BoardPart" maxVisionRetries="2"
            maxPlacementRetries="6" feederFaultLimit="4" feederFaultWindowSize="8"
            steppingToNextMotion="false" optimizeMultipleNozzles="false"
            allowImmediateNozzleTipCalibration="true" fiducialLevel="2"
            preRotateAllNozzles="false">
            <planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$TrivialPnpJobPlanner"/>
        </pnp-job-processor>"#,
    )
    .unwrap();
    assert_eq!(legacy.job_order, JobOrderHint::BoardPart);
    assert_eq!(legacy.max_vision_retries, 2);
    assert_eq!(legacy.max_placement_retries, 6);
    assert_eq!(legacy.feeder_fault_limit, 4);
    assert_eq!(legacy.feeder_fault_window_size, 8);
    assert!(!legacy.stepping_to_next_motion);
    assert!(!legacy.optimize_multiple_nozzles);
    assert!(legacy.allow_immediate_nozzle_tip_calibration);
    assert_eq!(legacy.fiducial_level, 2);
    assert!(!legacy.pre_rotate_all_nozzles);
    assert_eq!(
        legacy.planner.as_ref().unwrap().strategy,
        JobPlannerStrategy::Minimize
    );
}

#[test]
fn loads_saved_sample_and_job_processor_fixture_configurations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        config.join("machine.xml"),
    )
    .unwrap();
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            config.join(file),
        )
        .unwrap();
    }
    let configuration = Configuration::load(config).unwrap();
    let processor = configuration.job_processor().unwrap();
    assert_eq!(processor.job_order, JobOrderHint::PartHeight);
    assert_eq!(processor.max_vision_retries, 3);
    assert_eq!(
        processor.planner.as_ref().unwrap().class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner")
    );
    assert_eq!(
        processor.planner.as_ref().unwrap().strategy,
        JobPlannerStrategy::Minimize
    );

    let fixture = root.join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(&fixture).unwrap();
    let processor = configuration.job_processor().unwrap();
    assert_eq!(processor.job_order, JobOrderHint::NozzleTips);
    assert!(processor.stepping_to_next_motion);
    assert!(processor.optimize_multiple_nozzles);
    assert!(!processor.allow_immediate_nozzle_tip_calibration);
    assert_eq!(processor.fiducial_level, 1);
    assert!(processor.pre_rotate_all_nozzles);
}

#[test]
fn rejects_malformed_job_processor_configuration() {
    let cases = [
        (
            r#"<pnp-job-processor job-order="Sideways"/>"#,
            "invalid job-order",
        ),
        (
            r#"<pnp-job-processor max-vision-retries="many"/>"#,
            "invalid max-vision-retries",
        ),
        (
            r#"<pnp-job-processor max-placement-retries="-1"/>"#,
            "must not be negative",
        ),
        (
            r#"<pnp-job-processor stepping-to-next-motion="maybe"/>"#,
            "invalid stepping-to-next-motion",
        ),
        (
            r#"<pnp-job-processor fiducial-level="-2"/>"#,
            "fiducial-level must not be negative",
        ),
        (
            r#"<pnp-job-processor><planner strategy="Fastest"/></pnp-job-processor>"#,
            "invalid planner strategy",
        ),
    ];
    for (source, message) in cases {
        let error = ReferencePnpJobProcessor::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn machine_configuration_reads_one_processor_and_rejects_duplicates() {
    let directory = tempfile::tempdir().unwrap();
    write_minimal(
        directory.path(),
        &minimal_machine(r#"<pnp-job-processor job-order="Unsorted" max-vision-retries="1"/>"#),
    );
    let configuration = Configuration::load(directory.path()).unwrap();
    let processor = configuration.job_processor().unwrap();
    assert_eq!(processor.job_order, JobOrderHint::Unsorted);
    assert_eq!(processor.max_vision_retries, 1);

    let directory = tempfile::tempdir().unwrap();
    write_minimal(
        directory.path(),
        &minimal_machine(r#"<pnp-job-processor/><pnp-job-processor job-order="Part"/>"#),
    );
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate pnp-job-processor"));

    let directory = tempfile::tempdir().unwrap();
    write_minimal(
        directory.path(),
        &minimal_machine(r#"<pnp-job-processor job-order="Bad"/>"#),
    );
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("pnp job processor"));
    assert!(message.contains("invalid job-order"));
}
