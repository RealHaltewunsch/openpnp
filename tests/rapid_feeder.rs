use std::{fs, path::Path};

use openpnp::{
    feeder::RapidFeeder,
    job::{JobPlan, load_job},
    machine::MachineConfiguration,
    routes::FeederActuation,
    runtime::{JobRun, PreviewEvent, PreviewOptions, RunState},
    simulation::{Operation, OwnedOperation, simulate},
};

fn sample_fixture() -> (tempfile::TempDir, JobPlan) {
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
    let machine =
        fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
            .unwrap();
    fs::write(config.join("machine.xml"), machine).unwrap();
    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    (directory, job)
}

const DRIVER_ID: &str = "DRV165852d288e966d4";

fn actuator(id: &str, value_type: &str) -> String {
    format!(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="{id}" name="RAPIDFEEDER" value-type="{value_type}" driver-id="{DRIVER_ID}" index="2"/>"#
    )
}

fn rapid_machine(
    head_actuator: Option<&str>,
    machine_actuator: Option<&str>,
    command: &str,
) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut xml =
        fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
            .unwrap();
    xml = xml.replace(
        r#"org.openpnp.machine.reference.feeder.ReferenceStripFeeder""#,
        r#"org.openpnp.machine.rapidplacer.RapidFeeder""#,
    );
    if let Some(actuator) = head_actuator {
        xml = xml.replacen(
            "\n            <actuators>\n",
            &format!("\n            <actuators>\n               {actuator}\n"),
            1,
        );
    }
    if let Some(actuator) = machine_actuator {
        xml = xml.replacen(
            "\n      <actuators>\n",
            &format!("\n      <actuators>\n         {actuator}\n"),
            1,
        );
    }
    xml = xml.replacen(
        "</driver>",
        &format!(
            "<command type=\"ACTUATE_STRING_COMMAND\" head-mountable-id=\"*\"><text>{command}</text></command></driver>"
        ),
        1,
    );
    xml
}

fn write_machine(directory: &Path, xml: &str) {
    fs::write(directory.join("machine.xml"), xml).unwrap();
}

fn rapid_preview(
    head_actuator: Option<&str>,
    machine_actuator: Option<&str>,
    command: &str,
) -> (tempfile::TempDir, JobPlan) {
    let (directory, job) = sample_fixture();
    let xml = rapid_machine(head_actuator, machine_actuator, command);
    write_machine(directory.path(), &xml);
    (directory, job)
}

const PREVIEW: PreviewOptions = PreviewOptions {
    vacuum: false,
    auto_feed: true,
};

#[test]
fn parses_rapid_feeder_defaults_and_actuator_value() {
    let feeder = RapidFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
            <location units="Millimeters" x="30" y="35" z="-10" rotation="15"/>
        </feeder>"#,
    )
    .unwrap();
    assert_eq!(feeder.location.x_mm, 30.0);
    assert_eq!(feeder.location.y_mm, 35.0);
    assert_eq!(feeder.location.z_mm, -10.0);
    assert_eq!(feeder.location.rotation_deg, 15.0);
    assert_eq!(feeder.scan_start_location.x_mm, 0.0);
    assert_eq!(feeder.scan_end_location.x_mm, 0.0);
    assert_eq!(feeder.scan_increment_mm, 4.0);
    assert_eq!(feeder.address, None);
    assert_eq!(feeder.pitch, 4);
    assert_eq!(feeder.actuator_value(), "null 4");
    assert_eq!(feeder.pick_location(), feeder.location);
    assert!(!feeder.supports_feed_options());

    let missing_location = RapidFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1"/>"#,
    )
    .unwrap();
    assert_eq!(missing_location.pick_location().x_mm, 0.0);
    assert_eq!(missing_location.scan_increment_mm, 4.0);

    let error = RapidFeeder::from_xml(r#"<feeder class="ReferenceTubeFeeder"/>"#).unwrap_err();
    assert!(format!("{error:#}").contains("expected a RapidFeeder"));
}

