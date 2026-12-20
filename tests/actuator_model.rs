use std::{fs, path::Path};

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    ActuatorCoordination, ActuatorInterlockType, ActuatorState, ActuatorValueType, Identifiable,
    Length, LengthUnit, MachineStateActuation, Named, ReferenceActuator,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(actuators: &str, heads: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                <actuators>{actuators}</actuators>
                <heads>{heads}</heads>
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn parses_full_reference_actuator_configuration() {
    let actuator = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator"
            id="A9" name="Lamp" version="1.1" value-type="Profile"
            value-type-confirmed="true" default-on-double="2.5"
            default-on-string="on" default-off-double="-1.5"
            default-off-string="off" interlock-actuator="true"
            driver-id="DRV1" coordinated-before-actuate="false"
            coordinated-after-actuate="true" coordinated-before-read="false"
            coordinated-before-actuate-enum="CommandStillstand"
            coordinated-after-actuate-enum="WaitForUnconditionalCoordination"
            coordinated-before-read-enum="None"
            axis-X-id="AX" axis-Y-id="AY" axis-Z-id="AZ"
            axis-rotation-id="AR" enabled-actuation="AssumeActuatedOn"
            homed-actuation="ActuateOff" disabled-actuation="ActuateOn"
            index="3">
          <head-offsets units="Inches" x="1" y="2" z="3" rotation="45"/>
          <safe-z value="2.5" units="Millimeters"/>
          <interlock-monitor interlock-type="ConfirmMatchBeforeAxesMove"
              interlock-axis1-id="X" interlock-axis-2-id="Y"
              interlockAxis3Id="Z" interlock-axis-4-id="R"
              confirmation-good-min="-1.5" confirmation-good-max="2.5"
              confirmation-by-regex="true" conditional-actuator-id="COND"
              conditional-actuator-state="SwitchedJustOffOrUnknown"
              conditional-speed-min="0.25" conditional-speed-max="0.75">
            <confirmation-pattern>OK.*</confirmation-pattern>
          </interlock-monitor>
          <actuator-profiles actuator1-id="A1" actuator2Id="A2"
              actuator-3-id="A3" actuator4-id="A4" actuator5-id="A5"
              actuator6-id="A6">
            <profiles>
              <profile name="Bright" default-on="true" default-off="false">
                <value1 class="java.lang.Double">1.5</value1>
                <value-2 class="java.lang.String">white</value-2>
                <value3>raw-three</value3>
                <value4>4</value4>
                <value5>5</value5>
                <value6 class="java.lang.Boolean">true</value6>
              </profile>
              <profile name="Dim" default-on="false" default-off="true"/>
            </profiles>
            <profile name="Off"/>
          </actuator-profiles>
          <future-element keep="true"/>
        </actuator>"#,
    )
    .unwrap();
    assert_eq!(actuator.id(), "A9");
    assert_eq!(actuator.name(), "Lamp");
    assert_eq!(
        actuator.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceActuator")
    );
    assert_eq!(actuator.head_id, None);
    assert_eq!(actuator.version, 1.1);
    assert_eq!(actuator.value_type, ActuatorValueType::Profile);
    assert!(actuator.value_type_confirmed);
    assert_eq!(actuator.default_on_double, 2.5);
    assert_eq!(actuator.default_on_string, "on");
    assert_eq!(actuator.default_off_double, -1.5);
    assert_eq!(actuator.default_off_string, "off");
    assert!(actuator.interlock_actuator);
    assert_eq!(actuator.driver_id.as_deref(), Some("DRV1"));
    assert!(!actuator.coordinated_before_actuate);
    assert!(actuator.coordinated_after_actuate);
    assert!(!actuator.coordinated_before_read);
    assert_eq!(
        actuator.coordinated_before_actuate_enum,
        ActuatorCoordination::CommandStillstand
    );
    assert_eq!(
        actuator.coordinated_after_actuate_enum,
        ActuatorCoordination::WaitForUnconditionalCoordination
    );
    assert_eq!(
        actuator.coordinated_before_read_enum,
        ActuatorCoordination::None
    );
    assert_eq!(actuator.axis_x_id.as_deref(), Some("AX"));
    assert_eq!(actuator.axis_y_id.as_deref(), Some("AY"));
    assert_eq!(actuator.axis_z_id.as_deref(), Some("AZ"));
    assert_eq!(actuator.axis_rotation_id.as_deref(), Some("AR"));
    let offsets = actuator
        .head_offsets
        .convert_to_units(LengthUnit::Millimeters)
        .unwrap();
    assert_eq!(offsets.x(), 25.4);
    assert_eq!(offsets.y(), 50.8);
    assert_eq!(offsets.rotation(), 45.0);
    assert_eq!(
        actuator.safe_z,
        Some(Length::new(2.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        actuator.enabled_actuation,
        MachineStateActuation::AssumeActuatedOn
    );
    assert_eq!(actuator.homed_actuation, MachineStateActuation::ActuateOff);
    assert_eq!(
        actuator.disabled_actuation,
        MachineStateActuation::ActuateOn
    );
    assert_eq!(actuator.index, 3);

    let monitor = actuator.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        monitor.interlock_type,
        Some(ActuatorInterlockType::ConfirmMatchBeforeAxesMove)
    );
    assert_eq!(monitor.interlock_axis1_id.as_deref(), Some("X"));
    assert_eq!(monitor.interlock_axis2_id.as_deref(), Some("Y"));
    assert_eq!(monitor.interlock_axis3_id.as_deref(), Some("Z"));
    assert_eq!(monitor.interlock_axis4_id.as_deref(), Some("R"));
    assert_eq!(monitor.confirmation_good_min, -1.5);
    assert_eq!(monitor.confirmation_good_max, 2.5);
    assert_eq!(monitor.confirmation_pattern.as_deref(), Some("OK.*"));
    assert!(monitor.confirmation_by_regex);
    assert_eq!(monitor.conditional_actuator_id.as_deref(), Some("COND"));
    assert_eq!(
        monitor.conditional_actuator_state,
        ActuatorState::SwitchedJustOffOrUnknown
    );
    assert_eq!(monitor.conditional_speed_min, 0.25);
    assert_eq!(monitor.conditional_speed_max, 0.75);

    let profiles = actuator.actuator_profiles.as_ref().unwrap();
    assert_eq!(profiles.profile_names(), ["Bright", "Dim", "Off"]);
    assert_eq!(profiles.actuator_id(1), Some("A1"));
    assert_eq!(profiles.actuator_id(2), Some("A2"));
    assert_eq!(profiles.actuator_id(3), Some("A3"));
    assert_eq!(profiles.actuator_id(4), Some("A4"));
    assert_eq!(profiles.actuator_id(5), Some("A5"));
    assert_eq!(profiles.actuator_id(6), Some("A6"));
    assert_eq!(profiles.actuator_id(0), None);
    let bright = profiles.profile("Bright").unwrap();
    assert!(bright.default_on);
    assert!(!bright.default_off);
    assert_eq!(
        bright.value1.as_ref().unwrap().class_name.as_deref(),
        Some("java.lang.Double")
    );
    assert_eq!(bright.value1.as_ref().unwrap().value, "1.5");
    assert_eq!(bright.value(2).unwrap().value, "white");
    assert_eq!(bright.value(6).unwrap().value, "true");
    assert_eq!(actuator.default_on_profile(), Some("Bright"));
    assert_eq!(actuator.default_off_profile(), Some("Dim"));
    assert_eq!(actuator.profile_values(), ["Bright", "Dim", "Off"]);
    assert!(!actuator.typed_boolean(Some("false")));
    assert!(!actuator.typed_boolean(Some("true")));
    assert!(actuator.typed_boolean(Some("2")));
    assert_eq!(actuator.typed_double(Some("true")), 2.5);
    assert_eq!(actuator.typed_double(Some("bad")), -1.5);
}

#[test]
fn defaults_and_legacy_camel_case_fields_are_readable() {
    let defaults = ReferenceActuator::from_xml(r#"<actuator id="A0"/>"#).unwrap();
    assert_eq!(defaults.id, "A0");
    assert_eq!(defaults.name, None);
    assert_eq!(defaults.version, 1.0);
    assert_eq!(defaults.value_type, ActuatorValueType::Boolean);
    assert!(!defaults.value_type_confirmed);
    assert_eq!(defaults.default_on_double, 0.0);
    assert_eq!(defaults.default_on_string, "");
    assert_eq!(defaults.default_off_double, 0.0);
    assert_eq!(defaults.default_off_string, "");
    assert!(!defaults.interlock_actuator);
    assert_eq!(defaults.interlock_monitor, None);
    assert_eq!(defaults.driver_id, None);
    assert!(defaults.coordinated_before_actuate);
    assert!(!defaults.coordinated_after_actuate);
    assert!(defaults.coordinated_before_read);
    assert_eq!(
        defaults.coordinated_before_actuate_enum,
        ActuatorCoordination::WaitForStillstand
    );
    assert_eq!(
        defaults.coordinated_after_actuate_enum,
        ActuatorCoordination::None
    );
    assert_eq!(
        defaults.coordinated_before_read_enum,
        ActuatorCoordination::WaitForStillstand
    );
    assert_eq!(defaults.axis_x_id, None);
    assert_eq!(defaults.head_offsets, openpnp::model::Location::origin());
    assert_eq!(defaults.safe_z, None);
    assert_eq!(
        defaults.enabled_actuation,
        MachineStateActuation::AssumeUnknown
    );
    assert_eq!(defaults.homed_actuation, MachineStateActuation::LeaveAsIs);
    assert_eq!(
        defaults.disabled_actuation,
        MachineStateActuation::LeaveAsIs
    );
    assert_eq!(defaults.index, 0);
    assert_eq!(defaults.actuator_profiles, None);
    assert_eq!(defaults.default_on_profile(), None);
    assert_eq!(defaults.profile_values(), Vec::<&str>::new());

    let legacy = ReferenceActuator::from_xml(
        r#"<actuator id="A1" name="Legacy" version="1.0"
            valueType="Double" valueTypeConfirmed="true"
            defaultOnDouble="1.25" defaultOnString="yes"
            defaultOffDouble="-0.5" defaultOffString="no"
            interlockActuator="true" driverId="D"
            coordinatedBeforeActuate="false"
            coordinatedAfterActuate="true"
            coordinatedBeforeRead="false"
            axisXId="X" axisYId="Y" axisZId="Z" axisRotationId="R"
            enabledActuation="AssumeActuatedOff"
            homedActuation="AssumeActuatedOn"
            disabledActuation="AssumeUnknown">
          <headOffsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <safeZ value="5" units="Millimeters"/>
          <interlockMonitor interlockType="SignalAxesMoving"
              interlockAxis1Id="X1" confirmationGoodMin="1"
              confirmationGoodMax="2" confirmationByRegex="true"
              conditionalActuatorId="C" conditionalActuatorState="SwitchedOff"
              conditionalSpeedMin="0.2" conditionalSpeedMax="0.4">
            <confirmationPattern>P</confirmationPattern>
          </interlockMonitor>
          <actuatorProfiles actuator1Id="A1">
            <profile name="Mode" defaultOn="true">
              <value1 class="java.lang.String">x</value1>
            </profile>
          </actuatorProfiles>
        </actuator>"#,
    )
    .unwrap();
    assert_eq!(legacy.value_type, ActuatorValueType::Double);
    assert!(legacy.value_type_confirmed);
    assert_eq!(legacy.default_on_double, 1.25);
    assert_eq!(legacy.default_on_string, "yes");
    assert_eq!(legacy.default_off_double, -0.5);
    assert_eq!(legacy.default_off_string, "no");
    assert!(legacy.interlock_actuator);
    assert_eq!(legacy.driver_id.as_deref(), Some("D"));
    // Version 1.0 migrates the legacy booleans.
    assert_eq!(
        legacy.coordinated_before_actuate_enum,
        ActuatorCoordination::None
    );
    assert_eq!(
        legacy.coordinated_after_actuate_enum,
        ActuatorCoordination::WaitForUnconditionalCoordination
    );
    assert_eq!(
        legacy.coordinated_before_read_enum,
        ActuatorCoordination::None
    );
    assert_eq!(legacy.axis_x_id.as_deref(), Some("X"));
    assert_eq!(legacy.axis_y_id.as_deref(), Some("Y"));
    assert_eq!(legacy.axis_z_id.as_deref(), Some("Z"));
    assert_eq!(legacy.axis_rotation_id.as_deref(), Some("R"));
    assert_eq!(legacy.head_offsets.x(), 1.0);
    assert_eq!(
        legacy.safe_z,
        Some(Length::new(5.0, LengthUnit::Millimeters))
    );
    assert_eq!(
        legacy.enabled_actuation,
        MachineStateActuation::AssumeActuatedOff
    );
    assert_eq!(
        legacy.homed_actuation,
        MachineStateActuation::AssumeActuatedOn
    );
    assert_eq!(
        legacy.disabled_actuation,
        MachineStateActuation::AssumeUnknown
    );
    let monitor = legacy.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        monitor.interlock_type,
        Some(ActuatorInterlockType::SignalAxesMoving)
    );
    assert_eq!(monitor.interlock_axis1_id.as_deref(), Some("X1"));
    assert_eq!(monitor.confirmation_pattern.as_deref(), Some("P"));
    assert_eq!(
        monitor.conditional_actuator_state,
        ActuatorState::SwitchedOff
    );
    assert_eq!(legacy.profile_values(), Vec::<&str>::new());
    let profiles = legacy.actuator_profiles.as_ref().unwrap();
    assert_eq!(profiles.actuator1_id.as_deref(), Some("A1"));
    assert_eq!(profiles.profile_names(), ["Mode"]);
    assert_eq!(
        profiles.profile("Mode").unwrap().value(1).unwrap().value,
        "x"
    );
}

#[test]
fn loads_reference_actuators_from_sample_configuration() {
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
    let actuators = configuration.reference_actuators();
    assert_eq!(actuators.len(), 3);
    let head_advance = configuration.reference_actuator("A1").unwrap();
    assert_eq!(head_advance.head_id.as_deref(), Some("H1"));
    assert_eq!(
        head_advance.driver_id.as_deref(),
        Some("DRV165852d288e966d4")
    );
    assert_eq!(head_advance.value_type, ActuatorValueType::Boolean);
    assert_eq!(head_advance.index, 0);
    assert_eq!(
        head_advance.coordinated_before_actuate_enum,
        ActuatorCoordination::WaitForStillstand
    );
    let top_light = configuration
        .reference_actuator("ACT16585258b3af5bf0")
        .unwrap();
    assert_eq!(top_light.name.as_deref(), Some("TOP_LIGHT"));
    assert_eq!(top_light.head_id.as_deref(), Some("H1"));
    assert_eq!(top_light.driver_id.as_deref(), Some("DRV160eec8a15990f38"));
    let bottom_light = configuration
        .reference_actuator("ACT16584ca976098384")
        .unwrap();
    assert_eq!(bottom_light.name.as_deref(), Some("BOTTOM_LIGHT"));
    assert_eq!(bottom_light.head_id, None);
    let machine = configuration.machine_configuration();
    assert_eq!(machine.reference_actuators().len(), 3);
    assert!(machine.reference_actuator("A1").is_some());
}

#[test]
fn loads_all_heads_and_machine_actuators() {
    let machine = minimal_machine(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="M1" name="Machine"/>"#,
        r#"<head id="H1"><actuators>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="H1A" name="Head1"/>
           </actuators></head>
           <head id="H2"><actuators>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="H2A" name="Head2"/>
           </actuators></head>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &machine);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_actuators().len(), 3);
    assert_eq!(
        configuration.reference_actuator("M1").unwrap().head_id,
        None
    );
    assert_eq!(
        configuration
            .reference_actuator("H1A")
            .unwrap()
            .head_id
            .as_deref(),
        Some("H1")
    );
    assert_eq!(
        configuration
            .reference_actuator("H2A")
            .unwrap()
            .head_id
            .as_deref(),
        Some("H2")
    );
    let mut actor = configuration.reference_actuator("H1A").unwrap().clone();
    assert_eq!(actor.id(), "H1A");
    assert_eq!(actor.name(), "Head1");
    actor.set_name("Renamed".to_owned());
    assert_eq!(actor.name(), "Renamed");
}

