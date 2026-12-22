//! Compatibility checks for retired Java motion-control classes: the source
//! classes, wizards and tests are gone, but saved XML using their legacy class
//! names still loads through the Rust models.

use std::{fs, path::Path};

use openpnp::{
    machine::MachineConfiguration,
    model::{ReferenceActuator, ReferenceDriver},
    routes::parse_signalers_xml,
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
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="VAC" name="Vacuum" value-type="Boolean" driver-id="D1" index="0">
            <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
            <interlock-monitor interlock-type="ConfirmInRangeBeforeAxesMove" interlock-axis1-id="AZ" confirmation-good-min="1.0" confirmation-good-max="2.0"/>
            <actuator-profiles actuator1-id="VAC">
              <profiles>
                <profile name="On" default-on="true">
                  <value1 class="java.lang.Boolean">true</value1>
                </profile>
              </profiles>
            </actuator-profiles>
          </actuator>
        </actuators>
      </head>
    </heads>
    <actuators>
      <actuator class="org.openpnp.machine.reference.HttpActuator" id="HTTP" name="HTTP" value-type="String">
        <on-url>http://127.0.0.1:1/on</on-url>
        <off-url>http://127.0.0.1:1/off</off-url>
        <param-url>http://127.0.0.1:1/val/{Val}</param-url>
        <read-url>http://127.0.0.1:1/read</read-url>
        <regex>read:(?&lt;Value&gt;-?\d+)</regex>
      </actuator>
      <actuator class="org.openpnp.machine.reference.ScriptActuator" id="SCRIPT" name="Script" value-type="Double">
        <script-name>toggle.js</script-name>
      </actuator>
      <actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="TEMP" name="Temp" value-type="Double" driver-id="D1">
        <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
      </actuator>
    </actuators>
    <feeders/>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1" units="Millimeters" using-letter-variables="true" supporting-pre-move="false" max-feed-rate="0" remove-comments="true">
        <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {FeedRate:F%.1f}</text></command>
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>ACT {Id} {BooleanValue}</text></command>
      </driver>
      <driver class="org.openpnp.machine.reference.driver.GcodeAsyncDriver" id="D2" units="Millimeters" using-letter-variables="true" communications="tcp" confirmation-flow-control="true" reported-location-confirmation="true">
        <tcp ip-address="127.0.0.1" port="23"/>
        <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f}</text></command>
      </driver>
      <driver class="org.openpnp.machine.reference.driver.NullDriver" id="D3" feed-rate-mm-per-minute="5000"/>
    </drivers>
    <signalers>
      <signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG1" actuator-id="VAC" job-state="FINISHED"/>
      <signaler class="org.openpnp.machine.reference.signaler.SoundSignaler" id="SIG2" enable-error-sound="true" enable-finished-sound="true"/>
    </signalers>
  </machine>
</openpnp-machine>"#;

