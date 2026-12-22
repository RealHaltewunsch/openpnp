use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    DriverCommandType, DriverCommunications, DriverLineEnding, DriverMotionControlType,
    Identifiable, Length, LengthUnit, Named, ReferenceDriver, SerialDataBits, SerialFlowControl,
    SerialParity, SerialStopBits,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(drivers: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                <drivers>{drivers}</drivers>
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn parses_full_gcode_async_driver_configuration() {
    let driver = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeAsyncDriver"
            id="D1" name="Async" motion-control-type="Simulated3rdOrderControl"
            communications="tcp" connection-keep-alive="true"
            sync-initial-location="true" allow-unhomed-motion="true"
            units="Inches" max-feed-rate="1200" backlash-offset-x="0.5"
            backlash-offset-y="-0.25" backlash-offset-z="0.1" backlash-offset-r="2"
            non-squareness-factor="0.01" backlash-feed-rate-factor="0.2"
            timeout-milliseconds="4000" connect-wait-time-milliseconds="1500"
            dollar-wait-time-milliseconds="75" visual-homing-enabled="false"
            backslash-escaped-characters-enabled="true" remove-comments="true"
            compress-gcode="true" compression-excludes=";()" logging-gcode="true"
            supporting-pre-move="false" using-letter-variables="false"
            infinity-timeout-milliseconds="45000" writer-polling-interval="250"
            writer-queue-timeout="90000" max-commands-queued="250"
            confirmation-flow-control="false" reported-location-confirmation="false"
            interpolation-max-steps="64" interpolation-jerk-steps="8"
            interpolation-time-step="0.002" interpolation-min-step="8">
          <serial line-ending-type="CRLF" port-name="COM7" baud="57600"
              flow-control="RtsCts" data-bits="Seven" stop-bits="Two"
              parity="Even" set-dtr="true" set-rts="true"/>
          <tcp line-ending-type="CR" ip-address="192.168.1.20" port="2323"/>
          <simulated line-ending-type="CRLF"/>
          <homing-fiducial-location units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <detected-firmware>FIRMWARE_NAME:Test</detected-firmware>
          <reported-axes>ok C: X:0 Y:0</reported-axes>
          <configured-axes>X Y Z C</configured-axes>
          <command type="MOVE_TO_COMMAND" head-mountable-id="N1">
            <text>G1 X{X:X%.4f}</text>
            <text>M400</text>
          </command>
          <command type="COMMAND_CONFIRM_REGEX"><text>^ok</text></command>
          <axes><axis id="AX1"/><axis id="AX2"/></axes>
          <junction-deviation value="0.05" units="Millimeters"/>
        </driver>"#,
    )
    .unwrap();
    assert_eq!(driver.id(), "D1");
    assert_eq!(driver.name(), "Async");
    assert_eq!(
        driver.class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.GcodeAsyncDriver")
    );
    assert!(driver.is_gcode_driver());
    assert!(driver.is_async_gcode_driver());
    assert_eq!(
        driver.motion_control_type,
        DriverMotionControlType::Simulated3rdOrderControl
    );
    assert_eq!(driver.communications, DriverCommunications::Tcp);
    assert!(driver.connection_keep_alive);
    assert!(driver.sync_initial_location);
    assert!(driver.allow_unhomed_motion);
    assert_eq!(driver.serial.line_ending, DriverLineEnding::CrLf);
    assert_eq!(driver.serial.port_name, "COM7");
    assert_eq!(driver.serial.baud, 57_600);
    assert_eq!(driver.serial.flow_control, SerialFlowControl::RtsCts);
    assert_eq!(driver.serial.data_bits, SerialDataBits::Seven);
    assert_eq!(driver.serial.stop_bits, SerialStopBits::Two);
    assert_eq!(driver.serial.parity, SerialParity::Even);
    assert!(driver.serial.set_dtr);
    assert!(driver.serial.set_rts);
    assert_eq!(driver.tcp.line_ending, DriverLineEnding::Cr);
    assert_eq!(driver.tcp.ip_address, "192.168.1.20");
    assert_eq!(driver.tcp.port, 2323);
    assert_eq!(driver.simulated.line_ending, DriverLineEnding::CrLf);
    assert_eq!(driver.units, LengthUnit::Inches);
    assert_eq!(driver.max_feed_rate, 1200.0);
    assert_eq!(driver.backlash_offset_x, 0.5);
    assert_eq!(driver.backlash_offset_y, -0.25);
    assert_eq!(driver.backlash_offset_z, 0.1);
    assert_eq!(driver.backlash_offset_r, 2.0);
    assert_eq!(driver.non_squareness_factor, 0.01);
    assert_eq!(driver.backlash_feed_rate_factor, 0.2);
    assert_eq!(driver.timeout_milliseconds, 4000);
    assert_eq!(driver.connect_wait_time_milliseconds, 1500);
    assert_eq!(driver.dollar_wait_time_milliseconds, 75);
    assert!(!driver.visual_homing_enabled);
    assert!(driver.backslash_escaped_characters_enabled);
    assert!(driver.remove_comments);
    assert!(driver.compress_gcode);
    assert_eq!(driver.compression_excludes, ";()");
    assert!(driver.logging_gcode);
    assert!(!driver.supporting_pre_move);
    assert!(!driver.using_letter_variables);
    assert_eq!(driver.infinity_timeout_milliseconds, 45_000);
    assert_eq!(
        driver.detected_firmware.as_deref(),
        Some("FIRMWARE_NAME:Test")
    );
    assert_eq!(driver.reported_axes.as_deref(), Some("ok C: X:0 Y:0"));
    assert_eq!(driver.configured_axes.as_deref(), Some("X Y Z C"));
    assert_eq!(driver.homing_fiducial_location.x(), 1.0);
    assert_eq!(driver.homing_fiducial_location.y(), 2.0);
    assert_eq!(driver.homing_fiducial_location.z(), 3.0);
    assert_eq!(driver.homing_fiducial_location.rotation(), 4.0);
    assert_eq!(driver.writer_polling_interval, 250);
    assert_eq!(driver.writer_queue_timeout, 90_000);
    assert_eq!(driver.max_commands_queued, 250);
    assert!(!driver.confirmation_flow_control);
    assert!(!driver.reported_location_confirmation);
    assert_eq!(driver.interpolation_max_steps, 64);
    assert_eq!(driver.interpolation_jerk_steps, 8);
    assert_eq!(driver.interpolation_time_step, 0.002);
    assert_eq!(driver.interpolation_min_step, 8);
    assert_eq!(
        driver.junction_deviation,
        Length::new(0.05, LengthUnit::Millimeters)
    );
    assert_eq!(driver.bound_axis_ids, ["AX1", "AX2"]);
    assert_eq!(driver.commands.len(), 2);
    let command = driver
        .command(DriverCommandType::MoveToCommand, "N1")
        .unwrap();
    assert_eq!(command.head_mountable_id.as_deref(), Some("N1"));
    assert_eq!(command.lines, ["G1 X{X:X%.4f}", "M400"]);
    assert_eq!(command.text(), "G1 X{X:X%.4f}\nM400");
    let fallback = driver
        .command(DriverCommandType::CommandConfirmRegex, "N1")
        .unwrap();
    assert_eq!(fallback.text(), "^ok");
}

