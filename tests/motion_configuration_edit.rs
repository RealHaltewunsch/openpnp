use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::configuration::edit::{
    ActuatorProfileEdit, ActuatorProfileValueEdit, ActuatorValues, DriverCommandEdit, DriverValues,
    MotionLocation, SignalerValues, actuator_values_file, actuator_values_xml, add_actuator,
    add_actuator_xml, add_driver, add_driver_xml, add_signaler, add_signaler_xml,
    driver_values_file, driver_values_xml, remove_actuator, remove_actuator_xml, remove_driver,
    remove_driver_xml, remove_signaler, remove_signaler_xml, signaler_values_file,
    signaler_values_xml, update_actuator, update_actuator_xml, update_driver, update_driver_xml,
    update_signaler, update_signaler_xml,
};
use openpnp::model::LengthUnit;

const MACHINE: &str = r#"<openpnp-machine>
   <machine class="org.openpnp.machine.reference.ReferenceMachine" speed="1.0">
      <!-- machine comment -->
      <heads>
         <head class="org.openpnp.machine.reference.ReferenceHead" id="H1" name="H1">
            <!-- head comment -->
            <nozzles>
               <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1" name="N1">
                  <vacuum-actuator-name>Vac</vacuum-actuator-name>
                  <blow-off-actuator-name>Blow</blow-off-actuator-name>
                  <vacuum-sense-actuator-name>Sense</vacuum-sense-actuator-name>
               </nozzle>
            </nozzles>
            <actuators>
               <!-- head actuator comment -->
               <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="HA" name="HeadAct" value-type="Boolean" driver-id="D1" index="0">
                  <head-offsets units="Millimeters" x="1.0" y="2.0" z="0.0" rotation="0.0"/>
               </actuator>
               <actuator class="org.openpnp.machine.reference.HttpActuator" id="HTTP" name="Light" value-type="String" index="0">
                  <head-offsets units="Millimeters" x="0.0" y="0.0" z="0.0" rotation="0.0"/>
                  <on-url>http://127.0.0.1/on</on-url>
                  <off-url>http://127.0.0.1/off</off-url>
                  <param-url>http://127.0.0.1/param?val={Val}</param-url>
                  <read-url>http://127.0.0.1/read</read-url>
                  <regex>read:(?&lt;Value&gt;-?\d+)</regex>
               </actuator>
            </actuators>
            <cameras>
               <camera class="org.openpnp.machine.reference.camera.ReferenceCamera" id="C1" name="Top" light-actuator-id="BOTLIGHT"/>
            </cameras>
         </head>
      </heads>
      <feeders>
         <feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F1" name="Auto" enabled="true" part-id="P1" actuator-name="Adv" post-pick-actuator-name="Reset"/>
      </feeders>
      <cameras/>
      <actuators>
         <!-- machine actuator comment -->
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="VAC" name="Vac" value-type="Boolean" driver-id="D1" index="0"/>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="BLOW" name="Blow" value-type="Boolean" driver-id="D1" index="1"/>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="SENSE" name="Sense" value-type="Double" driver-id="D1" index="2"/>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ADV" name="Adv" value-type="Boolean" driver-id="D1" index="3"/>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="RESET" name="Reset" value-type="Boolean" driver-id="D1" index="4"/>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="BOTLIGHT" name="BottomLight" value-type="Boolean" driver-id="D1" index="5"/>
         <actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="TEMP" name="Temp" value-type="Double" driver-id="D1" index="1" a="0.001" b="0.0002" c="1e-7" adc-max="4095" v-ref="3.3" r1="0" r2="4700" scale="2.0" offset="-0.5">
            <head-offsets units="Millimeters" x="0.0" y="0.0" z="0.0" rotation="0.0"/>
            <safe-z value="5.0" units="Millimeters"/>
         </actuator>
         <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="LED" name="Led" value-type="Profile" driver-id="D1" index="0">
            <head-offsets units="Millimeters" x="0.0" y="0.0" z="0.0" rotation="0.0"/>
            <interlock-monitor interlock-type="ConfirmInRangeBeforeAxesMove" interlock-axis1-id="X" confirmation-good-min="1.0" confirmation-good-max="2.0" confirmation-by-regex="false" conditional-actuator-id="VAC" conditional-actuator-state="SwitchedOn" conditional-speed-min="0.0" conditional-speed-max="1.0">
               <confirmation-pattern>READY</confirmation-pattern>
            </interlock-monitor>
            <actuator-profiles actuator1-id="VAC" actuator2-id="ADV">
               <profiles>
                  <profile name="On" default-on="true">
                     <value1 class="java.lang.Boolean">true</value1>
                     <value2 class="java.lang.String">A</value2>
                  </profile>
                  <profile name="Off" default-off="true"/>
               </profiles>
            </actuator-profiles>
         </actuator>
         <actuator class="org.openpnp.machine.reference.ScriptActuator" id="SCRIPT" name="Script" value-type="Boolean" index="0">
            <head-offsets units="Millimeters" x="0.0" y="0.0" z="0.0" rotation="0.0"/>
            <script-name>toggle.js</script-name>
         </actuator>
      </actuators>
      <drivers>
         <!-- driver comment -->
         <driver class="org.openpnp.machine.reference.driver.GcodeAsyncDriver" id="D1" name="Main" motion-control-type="ModeratedConstantAcceleration" communications="tcp" connection-keep-alive="false" units="Millimeters" max-feed-rate="0" timeout-milliseconds="5000" connect-wait-time-milliseconds="3000" visual-homing-enabled="true" remove-comments="true" supporting-pre-move="false" using-letter-variables="true" writer-polling-interval="100" writer-queue-timeout="60000" max-commands-queued="1000" confirmation-flow-control="true" reported-location-confirmation="true" interpolation-max-steps="32" interpolation-jerk-steps="4" interpolation-time-step="0.001" interpolation-min-step="16">
            <serial line-ending-type="LF" port-name="" baud="115200" flow-control="Off" data-bits="Eight" stop-bits="One" parity="None" set-dtr="false" set-rts="false"/>
            <tcp line-ending-type="LF" ip-address="GcodeServer" port="23"/>
            <simulated line-ending-type="LF"/>
            <homing-fiducial-location units="Millimeters" x="0.0" y="0.0" z="0.0" rotation="0.0"/>
            <command type="COMMAND_CONFIRM_REGEX"><text><![CDATA[^ok.*]]></text></command>
            <command type="MOVE_TO_COMMAND"><text><![CDATA[G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {FeedRate:F%.2f}]]></text></command>
            <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A1"><text><![CDATA[ACT {Id} {BooleanValue}]]></text></command>
            <junction-deviation value="0.02" units="Millimeters"/>
         </driver>
         <driver class="org.openpnp.machine.reference.driver.NullDriver" id="D2" name="Sim" feed-rate-mm-per-minute="5000.0"/>
      </drivers>
      <axes>
         <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AX" name="X" type="X" driver-id="D1" letter="X"/>
         <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AY" name="Y" type="Y" driver-id="D1" letter="Y"/>
         <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="AZ" name="Z" type="Z" driver-id="D1" letter="Z"/>
      </axes>
      <signalers>
         <signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG1" name="RunLight" actuator-id="VAC" job-state="RUNNING"/>
         <signaler class="org.openpnp.machine.reference.signaler.SoundSignaler" id="SIG2" name="Sound" enable-error-sound="true" enable-finished-sound="false"/>
      </signalers>
   </machine>