const REMOVED_MOTION_JAVA: &[&str] = &[
    "src/main/java/org/openpnp/machine/reference/ActuatorInterlockMonitor.java",
    "src/main/java/org/openpnp/machine/reference/HttpActuator.java",
    "src/main/java/org/openpnp/machine/reference/ReferenceActuator.java",
    "src/main/java/org/openpnp/machine/reference/ReferenceActuatorProfiles.java",
    "src/main/java/org/openpnp/machine/reference/ScriptActuator.java",
    "src/main/java/org/openpnp/machine/reference/actuator/ThermistorToLinearSensorActuator.java",
    "src/main/java/org/openpnp/machine/reference/actuator/wizards/ThermistorToLinearSensorActuatorTransforms.java",
    "src/main/java/org/openpnp/machine/reference/driver/AbstractMotionPlanner.java",
    "src/main/java/org/openpnp/machine/reference/driver/AbstractReferenceDriver.java",
    "src/main/java/org/openpnp/machine/reference/driver/GcodeAsyncDriver.java",
    "src/main/java/org/openpnp/machine/reference/driver/GcodeDriver.java",
    "src/main/java/org/openpnp/machine/reference/driver/NullDriver.java",
    "src/main/java/org/openpnp/machine/reference/driver/NullMotionPlanner.java",
    "src/main/java/org/openpnp/machine/reference/driver/ReferenceAdvancedMotionPlanner.java",
    "src/main/java/org/openpnp/machine/reference/driver/ReferenceDriverCommunications.java",
    "src/main/java/org/openpnp/machine/reference/driver/SerialPortCommunications.java",
    "src/main/java/org/openpnp/machine/reference/driver/SimulatedCommunications.java",
    "src/main/java/org/openpnp/machine/reference/driver/TcpCommunications.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/AbstractReferenceDriverConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/GcodeAsyncDriverSettings.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/GcodeDriverConsole.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/GcodeDriverGcodes.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/GcodeDriverSettings.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/ReferenceAdvancedMotionPlannerConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/driver/wizards/ReferenceAdvancedMotionPlannerDiagnosticsWizard.java",
    "src/main/java/org/openpnp/machine/reference/signaler/ActuatorSignaler.java",
    "src/main/java/org/openpnp/machine/reference/signaler/SoundSignaler.java",
    "src/main/java/org/openpnp/machine/reference/signaler/wizards/ActuatorSignalerConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/signaler/wizards/SoundSignalerConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/AbstractActuatorConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/ActuatorInterlockMonitorConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/HttpActuatorConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/ReferenceActuatorConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/ReferenceActuatorProfilesWizard.java",
    "src/main/java/org/openpnp/machine/reference/wizards/ScriptActuatorConfigurationWizard.java",
    "src/main/java/org/openpnp/machine/reference/solutions/GcodeDriverSolutions.java",
    "src/test/java/AdvancedMotionTest.java",
    "src/test/java/GcodeDriverTest.java",
    "src/test/java/HttpActuatorTest.java",
    "src/test/java/org/openpnp/machine/reference/driver/test/TestDriver.java",
];

const REMOVED_MOTION_CLASSES: &[&str] = &[
    "AbstractMotionPlanner",
    "AbstractReferenceDriver",
    "GcodeAsyncDriver",
    "GcodeDriver",
    "NullDriver",
    "NullMotionPlanner",
    "ReferenceAdvancedMotionPlanner",
    "ReferenceDriverCommunications",
    "SerialPortCommunications",
    "SimulatedCommunications",
    "TcpCommunications",
    "AbstractReferenceDriverConfigurationWizard",
    "GcodeAsyncDriverSettings",
    "GcodeDriverConsole",
    "GcodeDriverGcodes",
    "GcodeDriverSettings",
    "ReferenceAdvancedMotionPlannerConfigurationWizard",
    "ReferenceAdvancedMotionPlannerDiagnosticsWizard",
    "ThermistorToLinearSensorActuator",
    "ThermistorToLinearSensorActuatorTransforms",
    "ActuatorInterlockMonitor",
    "HttpActuator",
    "ReferenceActuator",
    "ReferenceActuatorProfiles",
    "ScriptActuator",
    "AbstractActuatorConfigurationWizard",
    "ActuatorInterlockMonitorConfigurationWizard",
    "HttpActuatorConfigurationWizard",
    "ReferenceActuatorConfigurationWizard",
    "ReferenceActuatorProfilesWizard",
    "ScriptActuatorConfigurationWizard",
    "ActuatorSignaler",
    "SoundSignaler",
    "ActuatorSignalerConfigurationWizard",
    "SoundSignalerConfigurationWizard",
    "AdvancedMotionTest",
    "GcodeDriverTest",
    "HttpActuatorTest",
    "TestDriver",
    "GcodeDriverSolutions",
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
fn removed_motion_java_sources_are_gone_and_unreferenced() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in REMOVED_MOTION_JAVA {
        assert!(
            !root.join(path).exists(),
            "retired motion-control Java source still exists: {path}"
        );
    }
    for directory in [
        "src/main/java/org/openpnp/machine/reference/driver",
        "src/main/java/org/openpnp/machine/reference/actuator",
        "src/main/java/org/openpnp/machine/reference/signaler",
        "src/test/java/org/openpnp/machine/reference/driver",
    ] {
        assert!(
            !root.join(directory).exists(),
            "retired motion-control Java package still exists: {directory}"
        );
    }

    let mut files = Vec::new();
    collect_java_files(&root.join("src/main/java"), &mut files);
    collect_java_files(&root.join("src/test/java"), &mut files);
    let mut references = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        let code = java_code_without_comments_or_literals(&source);
        for token in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')) {
            if REMOVED_MOTION_CLASSES.contains(&token) {
                references.push(format!("{}: {token}", file.display()));
            }
        }
    }
    assert!(
        references.is_empty(),
        "Java source still references removed motion-control classes:\n{}",
        references.join("\n")
    );
}