#[test]
fn applies_defaults_and_migrates_legacy_serial_attributes() {
    let defaults = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"/>"#,
    )
    .unwrap();
    assert!(!defaults.is_async_gcode_driver());
    assert_eq!(defaults.name, None);
    assert_eq!(
        defaults.motion_control_type,
        DriverMotionControlType::ToolpathFeedRate
    );
    assert_eq!(defaults.communications, DriverCommunications::Serial);
    assert!(!defaults.connection_keep_alive);
    assert!(!defaults.sync_initial_location);
    assert!(!defaults.allow_unhomed_motion);
    assert_eq!(defaults.serial, Default::default());
    assert_eq!(defaults.tcp, Default::default());
    assert_eq!(defaults.simulated, Default::default());
    assert_eq!(defaults.units, LengthUnit::Millimeters);
    assert_eq!(defaults.max_feed_rate, 1000.0);
    assert_eq!(defaults.backlash_offset_x, -1.0);
    assert_eq!(defaults.backlash_offset_y, -1.0);
    assert_eq!(defaults.backlash_offset_z, 0.0);
    assert_eq!(defaults.backlash_offset_r, 0.0);
    assert_eq!(defaults.non_squareness_factor, 0.0);
    assert_eq!(defaults.backlash_feed_rate_factor, 0.1);
    assert_eq!(defaults.timeout_milliseconds, 20_000);
    assert_eq!(defaults.connect_wait_time_milliseconds, 3000);
    assert_eq!(defaults.dollar_wait_time_milliseconds, 50);
    assert!(defaults.visual_homing_enabled);
    assert!(!defaults.backslash_escaped_characters_enabled);
    assert!(!defaults.remove_comments);
    assert!(!defaults.compress_gcode);
    assert_eq!(defaults.compression_excludes, "[]\"");
    assert!(!defaults.logging_gcode);
    assert!(!defaults.supporting_pre_move);
    assert!(defaults.using_letter_variables);
    assert_eq!(defaults.infinity_timeout_milliseconds, 60_000);
    assert_eq!(defaults.writer_polling_interval, 100);
    assert_eq!(defaults.writer_queue_timeout, 60_000);
    assert_eq!(defaults.max_commands_queued, 1000);
    assert!(defaults.confirmation_flow_control);
    assert!(defaults.reported_location_confirmation);
    assert_eq!(defaults.interpolation_max_steps, 32);
    assert_eq!(defaults.interpolation_jerk_steps, 4);
    assert_eq!(defaults.interpolation_time_step, 0.001);
    assert_eq!(defaults.interpolation_min_step, 16);
    assert_eq!(
        defaults.junction_deviation,
        Length::new(0.02, LengthUnit::Millimeters)
    );
    assert!(defaults.commands.is_empty());
    assert!(defaults.bound_axis_ids.is_empty());

    let legacy = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D2"
            communications="serial" port-name="COM9" baud="9600"
            flowControl="XonXoff" dataBits="Five" stopBits="OnePointFive"
            parity="Odd" setDtr="true" setRts="false">
          <serial port-name="IGNORED" baud="115200"/>
        </driver>"#,
    )
    .unwrap();
    assert_eq!(legacy.serial.port_name, "COM9");
    assert_eq!(legacy.serial.baud, 9600);
    assert_eq!(legacy.serial.flow_control, SerialFlowControl::XonXoff);
    assert_eq!(legacy.serial.data_bits, SerialDataBits::Five);
    assert_eq!(legacy.serial.stop_bits, SerialStopBits::OnePointFive);
    assert_eq!(legacy.serial.parity, SerialParity::Odd);
    assert!(legacy.serial.set_dtr);
    assert!(!legacy.serial.set_rts);

    let null = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.NullDriver" id="N"
            feed-rate-mm-per-minute="20000"/>"#,
    )
    .unwrap();
    assert!(!null.is_gcode_driver());
    assert!(null.is_null_driver());
    assert!(!legacy.is_null_driver());
    assert_eq!(null.null_driver_feed_rate_mm_per_minute, Some(20_000.0));
    assert_eq!(null.null_driver_feed_rate_mm_per_minute(), 20_000.0);
    assert_eq!(
        null.motion_control_type,
        DriverMotionControlType::Full3rdOrderControl
    );
    let bare = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.NullDriver" id="N"/>"#,
    )
    .unwrap();
    assert_eq!(bare.null_driver_feed_rate_mm_per_minute, None);
    assert_eq!(bare.null_driver_feed_rate_mm_per_minute(), 5000.0);
}