#[test]
fn parses_custom_scan_locations_units_address_and_pitch() {
    let feeder = RapidFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1"
                address="A1" pitch="8">
            <location units="Inches" x="1" y="2" z="0" rotation="90"/>
            <scan-start-location units="Millimeters" x="1" y="2" z="0" rotation="0"/>
            <scan-end-location units="Centimeters" x="3" y="4" z="0" rotation="180"/>
            <scan-increment units="Mils" value="100"/>
        </feeder>"#,
    )
    .unwrap();
    assert!((feeder.location.x_mm - 25.4).abs() < 1e-9);
    assert!((feeder.location.y_mm - 50.8).abs() < 1e-9);
    assert_eq!(feeder.location.rotation_deg, 90.0);
    assert_eq!(feeder.scan_start_location.x_mm, 1.0);
    assert_eq!(feeder.scan_end_location.x_mm, 30.0);
    assert_eq!(feeder.scan_end_location.y_mm, 40.0);
    assert_eq!(feeder.scan_end_location.rotation_deg, 180.0);
    assert!((feeder.scan_increment_mm - 2.54).abs() < 1e-9);
    assert_eq!(feeder.address.as_deref(), Some("A1"));
    assert_eq!(feeder.pitch, 8);
    assert_eq!(feeder.actuator_value(), "A1 8");

    let empty_address = RapidFeeder::from_xml(
        r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1" address=""/>"#,
    )
    .unwrap();
    assert_eq!(empty_address.address.as_deref(), Some(""));
    assert_eq!(empty_address.actuator_value(), " 4");
}

#[test]
fn rejects_missing_or_malformed_rapid_values() {
    for (source, message) in [
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1" pitch="1.5"/>"#,
            "invalid pitch",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1" pitch="x"/>"#,
            "invalid pitch",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <location units="Millimeters" x="bad"/>
            </feeder>"#,
            "invalid x",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <location x="1"/>
            </feeder>"#,
            "requires units",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <scan-increment units="Millimeters" value="oops"/>
            </feeder>"#,
            "invalid scan-increment value",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <scan-increment units="Parsecs" value="4"/>
            </feeder>"#,
            "scan-increment units",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <scan-increment units="Millimeters"/>
            </feeder>"#,
            "scan-increment",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <scan-increment value="4"/>
            </feeder>"#,
            "requires units",
        ),
        (
            r#"<feeder class="org.openpnp.machine.rapidplacer.RapidFeeder" id="R1">
                <scan-start-location units="Millimeters" x="NaN"/>
            </feeder>"#,
            "non-finite x",
        ),
    ] {
        let error = RapidFeeder::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "{message} not found in {error:#}"
        );
    }
}

#[test]
fn simulates_rapid_feeder_with_saved_pick_location() {
    let (directory, job) = rapid_preview(
        Some(&actuator("HRAPID", "String")),
        None,
        "RAPID {StringValue}",
    );
    let machine = MachineConfiguration::load(directory.path()).unwrap();
    let simulation = simulate(&job, &machine).unwrap();
    assert_eq!(simulation.placements, 32);
    let pick = simulation
        .operations
        .iter()
        .find_map(|operation| match operation {
            Operation::Pick {
                feeder_id,
                nominal_pose: Some(pose),
                ..
            } if *feeder_id == "F5" => Some(*pose),
            _ => None,
        })
        .expect("missing RapidFeeder pick");
    assert_eq!(pick.x_mm, 0.0);
    assert_eq!(pick.y_mm, 0.0);
    assert_eq!(pick.z_mm, -10.0);
}

#[test]
fn previews_rapid_feed_from_head_actuator_then_machine_actuator() {
    use PreviewEvent::*;
    let (head_directory, job) = rapid_preview(
        Some(&actuator("HRAPID", "String")),
        Some(&actuator("MRAPID", "String")),
        "RAPID {Id} {Index} {StringValue}",
    );
    let mut run = JobRun::preview(&job, head_directory.path(), 600.0, PREVIEW).unwrap();
    run.start().unwrap();
    let mut feeds = 0;
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            let events: Vec<_> = step.events().collect();
            if matches!(step.operation, OwnedOperation::Feed { .. }) {
                assert!(matches!(
                    events.as_slice(),
                    [Feed(FeederActuation::String(action))]
                        if action.actuator_id == "HRAPID"
                            && action.value == "null 4"
                            && action.commands == ["RAPID HRAPID 2 null 4"]
                ));
                feeds += 1;
            }
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(feeds, 32);

    let (machine_directory, job) = rapid_preview(
        None,
        Some(&actuator("MRAPID", "String")),
        "RAPID {Id} {StringValue}",
    );
    let mut run = JobRun::preview(&job, machine_directory.path(), 600.0, PREVIEW).unwrap();
    run.start().unwrap();
    let mut checked = false;
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            let events: Vec<_> = step.events().collect();
            if matches!(step.operation, OwnedOperation::Feed { .. }) {
                assert!(matches!(
                    events.as_slice(),
                    [Feed(FeederActuation::String(action))]
                        if action.actuator_id == "MRAPID"
                            && action.commands == ["RAPID MRAPID null 4"]
                ));
                checked = true;
            }
            Ok(())
        })
        .unwrap();
    }
    assert!(checked);
}

