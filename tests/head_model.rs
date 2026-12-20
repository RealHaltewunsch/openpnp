use std::{fs, path::Path};

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    Identifiable, Length, LengthUnit, Named, NozzleSolution, ReferenceHead, VacuumPumpControl,
    VisualHomingMethod,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(heads: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                <heads>{heads}</heads>
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn parses_full_reference_head_configuration() {
    let head = ReferenceHead::from_xml(
        r#"<head class="org.openpnp.machine.reference.ReferenceHead"
            id="H9" name="Head Nine"
            visual-homing-method="ResetToFiducialLocation"
            vacuum-pump-control="TaskDuration"
            pump-on-wait-milliseconds="250"
            nozzle-solution="DualNegated" nozzle-solutions-multiplier="3">
          <nozzles>
            <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"/>
            <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2"/>
          </nozzles>
          <cameras>
            <camera class="org.openpnp.machine.reference.camera.ImageCamera" id="C1"/>
          </cameras>
          <actuators>
            <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1"/>
            <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A2"/>
          </actuators>
          <park-location units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <soft-limits-enabled>true</soft-limits-enabled>
          <min-location units="Millimeters" x="0" y="0" z="-10" rotation="0"/>
          <max-location units="Millimeters" x="300" y="200" z="0" rotation="360"/>
          <z-probe-actuator-name>ZPROBE</z-probe-actuator-name>
          <pump-actuator-name>PUMP</pump-actuator-name>
          <homing-fiducial-location units="Millimeters" x="5" y="6" z="0" rotation="0"/>
          <calibration-primary-fiducial-location units="Millimeters" x="7" y="8" z="0" rotation="0"/>
          <calibration-secondary-fiducial-location units="Millimeters" x="9" y="10" z="0" rotation="0"/>
          <calibration-primary-fiducial-diameter value="1.5" units="Millimeters"/>
          <calibration-secondary-fiducial-diameter value="2.5" units="Millimeters"/>
          <calibration-test-object-diameter value="0.5" units="Inches"/>
          <future-element keep="true"/>
        </head>"#,
    )
    .unwrap();
    assert_eq!(head.id(), "H9");
    assert_eq!(head.name(), "Head Nine");
    assert_eq!(
        head.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceHead")
    );
    assert_eq!(
        head.visual_homing_method,
        VisualHomingMethod::ResetToFiducialLocation
    );
    assert_eq!(head.vacuum_pump_control, VacuumPumpControl::TaskDuration);
    assert_eq!(head.pump_on_wait_milliseconds, 250);
    assert_eq!(head.nozzle_solution, Some(NozzleSolution::DualNegated));
    assert_eq!(head.nozzle_solutions_multiplier, 3);
    assert_eq!(head.nozzle_ids, ["N1", "N2"]);
    assert_eq!(head.camera_ids, ["C1"]);
    assert_eq!(head.actuator_ids, ["A1", "A2"]);
    assert_eq!(head.park_location.x(), 1.0);
    assert_eq!(head.park_location.y(), 2.0);
    assert_eq!(head.park_location.z(), 3.0);
    assert_eq!(head.park_location.rotation(), 4.0);
    assert!(head.soft_limits_enabled);
    assert_eq!(head.min_location.unwrap().z(), -10.0);
    assert_eq!(head.max_location.unwrap().x(), 300.0);
    assert_eq!(head.z_probe_actuator_name.as_deref(), Some("ZPROBE"));
    assert_eq!(head.pump_actuator_name.as_deref(), Some("PUMP"));
    assert_eq!(head.homing_fiducial_location.x(), 5.0);
    assert_eq!(head.homing_fiducial_location.y(), 6.0);
    assert_eq!(head.calibration_primary_fiducial_location.x(), 7.0);
    assert_eq!(head.calibration_secondary_fiducial_location.y(), 10.0);
    assert_eq!(
        head.calibration_primary_fiducial_diameter,
        Some(Length::new(1.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        head.calibration_secondary_fiducial_diameter,
        Some(Length::new(2.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        head.calibration_test_object_diameter,
        Some(Length::new(0.5, LengthUnit::Inches))
    );
}

#[test]
fn defaults_and_legacy_camel_case_fields_are_readable() {
    let defaults = ReferenceHead::from_xml(r#"<head id="H0"/>"#).unwrap();
    assert_eq!(defaults.id, "H0");
    assert_eq!(defaults.name, None);
    assert_eq!(defaults.visual_homing_method, VisualHomingMethod::None);
    assert_eq!(defaults.vacuum_pump_control, VacuumPumpControl::PartOn);
    assert_eq!(defaults.pump_on_wait_milliseconds, 0);
    assert_eq!(defaults.park_location, openpnp::model::Location::origin());
    assert!(!defaults.soft_limits_enabled);
    assert_eq!(defaults.min_location, None);
    assert_eq!(defaults.max_location, None);
    assert_eq!(defaults.z_probe_actuator_name, None);
    assert_eq!(defaults.pump_actuator_name, None);
    assert_eq!(
        defaults.homing_fiducial_location,
        openpnp::model::Location::origin()
    );
    assert_eq!(
        defaults.calibration_primary_fiducial_location,
        openpnp::model::Location::origin()
    );
    assert_eq!(
        defaults.calibration_secondary_fiducial_location,
        openpnp::model::Location::origin()
    );
    assert_eq!(defaults.calibration_primary_fiducial_diameter, None);
    assert_eq!(defaults.calibration_secondary_fiducial_diameter, None);
    assert_eq!(defaults.calibration_test_object_diameter, None);
    assert_eq!(defaults.nozzle_solution, None);
    assert_eq!(defaults.nozzle_solutions_multiplier, 1);
    assert!(defaults.nozzle_ids.is_empty());
    assert!(defaults.camera_ids.is_empty());
    assert!(defaults.actuator_ids.is_empty());

    let legacy = ReferenceHead::from_xml(
        r#"<head id="H0" visualHomingMethod="ResetToHomeLocation"
            vacuumPumpControl="KeepRunning" pumpOnWaitMilliseconds="10"
            nozzleSolution="DualCam" nozzleSolutionsMultiplier="2">
          <parkLocation units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <softLimitsEnabled>true</softLimitsEnabled>
          <minLocation units="Millimeters" x="0" y="0" z="0" rotation="0"/>
          <maxLocation units="Millimeters" x="10" y="10" z="10" rotation="10"/>
          <zProbeActuatorName>ZP</zProbeActuatorName>
          <pumpActuatorName>PM</pumpActuatorName>
          <homingFiducialLocation units="Millimeters" x="1" y="1" z="0" rotation="0"/>
          <calibrationPrimaryFiducialLocation units="Millimeters" x="2" y="2" z="0" rotation="0"/>
          <calibrationSecondaryFiducialLocation units="Millimeters" x="3" y="3" z="0" rotation="0"/>
          <calibrationPrimaryFiducialDiameter value="1" units="Millimeters"/>
          <calibrationSecondaryFiducialDiameter value="2" units="Millimeters"/>
          <calibrationTestObjectDiameter value="3" units="Millimeters"/>
        </head>"#,
    )
    .unwrap();
    assert_eq!(
        legacy.visual_homing_method,
        VisualHomingMethod::ResetToHomeLocation
    );
    assert_eq!(legacy.vacuum_pump_control, VacuumPumpControl::KeepRunning);
    assert_eq!(legacy.pump_on_wait_milliseconds, 10);
    assert_eq!(legacy.nozzle_solution, Some(NozzleSolution::DualCam));
    assert_eq!(legacy.nozzle_solutions_multiplier, 2);
    assert!(legacy.soft_limits_enabled);
    assert_eq!(legacy.min_location.unwrap().x(), 0.0);
    assert_eq!(legacy.max_location.unwrap().x(), 10.0);
    assert_eq!(legacy.z_probe_actuator_name.as_deref(), Some("ZP"));
    assert_eq!(legacy.pump_actuator_name.as_deref(), Some("PM"));
    assert_eq!(legacy.homing_fiducial_location.x(), 1.0);
    assert_eq!(legacy.calibration_primary_fiducial_location.x(), 2.0);
    assert_eq!(legacy.calibration_secondary_fiducial_location.x(), 3.0);
    assert!(legacy.calibration_primary_fiducial_diameter.is_some());
    assert!(legacy.calibration_secondary_fiducial_diameter.is_some());
    assert!(legacy.calibration_test_object_diameter.is_some());
}

#[test]
fn loads_reference_head_from_sample_configuration() {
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
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        config.join("machine.xml"),
    )
    .unwrap();
    let configuration = Configuration::load(config).unwrap();
    assert_eq!(configuration.reference_heads().len(), 1);
    let head = configuration.reference_head("H1").unwrap();
    assert_eq!(head.id(), "H1");
    assert_eq!(head.name(), "H1");
    assert_eq!(
        head.visual_homing_method,
        VisualHomingMethod::ResetToFiducialLocation
    );
    assert_eq!(head.vacuum_pump_control, VacuumPumpControl::PartOn);
    assert!(!head.soft_limits_enabled);
    assert_eq!(head.homing_fiducial_location.x(), 5.736);
    assert_eq!(head.homing_fiducial_location.y(), 6.112);
    assert_eq!(head.nozzle_ids, ["N1"]);
    assert_eq!(head.camera_ids, ["C1"]);
    assert_eq!(head.actuator_ids, ["A1", "ACT16585258b3af5bf0"]);
}

#[test]
fn loads_multiple_heads_and_preserves_first_head_nozzle_behavior() {
    let machine = minimal_machine(
        r#"
        <head class="org.openpnp.machine.reference.ReferenceHead" id="H1">
          <nozzles><nozzle id="N1"/></nozzles>
          <cameras><camera id="C1"/></cameras>
          <actuators><actuator id="A1"/></actuators>
          <pump-actuator-name>PUMP1</pump-actuator-name>
        </head>
        <head class="org.openpnp.machine.reference.ReferenceHead" id="H2" name="Second">
          <nozzles><nozzle id="N2"/></nozzles>
          <cameras><camera id="C2"/></cameras>
          <actuators><actuator id="A2"/></actuators>
          <pump-actuator-name>PUMP2</pump-actuator-name>
        </head>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &machine);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_heads().len(), 2);
    assert_eq!(
        configuration.reference_head("H1").unwrap().nozzle_ids,
        ["N1"]
    );
    let second = configuration.reference_head("H2").unwrap();
    assert_eq!(second.name(), "Second");
    assert_eq!(second.pump_actuator_name.as_deref(), Some("PUMP2"));
    assert_eq!(second.nozzle_ids, ["N2"]);
    assert_eq!(configuration.nozzles().len(), 1);
    assert_eq!(configuration.nozzles()[0].id, "N1");
}

#[test]
fn rejects_malformed_head_configuration() {
    let missing_id = ReferenceHead::from_xml(r#"<head name="No ID"/>"#).unwrap_err();
    assert!(format!("{missing_id:#}").contains("requires id"));
    let empty_id = ReferenceHead::from_xml(r#"<head id=" "/>"#).unwrap_err();
    assert!(format!("{empty_id:#}").contains("requires id"));
    for (source, message) in [
        (
            r#"<head id="H1" visual-homing-method="Sideways"/>"#,
            "invalid visual-homing-method",
        ),
        (
            r#"<head id="H1" vacuum-pump-control="Always"/>"#,
            "invalid vacuum-pump-control",
        ),
        (
            r#"<head id="H1" nozzle-solution="Triple"/>"#,
            "invalid nozzle-solution",
        ),
        (
            r#"<head id="H1" pump-on-wait-milliseconds="soon"/>"#,
            "invalid pump-on-wait-milliseconds",
        ),
        (
            r#"<head id="H1" pump-on-wait-milliseconds="-1"/>"#,
            "must not be negative",
        ),
        (
            r#"<head id="H1" nozzle-solutions-multiplier="0"/>"#,
            "must be at least 1",
        ),
        (
            r#"<head id="H1"><soft-limits-enabled>maybe</soft-limits-enabled></head>"#,
            "invalid soft-limits-enabled",
        ),
        (
            r#"<head id="H1"><park-location units="Millimeters" x="NaN"/></head>"#,
            "non-finite",
        ),
        (
            r#"<head id="H1"><calibration-primary-fiducial-diameter value="x" units="Millimeters"/></head>"#,
            "invalid length value",
        ),
        (
            r#"<head id="H1"><calibration-secondary-fiducial-diameter value="1" units="Parsecs"/></head>"#,
            "invalid units",
        ),
        (
            r#"<head id="H1"><nozzles><nozzle id="N1"/><nozzle id="N1"/></nozzles></head>"#,
            "duplicate nozzle ID",
        ),
    ] {
        let error = ReferenceHead::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_and_empty_head_ids_in_machine_configuration() {
    let duplicate = minimal_machine(r#"<head id="H1"/><head id="H1"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &duplicate);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate head ID"));

    let bad_mode = minimal_machine(r#"<head id="H1" visual-homing-method="Sideways"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &bad_mode);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("head H1"));
    assert!(message.contains("invalid visual-homing-method"));
}

#[test]
fn machine_configuration_assigns_fallback_ids_for_missing_head_ids() {
    let legacy = minimal_machine(r#"<head name="First"/><head id="H2" name="Second"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &legacy);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_heads().len(), 2);
    let first = configuration.reference_head("head-0").unwrap();
    assert_eq!(first.name(), "First");
    assert!(configuration.reference_head("H2").is_some());
}