#[test]
fn loads_sample_machine_driver_and_axis_bindings() {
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
    let driver = configuration
        .reference_driver("DRV165852d288e966d4")
        .expect("sample driver should be loaded");
    assert_eq!(driver.name(), "GcodeAsyncDriver");
    assert!(driver.is_async_gcode_driver());
    assert_eq!(driver.communications, DriverCommunications::Tcp);
    assert_eq!(driver.tcp.ip_address, "GcodeServer");
    assert_eq!(driver.tcp.port, 23);
    assert_eq!(driver.max_feed_rate, 0.0);
    assert_eq!(driver.timeout_milliseconds, 5000);
    assert_eq!(
        driver.motion_control_type,
        DriverMotionControlType::ModeratedConstantAcceleration
    );
    assert_eq!(driver.commands.len(), 8);
    let move_to = driver
        .command(DriverCommandType::MoveToCommand, "N1")
        .expect("MOVE_TO_COMMAND template");
    assert_eq!(move_to.lines.len(), 1);
    assert!(move_to.lines[0].contains("G1"));
    assert!(driver.bound_axis_ids.len() >= 4);
    assert!(
        driver
            .bound_axis_ids
            .contains(&"AXS160eec8a16c57c98".to_owned())
    );
    assert_eq!(
        configuration
            .machine_configuration()
            .reference_drivers()
            .len(),
        1
    );
}