#[test]
fn previews_rapid_feed_with_custom_address_and_pitch() {
    use PreviewEvent::*;
    let (directory, job) = rapid_preview(None, None, "PUSH {StringValue}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut xml =
        fs::read_to_string(root.join("src/test/resources/config/SampleJobTest/machine.xml"))
            .unwrap();
    xml = xml
        .replace(
            r#"org.openpnp.machine.reference.feeder.ReferenceStripFeeder""#,
            r#"org.openpnp.machine.rapidplacer.RapidFeeder" address="A1" pitch="8""#,
        )
        .replacen(
            "\n      <actuators>\n",
            &format!(
                "\n      <actuators>\n         {}\n",
                actuator("MRAPID", "String")
            ),
            1,
        )
        .replacen(
            "</driver>",
            "<command type=\"ACTUATE_STRING_COMMAND\" head-mountable-id=\"*\"><text>PUSH {StringValue}</text></command></driver>",
            1,
        );
    write_machine(directory.path(), &xml);
    let mut run = JobRun::preview(&job, directory.path(), 600.0, PREVIEW).unwrap();
    run.start().unwrap();
    let mut checked = false;
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            let events: Vec<_> = step.events().collect();
            if matches!(step.operation, OwnedOperation::Feed { .. }) {
                assert!(matches!(
                    events.as_slice(),
                    [Feed(FeederActuation::String(action))]
                        if action.value == "A1 8"
                            && action.commands == ["PUSH A1 8"]
                ));
                checked = true;
            }
            Ok(())
        })
        .unwrap();
    }
    assert!(checked);
    drop(directory);
}

#[test]
fn reports_missing_or_invalid_rapid_actuator() {
    let (directory, job) = rapid_preview(None, None, "RAPID {StringValue}");
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("missing RAPIDFEEDER was accepted");
    assert!(
        format!("{error:#}").contains("Feed failed. Unable to find an actuator named RAPIDFEEDER"),
        "{error:#}"
    );

    let (directory, job) = rapid_preview(
        Some(&actuator("HRAPID", "Boolean")),
        None,
        "RAPID {StringValue}",
    );
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("Boolean RAPIDFEEDER was accepted");
    assert!(
        format!("{error:#}").contains("expected a String ReferenceActuator without interlocks"),
        "{error:#}"
    );

    let (directory, job) = rapid_preview(None, Some(&actuator("MRAPID", "String")), "RAPID {Id}");
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("template without StringValue was accepted");
    assert!(
        format!("{error:#}").contains("string actuator MRAPID needs a command with StringValue"),
        "{error:#}"
    );

    let (directory, job) = rapid_preview(
        None,
        Some(&actuator("MRAPID", "String")),
        "RAPID {StringValue} {Unknown}",
    );
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("unknown string variable was accepted");
    assert!(
        format!("{error:#}").contains("unsupported string actuator variable Unknown"),
        "{error:#}"
    );

    let (directory, job) = rapid_preview(
        None,
        Some(&actuator("MRAPID", "String")),
        "RAPID {StringValue:%d}",
    );
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("unsupported string format was accepted");
    assert!(
        format!("{error:#}").contains("unsupported G-code format %d"),
        "{error:#}"
    );

    let (directory, job) = rapid_preview(
        None,
        Some(&actuator("MRAPID", "String")),
        "RAPID {StringValue}",
    );
    let path = directory.path().join("machine.xml");
    let xml = fs::read_to_string(&path).unwrap().replace(
        "<command type=\"ACTUATE_STRING_COMMAND\" head-mountable-id=\"*\"><text>RAPID {StringValue}</text></command>",
        "",
    );
    fs::write(&path, xml).unwrap();
    let error = JobRun::preview(&job, directory.path(), 600.0, PREVIEW)
        .err()
        .expect("missing ACTUATE_STRING_COMMAND was accepted");
    assert!(
        format!("{error:#}").contains("missing ACTUATE_STRING_COMMAND for actuator MRAPID"),
        "{error:#}"
    );
}