</openpnp-machine>"#;

fn driver<'a>(values: &'a [DriverValues], id: &str) -> &'a DriverValues {
    values
        .iter()
        .find(|value| value.id == id)
        .unwrap_or_else(|| panic!("missing driver {id}"))
}

fn actuator<'a>(values: &'a [ActuatorValues], id: &str) -> &'a ActuatorValues {
    values
        .iter()
        .find(|value| value.id == id)
        .unwrap_or_else(|| panic!("missing actuator {id}"))
}

fn signaler<'a>(values: &'a [SignalerValues], id: &str) -> &'a SignalerValues {
    values
        .iter()
        .find(|value| value.id == id)
        .unwrap_or_else(|| panic!("missing signaler {id}"))
}

fn assert_machine_parses(source: &str) {
    let directory = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            directory.path().join(file),
        )
        .unwrap();
    }
    fs::write(directory.path().join("machine.xml"), source).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.warnings().is_empty());
}

#[test]
fn parses_driver_values_and_keeps_noop_update_byte_identical() {
    let drivers = driver_values_xml(MACHINE).unwrap();
    assert_eq!(drivers.len(), 2);

    let main = driver(&drivers, "D1");
    assert_eq!(
        main.class_name,
        "org.openpnp.machine.reference.driver.GcodeAsyncDriver"
    );
    assert_eq!(main.class_short_name(), "GcodeAsyncDriver");
    assert_eq!(main.name.as_deref(), Some("Main"));
    assert_eq!(
        main.motion_control_type.as_deref(),
        Some("ModeratedConstantAcceleration")
    );
    assert_eq!(main.communications.as_deref(), Some("tcp"));
    assert_eq!(main.units, Some(LengthUnit::Millimeters));
    assert_eq!(main.max_feed_rate, Some(0.0));
    assert_eq!(main.timeout_milliseconds, Some(5000));
    assert_eq!(main.serial_port_name.as_deref(), Some(""));
    assert_eq!(main.serial_baud, Some(115200));
    assert_eq!(main.tcp_ip_address.as_deref(), Some("GcodeServer"));
    assert_eq!(main.tcp_port, Some(23));
    assert_eq!(main.writer_polling_interval, Some(100));
    assert_eq!(main.max_commands_queued, Some(1000));
    assert_eq!(main.interpolation_min_step, Some(16));
    assert_eq!(
        main.homing_fiducial_location,
        Some(MotionLocation {
            units: LengthUnit::Millimeters,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation: 0.0,
        })
    );
    assert_eq!(main.junction_deviation.unwrap().value(), 0.02);
    assert_eq!(
        main.commands,
        vec![
            DriverCommandEdit {
                command_type: "COMMAND_CONFIRM_REGEX".to_owned(),
                head_mountable_id: None,
                lines: vec!["^ok.*".to_owned()],
            },
            DriverCommandEdit {
                command_type: "MOVE_TO_COMMAND".to_owned(),
                head_mountable_id: None,
                lines: vec!["G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {FeedRate:F%.2f}".to_owned()],
            },
            DriverCommandEdit {
                command_type: "ACTUATE_BOOLEAN_COMMAND".to_owned(),
                head_mountable_id: Some("A1".to_owned()),
                lines: vec!["ACT {Id} {BooleanValue}".to_owned()],
            },
        ]
    );

    let simulated = driver(&drivers, "D2");
    assert_eq!(simulated.class_short_name(), "NullDriver");
    assert_eq!(simulated.feed_rate_mm_per_minute, Some(5000.0));
    assert!(simulated.commands.is_empty());

    for values in &drivers {
        values.validate().unwrap();
        assert_eq!(update_driver_xml(MACHINE, values).unwrap(), MACHINE);
    }
    assert!(MACHINE.contains("<!-- driver comment -->"));
    assert_eq!(
        driver_values_xml(&update_driver_xml(MACHINE, &drivers[0]).unwrap()).unwrap(),
        drivers
    );
}