#[test]
fn rejects_malformed_actuator_configuration() {
    let cases = [
        (r#"<actuator name="No ID"/>"#, "requires id"),
        (r#"<actuator id="  "/>"#, "requires id"),
        (
            r#"<actuator id="A" value-type="Number"/>"#,
            "invalid value-type",
        ),
        (
            r#"<actuator id="A" value-type-confirmed="maybe"/>"#,
            "invalid value-type-confirmed",
        ),
        (
            r#"<actuator id="A" default-on-double="NaN"/>"#,
            "non-finite default-on-double",
        ),
        (
            r#"<actuator id="A" default-on-double="abc"/>"#,
            "invalid default-on-double",
        ),
        (
            r#"<actuator id="A" interlock-actuator="yes"/>"#,
            "invalid interlock-actuator",
        ),
        (
            r#"<actuator id="A" coordinated-before-read="nope"/>"#,
            "invalid coordinated-before-read",
        ),
        (
            r#"<actuator id="A" coordinated-before-actuate-enum="Sometimes"/>"#,
            "invalid actuator coordination",
        ),
        (
            r#"<actuator id="A" coordinated-after-actuate-enum="Sometimes"/>"#,
            "invalid actuator coordination",
        ),
        (
            r#"<actuator id="A" enabled-actuation="Explode"/>"#,
            "invalid machine-state actuation",
        ),
        (r#"<actuator id="A" version="-1"/>"#, "must not be negative"),
        (r#"<actuator id="A" index="first"/>"#, "invalid index"),
        (
            r#"<actuator id="A"><head-offsets units="Millimeters" x="NaN"/></actuator>"#,
            "non-finite x",
        ),
        (
            r#"<actuator id="A"><safe-z value="1" units="Parsecs"/></actuator>"#,
            "invalid units",
        ),
        (
            r#"<actuator id="A"><interlock-monitor interlock-type="Bad"/></actuator>"#,
            "invalid interlock-type",
        ),
        (
            r#"<actuator id="A"><interlock-monitor conditional-actuator-state="Bad"/></actuator>"#,
            "invalid conditional-actuator-state",
        ),
        (
            r#"<actuator id="A"><interlock-monitor confirmation-good-max="NaN"/></actuator>"#,
            "non-finite confirmation-good-max",
        ),
        (
            r#"<actuator id="A"><actuator-profiles><profile name="P" default-on="maybe"/></actuator-profiles></actuator>"#,
            "invalid default-on",
        ),
    ];
    for (source, message) in cases {
        let error = ReferenceActuator::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_and_empty_actuator_ids_in_machine_configuration() {
    let duplicate = minimal_machine(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1"/>"#,
        r#"<head id="H1"><actuators>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1"/>
           </actuators></head>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &duplicate);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate actuator ID"));

    let missing = minimal_machine(
        "",
        r#"<head id="H1"><actuators>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator"/>
           </actuators></head>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &missing);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("requires id"));

    let bad_mode = minimal_machine(
        r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1" value-type="Broken"/>"#,
        "",
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &bad_mode);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("actuator A1"), "{message}");
    assert!(message.contains("invalid value-type"), "{message}");
}
