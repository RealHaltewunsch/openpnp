use openpnp::model::{DriverCommunications, ReferenceDriver};

#[test]
fn driver_model_records_saved_presence_without_changing_defaults() {
    let defaults = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"/>"#,
    )
    .unwrap();
    assert!(!defaults.communications_specified);
    assert!(!defaults.has_serial_section);
    assert!(!defaults.has_tcp_section);
    assert!(!defaults.max_feed_rate_specified);
    assert_eq!(defaults.max_feed_rate, 1000.0);
    assert!(!defaults.timeout_milliseconds_specified);
    assert_eq!(defaults.timeout_milliseconds, 20_000);

    let saved = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
            communications="tcp" max-feed-rate="0" timeout-milliseconds="5000">
          <tcp ip-address="127.0.0.1" port="23"/>
        </driver>"#,
    )
    .unwrap();
    assert!(saved.communications_specified);
    assert_eq!(saved.communications, DriverCommunications::Tcp);
    assert!(!saved.has_serial_section);
    assert!(saved.has_tcp_section);
    assert!(saved.max_feed_rate_specified);
    assert_eq!(saved.max_feed_rate, 0.0);
    assert!(saved.timeout_milliseconds_specified);
    assert_eq!(saved.timeout_milliseconds, 5000);
}

#[cfg(feature = "controller")]
mod controller_model {
    use std::fs;

    use openpnp::controller::ControllerQuery;
    use openpnp::runtime::strip_vision::StripVision;

    const STRIP_MACHINE: &str = r#"<openpnp-machine><machine>
      <heads><head><cameras><camera id="C">
        <units-per-pixel units="Millimeters" x="0.05" y="0.0625"/>
      </camera></cameras></head></heads>
      <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F" standard-eia-481="true">
        <reference-hole-location units="Millimeters" x="1" y="2" z="-5"/>
        <last-hole-location units="Millimeters" x="1" y="-6" z="-5"/>
        <part-pitch units="Millimeters" value="2"/>
      </feeder></feeders>
    </machine></openpnp-machine>"#;

    const CONTROLLER_MACHINE: &str = r#"<openpnp-machine><machine>
      <axes>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
        <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
      </axes>
      <drivers><driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D"
          communications="tcp" timeout-milliseconds="5000" units="Millimeters">
        <tcp ip-address="127.0.0.1" port="23"/>
        <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
        <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
        <command type="GET_POSITION_COMMAND"><text>M114</text></command>
        <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;-?\d+(?:\.\d+)?) Y:(?&lt;Y&gt;-?\d+(?:\.\d+)?)</text></command>
        <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
      </driver></drivers>
    </machine></openpnp-machine>"#;

    fn write_machine(name: &str, machine: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(name);
        fs::write(&path, machine).unwrap();
        (directory, path)
    }

    #[test]
    fn controller_query_rejects_ambiguous_configured_commands_through_driver_model() {
        let duplicate = CONTROLLER_MACHINE.replace(
            "<command type=\"COMMAND_CONFIRM_REGEX\">",
            "<command type=\"CONNECT_COMMAND\"><text>G21</text><text>G90</text></command>\n<command type=\"COMMAND_CONFIRM_REGEX\">",
        );
        let (_directory, path) = write_machine("machine.xml", &duplicate);
        let query = ControllerQuery::load(&path, "D").unwrap();
        let error = query.validate_live_start().unwrap_err();
        assert!(
            format!("{error:#}")
                .contains("ambiguous configured command for live execution: CONNECT_COMMAND"),
            "{error:#}"
        );
    }

    #[test]
    fn controller_query_uses_driver_model_connection_settings() {
        let (_directory, path) = write_machine("machine.xml", CONTROLLER_MACHINE);
        let query = ControllerQuery::load(&path, "D").unwrap();
        query.validate_live_start().unwrap();

        let missing_communications = CONTROLLER_MACHINE.replace(" communications=\"tcp\"", "");
        let (_directory, path) = write_machine("machine.xml", &missing_communications);
        let error = match ControllerQuery::load(&path, "D") {
            Ok(_) => panic!("driver without communications was accepted"),
            Err(error) => error,
        };
        assert!(
            format!("{error:#}").contains("<driver> requires communications"),
            "{error:#}"
        );

        let missing_section = CONTROLLER_MACHINE
            .replace("communications=\"tcp\"", "communications=\"serial\"")
            .replace("<tcp ip-address=\"127.0.0.1\" port=\"23\"/>", "");
        let (_directory, path) = write_machine("machine.xml", &missing_section);
        let error = match ControllerQuery::load(&path, "D") {
            Ok(_) => panic!("driver without its connection section was accepted"),
            Err(error) => error,
        };
        assert!(
            format!("{error:#}").contains("missing configured controller connection"),
            "{error:#}"
        );

        let serial = CONTROLLER_MACHINE
            .replace("communications=\"tcp\"", "communications=\"serial\"")
            .replace(
                "<tcp ip-address=\"127.0.0.1\" port=\"23\"/>",
                "<serial line-ending-type=\"CRLF\" port-name=\"COM9\" baud=\"9600\" flow-control=\"Off\" data-bits=\"Eight\" stop-bits=\"One\" parity=\"None\"/>",
            );
        let (_directory, path) = write_machine("machine.xml", &serial);
        let query = ControllerQuery::load(&path, "D").unwrap();
        query.validate_live_start().unwrap();
    }

    #[test]
    fn strip_vision_loads_vision_fields_from_strip_model() {
        let (_directory, path) = write_machine("machine.xml", STRIP_MACHINE);
        StripVision::load(&path, "F").unwrap();

        let disabled = STRIP_MACHINE.replace(
            "standard-eia-481=\"true\"",
            "standard-eia-481=\"true\" vision-enabled=\"false\"",
        );
        let (_directory, path) = write_machine("machine.xml", &disabled);
        let error = StripVision::load(&path, "F").err().unwrap();
        assert!(
            format!("{error:#}").contains("feeder F has vision disabled"),
            "{error:#}"
        );
    }
}