#[test]
fn loads_starter_null_driver_with_fallback_id() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    for file in ["parts.xml", "packages.xml", "machine.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            directory.path().join(file),
        )
        .unwrap();
    }
    let machine = MachineConfiguration::load(directory.path()).unwrap();
    let driver = machine
        .reference_driver("driver-0")
        .expect("missing driver IDs use stable fallback IDs");
    assert_eq!(driver.short_class_name(), Some("NullDriver"));
    assert_eq!(driver.null_driver_feed_rate_mm_per_minute, Some(20_000.0));
}

#[test]
fn rejects_malformed_driver_configuration() {
    let cases = [
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver"/>"#,
            "requires id",
        ),
        (r#"<driver id="D"/>"#, "requires class"),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" communications="usb"/>"#,
            "invalid communications",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" motion-control-type="Warp"/>"#,
            "invalid motion-control-type",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" max-feed-rate="-1"/>"#,
            "negative driver max-feed-rate",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" max-feed-rate="NaN"/>"#,
            "non-finite max-feed-rate",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" timeout-milliseconds="0"/>"#,
            "timeout-milliseconds must be positive",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" connect-wait-time-milliseconds="-1"/>"#,
            "must not be negative",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" supporting-pre-move="true" using-letter-variables="true"/>"#,
            "cannot enable both using-letter-variables and supporting-pre-move",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" remove-comments="yes"/>"#,
            "invalid remove-comments",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Parsecs"/>"#,
            "invalid units",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" interpolation-time-step="0"/>"#,
            "interpolation-time-step must be positive",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><serial baud="0"/></driver>"#,
            "baud rate must be positive",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><serial line-ending-type="TAB"/></driver>"#,
            "invalid line-ending-type",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><serial flow-control="Magic"/></driver>"#,
            "invalid flow-control",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><tcp port="70000"/></driver>"#,
            "TCP port",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><command type="UNKNOWN_COMMAND"><text>x</text></command></driver>"#,
            "invalid command type",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><command type="MOVE_TO_COMMAND"><text>a</text></command><command type="MOVE_TO_COMMAND"><text>b</text></command></driver>"#,
            "duplicate MOVE_TO_COMMAND",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"><junction-deviation value="NaN" units="Millimeters"/></driver>"#,
            "non-finite length value",
        ),
        (
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" feed-rate-mm-per-minute="-5"/>"#,
            "must not be negative",
        ),
    ];
    for (source, message) in cases {
        let error = ReferenceDriver::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_driver_ids_in_machine_configuration() {
    let duplicate = minimal_machine(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"/>
           <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"/>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &duplicate);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(
        format!("{error:#}").contains("duplicate driver ID"),
        "{error:#}"
    );

    let missing =
        minimal_machine(r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &missing);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("requires id"), "{error:#}");
}

#[test]
fn tolerates_legacy_motion_planner_class_names_in_machine_configuration() {
    for planner in ["NullMotionPlanner", "ReferenceAdvancedMotionPlanner"] {
        let machine = format!(
            r#"<openpnp-machine>
                <machine class="org.openpnp.machine.reference.ReferenceMachine">
                    <motion-planner class="org.openpnp.machine.reference.driver.{planner}" maximum-plan-history="60.0"/>
                    <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"/></drivers>
                </machine>
            </openpnp-machine>"#
        );
        let directory = tempfile::tempdir().unwrap();
        write_minimal(directory.path(), &machine);
        let config = MachineConfiguration::load(directory.path()).unwrap();
        assert_eq!(
            config.reference_driver("D").unwrap().short_class_name(),
            Some("GcodeDriver"),
            "{planner}"
        );
    }
}