#[test]
fn updates_driver_fields_and_commands_losslessly() {
    let drivers = driver_values_xml(MACHINE).unwrap();
    let mut main = driver(&drivers, "D1").clone();
    main.name = Some("Renamed".to_owned());
    main.communications = Some("serial".to_owned());
    main.remove_comments = Some(false);
    main.max_feed_rate = Some(1500.0);
    main.timeout_milliseconds = Some(7000);
    main.serial_port_name = Some("COM3".to_owned());
    main.serial_baud = Some(250_000);
    main.serial_parity = Some("Even".to_owned());
    main.tcp_port = Some(4000);
    main.tcp_ip_address = Some("127.0.0.1".to_owned());
    main.compression_excludes = Some("M114,M115".to_owned());
    main.feed_rate_mm_per_minute = Some(1200.0);
    main.writer_polling_interval = Some(50);
    main.commands = vec![
        DriverCommandEdit {
            command_type: "COMMAND_CONFIRM_REGEX".to_owned(),
            head_mountable_id: None,
            lines: vec!["^ok$".to_owned()],
        },
        DriverCommandEdit {
            command_type: "GET_POSITION_COMMAND".to_owned(),
            head_mountable_id: Some("H1".to_owned()),
            lines: vec!["M114".to_owned(), "M400".to_owned()],
        },
    ];

    let updated = update_driver_xml(MACHINE, &main).unwrap();
    assert!(updated.contains("<!-- driver comment -->"));
    assert!(updated.contains("<!-- machine comment -->"));
    assert!(updated.contains("<!-- head actuator comment -->"));
    assert!(updated.contains(r#"name="Renamed""#));
    assert!(updated.contains(r#"communications="serial""#));
    assert!(updated.contains(r#"remove-comments="false""#));
    assert!(updated.contains(r#"max-feed-rate="1500""#));
    assert!(updated.contains(r#"timeout-milliseconds="7000""#));
    assert!(updated.contains(r#"port-name="COM3""#));
    assert!(updated.contains(r#"baud="250000""#));
    assert!(updated.contains(r#"parity="Even""#));
    assert!(updated.contains(r#"port="4000""#));
    assert!(updated.contains(r#"ip-address="127.0.0.1""#));
    assert!(updated.contains(r#"compression-excludes="M114,M115""#));
    assert!(updated.contains(r#"feed-rate-mm-per-minute="1200""#));
    assert!(updated.contains(r#"writer-polling-interval="50""#));
    assert!(updated.contains("<text>^ok$</text>"));
    assert!(updated.contains(r#"<command type="GET_POSITION_COMMAND" head-mountable-id="H1">"#));
    assert!(updated.contains("<text>M114</text><text>M400</text>"));
    assert!(!updated.contains("CDATA[^ok.*]]"));
    assert!(!updated.contains("ACTUATE_BOOLEAN_COMMAND"));
    // Other markup in the driver is untouched.
    assert!(updated.contains("<junction-deviation value=\"0.02\" units=\"Millimeters\"/>"));
    assert!(updated.contains("<serial line-ending-type=\"LF\""));

    let final_driver = DriverValues::from_xml(&updated, "D1").unwrap();
    assert_eq!(final_driver, main);
    assert_eq!(update_driver_xml(&updated, &main).unwrap(), updated);
    assert_machine_parses(&updated);

    // Clearing an optional communication section removes only that element.
    let mut cleared = final_driver.clone();
    cleared.tcp_ip_address = None;
    cleared.tcp_port = None;
    cleared.tcp_line_ending = None;
    let updated = update_driver_xml(&updated, &cleared).unwrap();
    assert!(!updated.contains("<tcp "));
    assert!(updated.contains("<serial "));
    assert_eq!(DriverValues::from_xml(&updated, "D1").unwrap(), cleared);
}

#[test]
fn adds_and_removes_drivers_with_validation_and_reference_protection() {
    let mut added = DriverValues::default_for_class("D3", "GcodeDriver");
    added.name = Some("New".to_owned());
    added.commands = vec![DriverCommandEdit {
        command_type: "HOME_COMMAND".to_owned(),
        head_mountable_id: None,
        lines: vec!["G28".to_owned()],
    }];
    added.validate().unwrap();
    let updated = add_driver_xml(MACHINE, &added).unwrap();
    assert!(
        updated.contains(r#"class="org.openpnp.machine.reference.driver.GcodeDriver" id="D3""#)
    );
    assert!(updated.contains("<text>G28</text>"));
    let saved = DriverValues::from_xml(&updated, "D3").unwrap();
    assert_eq!(saved, added);
    assert_eq!(update_driver_xml(&updated, &added).unwrap(), updated);
    assert_machine_parses(&updated);

    // Duplicate IDs and unsupported short class names are rejected.
    assert!(
        add_driver_xml(&updated, &added)
            .unwrap_err()
            .to_string()
            .contains("duplicate driver ID")
    );
    let bogus = DriverValues::default_for_class("D4", "BogusDriver");
    assert!(
        bogus
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unsupported driver class")
    );

    // Valid defaults for all supported classes are parseable.
    let mut source = MACHINE.to_owned();
    for (index, class) in ["GcodeDriver", "GcodeAsyncDriver", "NullDriver"]
        .iter()
        .enumerate()
    {
        let values = DriverValues::default_for_class(format!("NEW-{index}"), class);
        values.validate().unwrap();
        source = add_driver_xml(&source, &values).unwrap();
        assert_eq!(
            DriverValues::from_xml(&source, &format!("NEW-{index}")).unwrap(),
            values
        );
    }

    // Unreferenced drivers can be removed; bound drivers are protected.
    let error = remove_driver_xml(&source, "D1").unwrap_err().to_string();
    assert!(error.contains("referenced by"), "{error}");
    assert!(error.contains("driver-id"), "{error}");
    let removed = remove_driver_xml(&source, "D2").unwrap();
    assert!(!removed.contains(r#"id="D2""#));
    assert!(removed.contains(r#"id="D1""#));
    assert!(
        remove_driver_xml(&removed, "MISSING")
            .unwrap_err()
            .to_string()
            .contains("unknown driver")
    );
}

#[test]
fn driver_send_on_change_fields_and_firmware_diagnostics_round_trip_losslessly() {
    let source = MACHINE.replace(
        "            <junction-deviation",
        "            <send-on-change-feed-rate send-on-change=\"true\" relative-deviation=\"0.001\" variable=\"FeedRate\"/>\n            <send-on-change-acceleration/>\n            <detected-firmware>FW 1</detected-firmware>\n            <reported-axes>X:0 Y:0</reported-axes>\n            <configured-axes>AXES: X Y</configured-axes>\n            <junction-deviation",
    );
    let mut main = DriverValues::from_xml(&source, "D1").unwrap();
    assert_eq!(main.send_on_change_feed_rate, Some(true));
    assert_eq!(main.send_on_change_acceleration, None);
    assert_eq!(main.send_on_change_jerk, None);
    assert_eq!(
        main.firmware_configuration.as_deref(),
        Some("FW 1\n\nX:0 Y:0\n\nAXES: X Y")
    );
    assert_eq!(update_driver_xml(&source, &main).unwrap(), source);

    // Changing a boolean preserves the other SendOnChange attributes, turns
    // an attribute-less child into an explicit value, removes the element for
    // None, and adds new elements with the Java defaults.
    main.send_on_change_feed_rate = Some(false);
    main.send_on_change_acceleration = Some(true);
    main.send_on_change_jerk = Some(false);
    let updated = update_driver_xml(&source, &main).unwrap();
    assert!(updated.contains(
        "<send-on-change-feed-rate send-on-change=\"false\" relative-deviation=\"0.001\" variable=\"FeedRate\"/>"
    ));
    assert!(updated.contains("<send-on-change-acceleration send-on-change=\"true\"/>"));
    assert!(updated.contains(
        "<send-on-change-jerk send-on-change=\"false\" relative-deviation=\"0.001\" variable=\"Jerk\"/>"
    ));
    assert!(updated.contains("<detected-firmware>FW 1</detected-firmware>"));
    assert_eq!(DriverValues::from_xml(&updated, "D1").unwrap(), main);
    assert_eq!(update_driver_xml(&updated, &main).unwrap(), updated);
    assert_machine_parses(&updated);

    // None removes the element; absent attribute and explicit false stay
    // distinguishable on round-trip.
    main.send_on_change_feed_rate = None;
    main.send_on_change_acceleration = None;
    main.send_on_change_jerk = Some(true);
    let removed = update_driver_xml(&updated, &main).unwrap();
    assert!(!removed.contains("<send-on-change-feed-rate"));
    assert!(!removed.contains("<send-on-change-acceleration"));
    assert_eq!(DriverValues::from_xml(&removed, "D1").unwrap(), main);

    let attrless = MACHINE.replace(
        "            <junction-deviation",
        "            <send-on-change-feed-rate relative-deviation=\"0.001\" variable=\"FeedRate\"/>\n            <junction-deviation",
    );
    let mut attrless_values = DriverValues::from_xml(&attrless, "D1").unwrap();
    assert_eq!(attrless_values.send_on_change_feed_rate, None);
    assert_eq!(
        update_driver_xml(&attrless, &attrless_values).unwrap(),
        attrless
    );
    attrless_values.send_on_change_feed_rate = Some(false);
    let explicit = update_driver_xml(&attrless, &attrless_values).unwrap();
    assert!(explicit.contains(
        "<send-on-change-feed-rate send-on-change=\"false\" relative-deviation=\"0.001\" variable=\"FeedRate\"/>"
    ));
    assert_eq!(
        DriverValues::from_xml(&explicit, "D1").unwrap(),
        attrless_values
    );

    // Adding a driver writes explicit SendOnChange elements and defaults.
    let mut added = DriverValues::default_for_class("D3", "GcodeDriver");
    added.send_on_change_feed_rate = Some(true);
    added.send_on_change_jerk = Some(false);
    let added_source = add_driver_xml(MACHINE, &added).unwrap();
    assert_eq!(DriverValues::from_xml(&added_source, "D3").unwrap(), added);
    assert!(added_source.contains(
        "<send-on-change-jerk send-on-change=\"false\" relative-deviation=\"0.001\" variable=\"Jerk\"/>"
    ));

    // Firmware diagnostics are read-only and firmware text rejects invalid XML.
    let mut changed_firmware = main.clone();
    changed_firmware.firmware_configuration = Some("other".to_owned());
    assert!(
        update_driver_xml(&removed, &changed_firmware)
            .unwrap_err()
            .to_string()
            .contains("firmware-configuration is read-only")
    );
    let mut added_with_firmware = DriverValues::default_for_class("D4", "GcodeDriver");
    added_with_firmware.firmware_configuration = Some("FW".to_owned());
    assert!(
        add_driver_xml(MACHINE, &added_with_firmware)
            .unwrap_err()
            .to_string()
            .contains("firmware-configuration is read-only")
    );
    let mut bad_firmware = DriverValues::default_for_class("D5", "GcodeDriver");
    bad_firmware.firmware_configuration = Some("bad\u{0001}".to_owned());
    assert!(
        bad_firmware
            .validate()
            .unwrap_err()
            .to_string()
            .contains("invalid XML character")
    );
}

#[test]
fn edits_preserved_driver_backlash_geometry_timeout_and_homing_fields() {
    let source = MACHINE.replace(
        r#"id="D1" name="Main""#,
        r#"id="D1" name="Main" custom-flag="keep""#,
    );
    let mut values = DriverValues::from_xml(&source, "D1").unwrap();
    assert_eq!(values.backlash_offset_x, None);
    assert_eq!(values.backlash_offset_y, None);
    assert_eq!(values.backlash_offset_z, None);
    assert_eq!(values.backlash_offset_r, None);
    assert_eq!(values.non_squareness_factor, None);
    assert_eq!(values.backlash_feed_rate_factor, None);
    assert_eq!(values.infinity_timeout_milliseconds, None);
    assert_eq!(
        values.homing_fiducial_location,
        Some(MotionLocation {
            units: LengthUnit::Millimeters,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation: 0.0,
        })
    );
    assert_eq!(update_driver_xml(&source, &values).unwrap(), source);

    values.backlash_offset_x = Some(-0.5);
    values.backlash_offset_y = Some(-1.25);
    values.backlash_offset_z = Some(0.1);
    values.backlash_offset_r = Some(2.5);
    values.non_squareness_factor = Some(0.015);
    values.backlash_feed_rate_factor = Some(0.25);
    values.infinity_timeout_milliseconds = Some(45_000);
    values.homing_fiducial_location = Some(MotionLocation {
        units: LengthUnit::Inches,
        x: 1.5,
        y: 2.25,
        z: 0.5,
        rotation: 90.0,
    });
    values.validate().unwrap();

    let updated = update_driver_xml(&source, &values).unwrap();
    assert!(updated.contains(r#"backlash-offset-x="-0.5""#));
    assert!(updated.contains(r#"backlash-offset-y="-1.25""#));
    assert!(updated.contains(r#"backlash-offset-z="0.1""#));
    assert!(updated.contains(r#"backlash-offset-r="2.5""#));
    assert!(updated.contains(r#"non-squareness-factor="0.015""#));
    assert!(updated.contains(r#"backlash-feed-rate-factor="0.25""#));
    assert!(updated.contains(r#"infinity-timeout-milliseconds="45000""#));
    assert!(updated.contains(
        r#"<homing-fiducial-location units="Inches" x="1.5" y="2.25" z="0.5" rotation="90"/>"#
    ));
    assert!(updated.contains(r#"custom-flag="keep""#));
    assert!(updated.contains("<!-- driver comment -->"));
    assert!(updated.contains("<!-- machine comment -->"));
    assert_eq!(DriverValues::from_xml(&updated, "D1").unwrap(), values);
    assert_eq!(update_driver_xml(&updated, &values).unwrap(), updated);
    assert_machine_parses(&updated);

    let mut negative_factor = values.clone();
    negative_factor.backlash_feed_rate_factor = Some(-0.1);
    assert!(
        negative_factor
            .validate()
            .unwrap_err()
            .to_string()
            .contains("backlash-feed-rate-factor must not be negative")
    );
    assert!(
        update_driver_xml(&updated, &negative_factor)
            .unwrap_err()
            .to_string()
            .contains("backlash-feed-rate-factor must not be negative")
    );

    let mut zero_timeout = values.clone();
    zero_timeout.infinity_timeout_milliseconds = Some(0);
    assert!(
        zero_timeout
            .validate()
            .unwrap_err()
            .to_string()
            .contains("infinity-timeout-milliseconds must be positive")
    );

    let mut non_finite = values.clone();
    non_finite.non_squareness_factor = Some(f64::NAN);
    assert!(
        non_finite
            .validate()
            .unwrap_err()
            .to_string()
            .contains("non-squareness-factor must be finite")
    );
}

#[test]
fn parses_actuator_values_including_head_scope_and_class_fields() {
    let actuators = actuator_values_xml(MACHINE).unwrap();
    assert_eq!(actuators.len(), 11);

    let ha = actuator(&actuators, "HA");
    assert_eq!(ha.head_id.as_deref(), Some("H1"));
    assert_eq!(ha.head_offsets.unwrap().x, 1.0);
    assert_eq!(ha.head_offsets.unwrap().y, 2.0);
    assert_eq!(ha.driver_id.as_deref(), Some("D1"));
    assert_eq!(ha.value_type.as_deref(), Some("Boolean"));
    assert_eq!(ha.index, Some(0));

    let http = actuator(&actuators, "HTTP");
    assert_eq!(http.head_id.as_deref(), Some("H1"));
    assert_eq!(http.class_short_name(), "HttpActuator");
    assert_eq!(
        http.settings.http_on_url.as_deref(),
        Some("http://127.0.0.1/on")
    );
    assert_eq!(
        http.settings.http_off_url.as_deref(),
        Some("http://127.0.0.1/off")
    );
    assert_eq!(
        http.settings.http_param_url.as_deref(),
        Some("http://127.0.0.1/param?val={Val}")
    );
    assert_eq!(
        http.settings.http_read_url.as_deref(),
        Some("http://127.0.0.1/read")
    );
    assert_eq!(
        http.settings.http_regex.as_deref(),
        Some(r"read:(?<Value>-?\d+)")
    );

    let temp = actuator(&actuators, "TEMP");
    assert_eq!(temp.head_id, None);
    assert_eq!(temp.class_short_name(), "ThermistorToLinearSensorActuator");
    assert_eq!(temp.settings.thermistor_a, Some(0.001));
    assert_eq!(temp.settings.thermistor_adc_max, Some(4095.0));
    assert_eq!(temp.settings.thermistor_v_ref, Some(3.3));
    assert_eq!(temp.settings.thermistor_r2, Some(4700.0));
    assert_eq!(temp.settings.thermistor_scale, Some(2.0));
    assert_eq!(temp.settings.thermistor_offset, Some(-0.5));
    assert_eq!(temp.safe_z.unwrap().value(), 5.0);

    let led = actuator(&actuators, "LED");
    let interlock = led.settings.interlock_monitor.as_ref().unwrap();
    assert_eq!(
        interlock.interlock_type.as_deref(),
        Some("ConfirmInRangeBeforeAxesMove")
    );
    assert_eq!(interlock.interlock_axis1_id.as_deref(), Some("X"));
    assert_eq!(interlock.confirmation_good_min, Some(1.0));
    assert_eq!(interlock.confirmation_good_max, Some(2.0));
    assert_eq!(interlock.confirmation_pattern.as_deref(), Some("READY"));
    assert_eq!(interlock.confirmation_by_regex, Some(false));
    assert_eq!(interlock.conditional_actuator_id.as_deref(), Some("VAC"));
    assert_eq!(
        interlock.conditional_actuator_state.as_deref(),
        Some("SwitchedOn")
    );
    assert_eq!(interlock.conditional_speed_max, Some(1.0));
    let profiles = led.settings.actuator_profiles.as_ref().unwrap();
    assert_eq!(profiles.actuator_ids[0].as_deref(), Some("VAC"));
    assert_eq!(profiles.actuator_ids[1].as_deref(), Some("ADV"));
    assert_eq!(profiles.profiles.len(), 2);
    assert_eq!(profiles.profiles[0].name, "On");
    assert!(profiles.profiles[0].default_on);
    assert_eq!(
        profiles.profiles[0].value1,
        Some(ActuatorProfileValueEdit {
            class_name: Some("java.lang.Boolean".to_owned()),
            value: "true".to_owned(),
        })
    );
    assert_eq!(
        profiles.profiles[0].value2,
        Some(ActuatorProfileValueEdit {
            class_name: Some("java.lang.String".to_owned()),
            value: "A".to_owned(),
        })
    );
    assert!(profiles.profiles[1].default_off);

    let script = actuator(&actuators, "SCRIPT");
    assert_eq!(script.settings.script_name.as_deref(), Some("toggle.js"));

    for values in &actuators {
        values.validate().unwrap();
        assert_eq!(update_actuator_xml(MACHINE, values).unwrap(), MACHINE);
    }
}

#[test]
fn updates_actuator_fields_class_settings_interlock_and_profiles_losslessly() {
    let actuators = actuator_values_xml(MACHINE).unwrap();

    // Head-mounted HTTP actuator.
    let mut http = actuator(&actuators, "HTTP").clone();
    http.name = Some("TopLight".to_owned());
    http.driver_id = Some("D1".to_owned());
    http.settings.http_read_url = Some("http://127.0.0.1/status".to_owned());
    http.settings.http_regex = Some(r"value=(?<Value>\d+)".to_owned());
    http.settings.http_param_url = None;
    http.head_offsets = Some(MotionLocation {
        units: LengthUnit::Millimeters,
        x: 3.0,
        y: 4.0,
        z: 0.0,
        rotation: 0.0,
    });
    let updated = update_actuator_xml(MACHINE, &http).unwrap();
    assert!(updated.contains(r#"name="TopLight""#));
    assert!(updated.contains(r#"driver-id="D1""#));
    assert!(updated.contains("<read-url>http://127.0.0.1/status</read-url>"));
    assert!(updated.contains("<regex>value=(?&lt;Value&gt;\\d+)</regex>"));
    assert!(!updated.contains("<param-url>"));
    assert!(
        updated
            .contains(r#"<head-offsets units="Millimeters" x="3" y="4" z="0.0" rotation="0.0"/>"#)
    );
    assert!(updated.contains("<!-- head actuator comment -->"));
    assert!(updated.contains("<!-- machine comment -->"));
    assert_eq!(ActuatorValues::from_xml(&updated, "HTTP").unwrap(), http);
    assert_eq!(update_actuator_xml(&updated, &http).unwrap(), updated);

    // Thermistor attributes and safe-z.
    let mut temp = actuator(&actuators, "TEMP").clone();
    temp.settings.thermistor_scale = Some(1.5);
    temp.settings.thermistor_adc_max = Some(1023.0);
    temp.safe_z = Some(openpnp::model::Length::new(3.0, LengthUnit::Millimeters));
    let updated = update_actuator_xml(&updated, &temp).unwrap();
    assert!(updated.contains(r#"scale="1.5""#));
    assert!(updated.contains(r#"adc-max="1023""#));
    assert!(updated.contains(r#"<safe-z value="3" units="Millimeters"/>"#));
    assert_eq!(ActuatorValues::from_xml(&updated, "TEMP").unwrap(), temp);
    assert_eq!(update_actuator_xml(&updated, &temp).unwrap(), updated);

    // Interlock monitor and profiles are replaced as complete child elements.
    let mut led = actuator(&actuators, "LED").clone();
    let interlock = led.settings.interlock_monitor.as_mut().unwrap();
    interlock.interlock_type = Some("ConfirmMatchAfterAxesMove".to_owned());
    interlock.confirmation_good_min = None;
    interlock.confirmation_good_max = None;
    interlock.interlock_axis1_id = None;
    interlock.conditional_actuator_id = None;
    interlock.confirmation_pattern = Some("OK:.*".to_owned());
    interlock.confirmation_by_regex = Some(true);
    let profiles = led.settings.actuator_profiles.as_mut().unwrap();
    profiles.actuator_ids[2] = Some("BOTLIGHT".to_owned());
    profiles.profiles[0].value2 = Some(ActuatorProfileValueEdit {
        class_name: Some("java.lang.String".to_owned()),
        value: "B".to_owned(),
    });
    profiles.profiles.push(ActuatorProfileEdit {
        name: "Burst".to_owned(),
        default_on: false,
        default_off: false,
        value1: Some(ActuatorProfileValueEdit {
            class_name: Some("java.lang.Boolean".to_owned()),
            value: "true".to_owned(),
        }),
        value2: None,
        value3: None,
        value4: None,
        value5: None,
        value6: None,
    });
    let updated = update_actuator_xml(&updated, &led).unwrap();
    assert!(updated.contains(r#"interlock-type="ConfirmMatchAfterAxesMove""#));
    assert!(updated.contains(r#"confirmation-by-regex="true""#));
    assert!(updated.contains("<confirmation-pattern>OK:.*</confirmation-pattern>"));
    assert!(!updated.contains("conditional-actuator-id"));
    assert!(updated.contains(r#"actuator3-id="BOTLIGHT""#));
    assert!(updated.contains(r#"<value2 class="java.lang.String">B</value2>"#));
    assert!(updated.contains(r#"<profile name="Burst">"#));
    assert_eq!(ActuatorValues::from_xml(&updated, "LED").unwrap(), led);
    assert_eq!(update_actuator_xml(&updated, &led).unwrap(), updated);

    // Removing an optional child element.
    let mut script = actuator(&actuators, "SCRIPT").clone();
    script.settings.script_name = None;
    let updated = update_actuator_xml(&updated, &script).unwrap();
    assert!(!updated.contains("<script-name>"));
    assert_eq!(
        ActuatorValues::from_xml(&updated, "SCRIPT").unwrap(),
        script
    );
    assert_machine_parses(&updated);
}

#[test]
fn adds_actuators_to_machine_and_head_and_removes_unreferenced_ones() {
    let mut added = ActuatorValues::default_for_class("NEW", "HttpActuator");
    added.name = Some("NewLight".to_owned());
    added.driver_id = Some("D1".to_owned());
    added.settings.http_on_url = Some("http://127.0.0.1/new/on".to_owned());
    added.settings.http_read_url = Some("http://127.0.0.1/read".to_owned());
    added.settings.http_regex = Some(r"read:(?<Value>\d+)".to_owned());
    added.validate().unwrap();
    let updated = add_actuator_xml(MACHINE, &added).unwrap();
    assert!(updated.contains(r#"class="org.openpnp.machine.reference.HttpActuator" id="NEW""#));
    assert!(updated.contains("<on-url>http://127.0.0.1/new/on</on-url>"));
    let saved = ActuatorValues::from_xml(&updated, "NEW").unwrap();
    assert_eq!(saved, added);
    assert_eq!(update_actuator_xml(&updated, &added).unwrap(), updated);
    assert_machine_parses(&updated);

    // Head-scoped actuator.
    let mut head_added = ActuatorValues::default_for_class("HT", "ReferenceActuator");
    head_added.head_id = Some("H1".to_owned());
    head_added.name = Some("HeadTool".to_owned());
    head_added.driver_id = Some("D1".to_owned());
    let updated = add_actuator_xml(&updated, &head_added).unwrap();
    let saved_head = ActuatorValues::from_xml(&updated, "HT").unwrap();
    assert_eq!(saved_head.head_id.as_deref(), Some("H1"));
    assert_eq!(saved_head, head_added);
    assert_machine_parses(&updated);

    // Missing wrappers are created on add.
    let minimal = "<openpnp-machine>\n   <machine>\n      <!-- keep -->\n      <heads>\n         <head id=\"H1\"/>\n      </heads>\n   </machine>\n</openpnp-machine>";
    let mut machine_level = ActuatorValues::default_for_class("M1", "ReferenceActuator");
    machine_level.name = Some("MachineTool".to_owned());
    let created = add_actuator_xml(minimal, &machine_level).unwrap();
    assert!(created.contains("<!-- keep -->"));
    assert!(created.contains("<actuators><actuator"));
    let mut in_head = ActuatorValues::default_for_class("H2", "ReferenceActuator");
    in_head.head_id = Some("H1".to_owned());
    let created = add_actuator_xml(&created, &in_head).unwrap();
    assert!(created.contains("<head id=\"H1\"><actuators><actuator"));
    assert_eq!(
        ActuatorValues::from_xml(&created, "M1").unwrap().head_id,
        None
    );
    assert_eq!(
        ActuatorValues::from_xml(&created, "H2")
            .unwrap()
            .head_id
            .as_deref(),
        Some("H1")
    );

    // Unknown head, duplicate IDs and moving between scopes are rejected.
    let mut bad_head = ActuatorValues::default_for_class("BAD", "ReferenceActuator");
    bad_head.head_id = Some("NOPE".to_owned());
    assert!(
        add_actuator_xml(MACHINE, &bad_head)
            .unwrap_err()
            .to_string()
            .contains("unknown head")
    );
    assert!(
        add_actuator_xml(&updated, &added)
            .unwrap_err()
            .to_string()
            .contains("duplicate actuator ID")
    );
    let mut moved = saved_head.clone();
    moved.head_id = None;
    assert!(
        update_actuator_xml(&updated, &moved)
            .unwrap_err()
            .to_string()
            .contains("cannot move actuator")
    );

    // Unreferenced added actuators can be removed; unknown IDs fail.
    let removed = remove_actuator_xml(&updated, "NEW").unwrap();
    assert!(!removed.contains(r#"id="NEW""#));
    assert!(removed.contains(r#"id="LED""#));
    assert!(
        remove_actuator_xml(&removed, "MISSING")
            .unwrap_err()
            .to_string()
            .contains("unknown actuator")
    );
}

#[test]
fn actuator_removal_protects_nozzle_feeder_camera_signal_and_profile_references() {
    for id in ["VAC", "BLOW", "SENSE", "ADV", "RESET", "BOTLIGHT"] {
        let error = remove_actuator_xml(MACHINE, id).unwrap_err().to_string();
        assert!(
            error.contains("referenced by"),
            "removing {id} must be rejected, got: {error}"
        );
    }
    // VAC is referenced by the nozzle, the signaler, the interlock monitor
    // and the profile table.
    let error = remove_actuator_xml(MACHINE, "VAC").unwrap_err().to_string();
    assert!(error.contains("vacuum-actuator-name"), "{error}");
    assert!(error.contains("actuator-id"), "{error}");
    assert!(error.contains("conditional-actuator-id"), "{error}");
    assert!(error.contains("actuator1-id"), "{error}");

    // Unreferenced actuators (including one in a head) can be removed.
    let removed = remove_actuator_xml(MACHINE, "HTTP").unwrap();
    assert!(!removed.contains(r#"id="HTTP""#));
    assert!(removed.contains("<!-- head actuator comment -->"));
    let removed = remove_actuator_xml(&removed, "LED").unwrap();
    assert!(!removed.contains(r#"id="LED""#));
    assert!(removed.contains("<!-- machine actuator comment -->"));
    let removed = remove_actuator_xml(&removed, "SCRIPT").unwrap();
    assert!(!removed.contains(r#"id="SCRIPT""#));
    assert!(!removed.contains("actuator-profiles"));
    assert_machine_parses(&removed);
}

#[test]
fn rejects_invalid_driver_and_actuator_values() {
    let drivers = driver_values_xml(MACHINE).unwrap();
    let base_driver = driver(&drivers, "D1").clone();

    let mut both_flags = base_driver.clone();
    both_flags.supporting_pre_move = Some(true);
    both_flags.using_letter_variables = Some(true);
    assert!(
        both_flags
            .validate()
            .unwrap_err()
            .to_string()
            .contains("using-letter-variables")
    );

    let mut negative = base_driver.clone();
    negative.max_feed_rate = Some(-1.0);
    assert!(
        negative
            .validate()
            .unwrap_err()
            .to_string()
            .contains("max-feed-rate")
    );

    let mut duplicate = base_driver.clone();
    duplicate.commands.push(duplicate.commands[0].clone());
    assert!(
        duplicate
            .validate()
            .unwrap_err()
            .to_string()
            .contains("duplicate driver command")
    );

    let mut bad_enum = base_driver.clone();
    bad_enum.motion_control_type = Some("Warp".to_owned());
    assert!(
        bad_enum
            .validate()
            .unwrap_err()
            .to_string()
            .contains("motion-control-type")
    );

    let mut bad_unit = base_driver.clone();
    bad_unit.class_name = "BogusDriver".to_owned();
    assert!(
        bad_unit
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unsupported driver class")
    );

    let actuators = actuator_values_xml(MACHINE).unwrap();
    let base_actuator = actuator(&actuators, "LED").clone();

    let mut bad_value_type = base_actuator.clone();
    bad_value_type.value_type = Some("Float".to_owned());
    assert!(
        bad_value_type
            .validate()
            .unwrap_err()
            .to_string()
            .contains("value-type")
    );

    let mut bad_interlock = base_actuator.clone();
    bad_interlock
        .settings
        .interlock_monitor
        .as_mut()
        .unwrap()
        .interlock_type = Some("Teleport".to_owned());
    assert!(
        bad_interlock
            .validate()
            .unwrap_err()
            .to_string()
            .contains("interlock-type")
    );

    let mut bad_profile = base_actuator.clone();
    bad_profile
        .settings
        .actuator_profiles
        .as_mut()
        .unwrap()
        .profiles[0]
        .default_off = true;
    assert!(
        bad_profile
            .validate()
            .unwrap_err()
            .to_string()
            .contains("default-on and default-off")
    );

    let mut bad_thermistor = actuator(&actuators, "TEMP").clone();
    bad_thermistor.settings.thermistor_adc_max = Some(0.0);
    assert!(
        bad_thermistor
            .validate()
            .unwrap_err()
            .to_string()
            .contains("adc-max")
    );

    let mut bad_location = base_actuator.clone();
    bad_location.head_offsets = Some(MotionLocation {
        units: LengthUnit::Millimeters,
        x: f64::NAN,
        y: 0.0,
        z: 0.0,
        rotation: 0.0,
    });
    assert!(
        bad_location
            .validate()
            .unwrap_err()
            .to_string()
            .contains("finite")
    );

    let mut bad_class = base_actuator.clone();
    bad_class.class_name = "UnknownActuator".to_owned();
    assert!(
        bad_class
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unsupported actuator class")
    );

    // Existing duplicate IDs in source are reported.
    let duplicate_source = MACHINE.replace(r#"id="BLOW""#, r#"id="VAC""#);
    assert!(
        actuator_values_xml(&duplicate_source)
            .unwrap_err()
            .to_string()
            .contains("duplicate actuator ID")
    );
}

#[test]
fn edits_signalers_with_reference_tolerance_on_unknown_classes() {
    let signalers = signaler_values_xml(MACHINE).unwrap();
    assert_eq!(signalers.len(), 2);
    let light = signaler(&signalers, "SIG1");
    assert_eq!(light.class_short_name(), "ActuatorSignaler");
    assert_eq!(light.actuator_id.as_deref(), Some("VAC"));
    assert_eq!(light.job_state.as_deref(), Some("RUNNING"));
    let sound = signaler(&signalers, "SIG2");
    assert_eq!(sound.class_short_name(), "SoundSignaler");
    assert_eq!(sound.enable_error_sound, Some(true));
    assert_eq!(sound.enable_finished_sound, Some(false));

    for values in &signalers {
        values.validate().unwrap();
        assert_eq!(update_signaler_xml(MACHINE, values).unwrap(), MACHINE);
    }

    let mut changed = light.clone();
    changed.name = Some("BusyLight".to_owned());
    changed.actuator_id = Some("ADV".to_owned());
    changed.job_state = Some("FINISHED".to_owned());
    let updated = update_signaler_xml(MACHINE, &changed).unwrap();
    assert!(updated.contains(r#"name="BusyLight""#));
    assert!(updated.contains(r#"actuator-id="ADV""#));
    assert!(updated.contains(r#"job-state="FINISHED""#));
    assert!(updated.contains("<!-- machine comment -->"));
    assert_eq!(SignalerValues::from_xml(&updated, "SIG1").unwrap(), changed);
    assert_eq!(update_signaler_xml(&updated, &changed).unwrap(), updated);

    let added = SignalerValues::default_for_class("SIG3", "SoundSignaler");
    added.validate().unwrap();
    let updated = add_signaler_xml(&updated, &added).unwrap();
    assert!(
        updated
            .contains(r#"class="org.openpnp.machine.reference.signaler.SoundSignaler" id="SIG3""#)
    );
    assert!(updated.contains(r#"enable-error-sound="false""#));
    assert_eq!(SignalerValues::from_xml(&updated, "SIG3").unwrap(), added);
    assert!(
        add_signaler_xml(&updated, &added)
            .unwrap_err()
            .to_string()
            .contains("duplicate signaler ID")
    );

    // Fully-qualified unknown signaler classes remain readable and editable.
    let mut custom = SignalerValues::default_for_class("SIG4", "com.example.CustomSignaler");
    custom.name = Some("Custom".to_owned());
    let updated = add_signaler_xml(&updated, &custom).unwrap();
    assert_eq!(SignalerValues::from_xml(&updated, "SIG4").unwrap(), custom);

    let removed = remove_signaler_xml(&updated, "SIG2").unwrap();
    assert!(!removed.contains(r#"id="SIG2""#));
    assert!(removed.contains(r#"id="SIG1""#));
    let removed = remove_signaler_xml(&removed, "SIG4").unwrap();
    assert!(!removed.contains(r#"id="SIG4""#));
    assert!(
        remove_signaler_xml(&removed, "MISSING")
            .unwrap_err()
            .to_string()
            .contains("unknown signaler")
    );

    let mut bad = light.clone();
    bad.job_state = Some("SLEEPING".to_owned());
    assert!(
        bad.validate()
            .unwrap_err()
            .to_string()
            .contains("job-state")
    );
}

#[test]
fn file_helpers_edit_a_temporary_machine_copy() {
    let directory = tempfile::tempdir().unwrap();
    let machine = directory.path().join("machine.xml");
    fs::write(&machine, MACHINE).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            directory.path().join(file),
        )
        .unwrap();
    }

    assert_eq!(driver_values_file(&machine).unwrap().len(), 2);
    assert_eq!(actuator_values_file(&machine).unwrap().len(), 11);
    assert_eq!(signaler_values_file(&machine).unwrap().len(), 2);

    let mut main = DriverValues::from_xml(MACHINE, "D1").unwrap();
    main.serial_port_name = Some("COM9".to_owned());
    update_driver(&machine, &main).unwrap();
    assert_eq!(
        DriverValues::from_xml(&fs::read_to_string(&machine).unwrap(), "D1").unwrap(),
        main
    );

    let added_driver = DriverValues::default_for_class("D9", "NullDriver");
    add_driver(&machine, &added_driver).unwrap();
    remove_driver(&machine, "D9").unwrap();

    let mut http = ActuatorValues::from_xml(MACHINE, "HTTP").unwrap();
    http.name = Some("EditedLight".to_owned());
    update_actuator(&machine, &http).unwrap();
    let added_actuator = ActuatorValues::default_for_class("A9", "ScriptActuator");
    add_actuator(&machine, &added_actuator).unwrap();
    remove_actuator(&machine, "A9").unwrap();

    let mut signal = SignalerValues::from_xml(MACHINE, "SIG1").unwrap();
    signal.job_state = Some("ERROR".to_owned());
    update_signaler(&machine, &signal).unwrap();
    let added_signaler = SignalerValues::default_for_class("S9", "ActuatorSignaler");
    add_signaler(&machine, &added_signaler).unwrap();
    remove_signaler(&machine, "S9").unwrap();

    let source = fs::read_to_string(&machine).unwrap();
    assert_eq!(DriverValues::from_xml(&source, "D1").unwrap(), main);
    assert_eq!(ActuatorValues::from_xml(&source, "HTTP").unwrap(), http);
    assert_eq!(SignalerValues::from_xml(&source, "SIG1").unwrap(), signal);
    assert_eq!(DriverValues::from_xml(&source, "D9").ok(), None);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.warnings().is_empty());
    let structure = configuration.machine_structure();
    assert!(
        structure
            .drivers
            .iter()
            .any(|driver| driver.id.as_deref() == Some("D1"))
    );
    assert!(
        structure
            .drivers
            .iter()
            .all(|driver| driver.id.as_deref() != Some("D9"))
    );
}