#[test]
fn legacy_motion_machine_xml_loads_after_cutover() {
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
    fs::write(config.join("machine.xml"), MACHINE).unwrap();

    let loaded = MachineConfiguration::load(config).unwrap();
    let gcode = loaded.reference_driver("D1").unwrap();
    assert_eq!(
        gcode.class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.GcodeDriver")
    );
    assert_eq!(gcode.commands.len(), 2);
    let async_driver = loaded.reference_driver("D2").unwrap();
    assert_eq!(
        async_driver.class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.GcodeAsyncDriver")
    );
    assert!(async_driver.confirmation_flow_control);
    assert!(async_driver.reported_location_confirmation);
    let null_driver = loaded.reference_driver("D3").unwrap();
    assert_eq!(
        null_driver.class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.NullDriver")
    );

    let vacuum = loaded.reference_actuator("VAC").unwrap();
    assert_eq!(
        vacuum.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceActuator")
    );
    assert!(vacuum.interlock_monitor.is_some());
    assert!(vacuum.actuator_profiles.is_some());

    let http = loaded.reference_actuator("HTTP").unwrap();
    assert_eq!(
        http.class_name.as_deref(),
        Some("org.openpnp.machine.reference.HttpActuator")
    );
    let script = loaded.reference_actuator("SCRIPT").unwrap();
    assert_eq!(
        script.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ScriptActuator")
    );
    assert_eq!(script.script_name, "toggle.js");
    let temp = loaded.reference_actuator("TEMP").unwrap();
    assert_eq!(
        temp.class_name.as_deref(),
        Some("org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator")
    );

    let signalers = parse_signalers_xml(MACHINE).unwrap();
    assert_eq!(signalers.len(), 2);
    assert_eq!(
        signalers[0].class_name.as_deref(),
        Some("org.openpnp.machine.reference.signaler.ActuatorSignaler")
    );
    assert_eq!(
        signalers[1].class_name.as_deref(),
        Some("org.openpnp.machine.reference.signaler.SoundSignaler")
    );
}

#[test]
fn saved_sample_job_machine_xml_still_loads_and_keeps_motion_models() {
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

    let loaded = MachineConfiguration::load(config).unwrap();
    let driver = loaded.reference_driver("DRV165852d288e966d4").unwrap();
    assert_eq!(
        driver.class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.GcodeAsyncDriver")
    );
    assert!(!driver.commands.is_empty());
    let actuator = loaded.reference_actuator("A1").unwrap();
    assert_eq!(
        actuator.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceActuator")
    );
    let bottom_light = loaded.reference_actuator("ACT16584ca976098384").unwrap();
    assert_eq!(
        bottom_light.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceActuator")
    );
}

#[test]
fn legacy_actuator_documents_parse_with_class_specific_fields() {
    let http = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.HttpActuator" id="H" name="H" value-type="Boolean">
             <on-url>http://localhost/on</on-url>
             <off-url>http://localhost/off</off-url>
             <param-url>http://localhost/set?v={Val}</param-url>
             <read-url>http://localhost/read</read-url>
             <regex>read:(?&lt;Value&gt;\d+)</regex>
           </actuator>"#,
    )
    .unwrap();
    assert_eq!(http.http_on_url, "http://localhost/on");
    assert_eq!(http.http_off_url, "http://localhost/off");
    assert_eq!(http.http_read_url, "http://localhost/read");

    let thermistor = ReferenceActuator::from_xml(
        r#"<actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="T" value-type="Double" scale="2.5" offset="0.5" r2="4700"/> "#,
    )
    .unwrap();
    assert_eq!(thermistor.thermistor_scale, 2.5);
    assert_eq!(thermistor.thermistor_offset, 0.5);
    assert_eq!(thermistor.thermistor_r2, 4700.0);

    let gcode = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D">
             <command type="MOVE_TO_COMMAND"><text>G1 X{X}</text></command>
           </driver>"#,
    )
    .unwrap();
    assert_eq!(gcode.short_class_name(), Some("GcodeDriver"));
    assert_eq!(gcode.commands.len(), 1);
}
