use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    Identifiable, Length, LengthUnit, Named, NozzleRotationMode, ReferenceNozzle,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(nozzles: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                <heads>
                    <head class="org.openpnp.machine.reference.ReferenceHead" id="H1" name="H1">
                        <nozzles>{nozzles}</nozzles>
                    </head>
                </heads>
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn parses_full_reference_nozzle_configuration() {
    let nozzle = ReferenceNozzle::from_xml(
        r#"<nozzle class="org.openpnp.machine.reference.ReferenceNozzle"
            id="N9" name="Nozzle Nine" axis-X-id="AX" axis-y-id="AY" axis-Z-id="AZ"
            axis-rotation-id="AR" rotation-mode="LimitedArticulation"
            aligning-rotation-mode="true" max-pick-articulation-angle="20"
            max-alignment-articulation-angle="40" pick-dwell-milliseconds="10"
            place-dwell-milliseconds="20" current-nozzle-tip-id="NT1"
            changer-enabled="true" nozzle-tip-changed-on-manual-feed="true"
            enable-dynamic-safe-z="true" blow-off-closing-valve="false"
            version="200" limit-rotation="false">
          <head-offsets units="Inches" x="1" y="2" z="3" rotation="45"/>
          <safe-z value="2.5" units="Millimeters"/>
          <manual-nozzle-tip-change-location units="Millimeters" x="5" y="6" z="7" rotation="8"/>
          <vacuum-sense-actuator-name>VS</vacuum-sense-actuator-name>
          <vacuum-actuator-name>VA</vacuum-actuator-name>
          <blow-off-actuator-name>BO</blow-off-actuator-name>
          <compatible-nozzle-tip-ids class="java.util.ArrayList">
            <string>NT1</string>
            <string>NT2</string>
          </compatible-nozzle-tip-ids>
          <bottom-camera-offsets>
            <entry>
              <string>C1</string>
              <location units="Millimeters" x="1" y="2" z="0" rotation="0"/>
            </entry>
          </bottom-camera-offsets>
          <future-element keep="true"/>
        </nozzle>"#,
    )
    .unwrap();
    assert_eq!(nozzle.id(), "N9");
    assert_eq!(nozzle.name(), "Nozzle Nine");
    assert_eq!(
        nozzle.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceNozzle")
    );
    assert_eq!(nozzle.axis_x_id.as_deref(), Some("AX"));
    assert_eq!(nozzle.axis_y_id.as_deref(), Some("AY"));
    assert_eq!(nozzle.axis_z_id.as_deref(), Some("AZ"));
    assert_eq!(nozzle.axis_rotation_id.as_deref(), Some("AR"));
    assert_eq!(
        nozzle.rotation_mode,
        NozzleRotationMode::LimitedArticulation
    );
    assert!(nozzle.aligning_rotation_mode);
    assert_eq!(nozzle.max_pick_articulation_angle, 20.0);
    assert_eq!(nozzle.max_alignment_articulation_angle, 40.0);
    assert_eq!(nozzle.pick_dwell_milliseconds, 10);
    assert_eq!(nozzle.place_dwell_milliseconds, 20);
    assert_eq!(nozzle.current_nozzle_tip_id.as_deref(), Some("NT1"));
    assert!(nozzle.changer_enabled);
    assert!(nozzle.nozzle_tip_changed_on_manual_feed);
    assert!(nozzle.enable_dynamic_safe_z);
    assert!(!nozzle.blow_off_closing_valve);
    assert_eq!(nozzle.version, 200);
    assert!(!nozzle.limit_rotation);
    let head_offsets = nozzle
        .head_offsets
        .convert_to_units(LengthUnit::Millimeters)
        .unwrap();
    assert_eq!(head_offsets.x(), 25.4);
    assert_eq!(head_offsets.y(), 50.8);
    assert!((head_offsets.z() - 76.2).abs() < 1e-9);
    assert_eq!(head_offsets.rotation(), 45.0);
    assert_eq!(
        nozzle.safe_z,
        Some(Length::new(2.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        nozzle.manual_nozzle_tip_change_location,
        openpnp::model::Location::new(LengthUnit::Millimeters, 5.0, 6.0, 7.0, 8.0)
    );
    assert_eq!(nozzle.vacuum_sense_actuator_name.as_deref(), Some("VS"));
    assert_eq!(nozzle.vacuum_actuator_name.as_deref(), Some("VA"));
    assert_eq!(nozzle.blow_off_actuator_name.as_deref(), Some("BO"));
    assert_eq!(nozzle.compatible_nozzle_tip_ids, ["NT1", "NT2"]);
    let offset = nozzle.bottom_camera_offset("C1").unwrap();
    assert_eq!(offset.x(), 1.0);
    assert_eq!(offset.y(), 2.0);
    assert!(!nozzle.is_manual_nozzle_tip_change_location_undefined());
}

#[test]
fn defaults_and_legacy_camel_case_fields_are_readable() {
    let defaults = ReferenceNozzle::from_xml(r#"<nozzle id="N0"/>"#).unwrap();
    assert_eq!(defaults.id, "N0");
    assert_eq!(defaults.name, None);
    assert_eq!(defaults.head_offsets, openpnp::model::Location::origin());
    assert_eq!(defaults.safe_z, None);
    assert_eq!(defaults.pick_dwell_milliseconds, 0);
    assert_eq!(defaults.place_dwell_milliseconds, 0);
    assert!(!defaults.changer_enabled);
    assert!(!defaults.nozzle_tip_changed_on_manual_feed);
    assert!(defaults.is_manual_nozzle_tip_change_location_undefined());
    assert!(!defaults.enable_dynamic_safe_z);
    assert!(defaults.blow_off_closing_valve);
    assert_eq!(defaults.version, 0);
    assert!(defaults.limit_rotation);
    assert_eq!(
        defaults.rotation_mode,
        NozzleRotationMode::AbsolutePartAngle
    );
    assert!(!defaults.aligning_rotation_mode);
    assert_eq!(defaults.max_pick_articulation_angle, 15.0);
    assert_eq!(defaults.max_alignment_articulation_angle, 30.0);
    assert!(defaults.compatible_nozzle_tip_ids.is_empty());
    assert!(defaults.bottom_camera_offsets.is_empty());

    let legacy = ReferenceNozzle::from_xml(
        r#"<nozzle id="N0" axisXId="AX" axisYId="AY" axisZId="AZ"
            axisRotationId="AR" rotationMode="PlacementAngle"
            pickDwellMilliseconds="7" placeDwellMilliseconds="8"
            currentNozzleTipId="NT1" changerEnabled="true"
            nozzleTipChangedOnManualFeed="true" enableDynamicSafeZ="true"
            blowOffClosingValve="false" maxPickArticulationAngle="5.5"
            maxAlignmentArticulationAngle="6.5" limitRotation="false">
          <headOffsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <manualNozzleTipChangeLocation units="Millimeters" x="9" y="8" z="7" rotation="6"/>
          <vacuumSenseActuatorName>VS</vacuumSenseActuatorName>
          <vacuumActuatorName>VA</vacuumActuatorName>
          <blowOffActuatorName>BO</blowOffActuatorName>
          <compatibleNozzleTipIds>
            <string>NT1</string>
          </compatibleNozzleTipIds>
          <bottomCameraOffsets>
            <entry key="C2">
              <location units="Millimeters" x="3" y="4" z="0" rotation="0"/>
            </entry>
          </bottomCameraOffsets>
        </nozzle>"#,
    )
    .unwrap();
    assert_eq!(legacy.axis_x_id.as_deref(), Some("AX"));
    assert_eq!(legacy.axis_y_id.as_deref(), Some("AY"));
    assert_eq!(legacy.axis_z_id.as_deref(), Some("AZ"));
    assert_eq!(legacy.axis_rotation_id.as_deref(), Some("AR"));
    assert_eq!(legacy.rotation_mode, NozzleRotationMode::PlacementAngle);
    assert_eq!(legacy.pick_dwell_milliseconds, 7);
    assert_eq!(legacy.place_dwell_milliseconds, 8);
    assert_eq!(legacy.current_nozzle_tip_id.as_deref(), Some("NT1"));
    assert!(legacy.changer_enabled);
    assert!(legacy.nozzle_tip_changed_on_manual_feed);
    assert!(legacy.enable_dynamic_safe_z);
    assert!(!legacy.blow_off_closing_valve);
    assert_eq!(legacy.max_pick_articulation_angle, 5.5);
    assert_eq!(legacy.max_alignment_articulation_angle, 6.5);
    assert!(!legacy.limit_rotation);
    assert_eq!(legacy.compatible_nozzle_tip_ids, ["NT1"]);
    assert_eq!(legacy.bottom_camera_offset("C2").unwrap().x(), 3.0);
}

#[test]
fn migrates_pre_version_200_vacuum_actuator_names() {
    let old = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1" version="100">
          <vacuum-sense-actuator-name>SENSE</vacuum-sense-actuator-name>
        </nozzle>"#,
    )
    .unwrap();
    assert_eq!(old.effective_vacuum_actuator_name(), Some("SENSE"));
    assert_eq!(old.effective_vacuum_sense_actuator_name(), Some("SENSE"));
    let old_valve = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1" version="100">
          <vacuum-actuator-name>VALVE</vacuum-actuator-name>
        </nozzle>"#,
    )
    .unwrap();
    assert_eq!(old_valve.effective_vacuum_actuator_name(), Some("VALVE"));
    assert_eq!(
        old_valve.effective_vacuum_sense_actuator_name(),
        Some("VALVE")
    );
    let current = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1" version="200">
          <vacuum-sense-actuator-name>SENSE</vacuum-sense-actuator-name>
        </nozzle>"#,
    )
    .unwrap();
    assert_eq!(current.effective_vacuum_actuator_name(), None);
}

#[test]
fn rejects_malformed_nozzle_configuration() {
    let missing_id = ReferenceNozzle::from_xml(r#"<nozzle name="No ID"/>"#).unwrap_err();
    assert!(format!("{missing_id:#}").contains("requires id"));
    let bad_mode =
        ReferenceNozzle::from_xml(r#"<nozzle id="N1" rotation-mode="Sideways"/>"#).unwrap_err();
    assert!(format!("{bad_mode:#}").contains("unsupported nozzle rotation mode"));
    let bad_bool =
        ReferenceNozzle::from_xml(r#"<nozzle id="N1" changer-enabled="maybe"/>"#).unwrap_err();
    assert!(format!("{bad_bool:#}").contains("invalid changer-enabled"));
    let bad_location = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1"><head-offsets units="Millimeters" x="NaN"/></nozzle>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_location:#}").contains("non-finite x"));
    let bad_units = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1"><safe-z value="1" units="Parsecs"/></nozzle>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_units:#}").contains("invalid units"));
    let negative_angle =
        ReferenceNozzle::from_xml(r#"<nozzle id="N1" max-pick-articulation-angle="-1"/>"#)
            .unwrap_err();
    assert!(format!("{negative_angle:#}").contains("articulation angles"));
    let empty_tip = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1"><compatible-nozzle-tip-ids><string/></compatible-nozzle-tip-ids></nozzle>"#,
    )
    .unwrap_err();
    assert!(format!("{empty_tip:#}").contains("empty compatible nozzle tip ID"));
    let duplicate_offset = ReferenceNozzle::from_xml(
        r#"<nozzle id="N1"><bottom-camera-offsets>
            <entry key="C1"><location units="Millimeters" x="1"/></entry>
            <entry key="C1"><location units="Millimeters" x="2"/></entry>
        </bottom-camera-offsets></nozzle>"#,
    )
    .unwrap_err();
    assert!(format!("{duplicate_offset:#}").contains("duplicate bottom camera offset"));
}

#[test]
fn loads_reference_nozzle_from_sample_configuration() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    for source in [
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        root.join("src/main/resources/config/parts.xml"),
        root.join("src/main/resources/config/packages.xml"),
    ] {
        fs::copy(&source, directory.path().join(source.file_name().unwrap())).unwrap();
    }
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_nozzles().len(), 1);
    let nozzle = configuration.reference_nozzle("N1").unwrap();
    assert_eq!(nozzle.id, "N1");
    assert_eq!(nozzle.name.as_deref(), Some("N1"));
    assert_eq!(nozzle.head_id.as_deref(), Some("H1"));
    assert_eq!(nozzle.axis_x_id.as_deref(), Some("AXS160eec8e1016a79c"));
    assert_eq!(nozzle.axis_y_id.as_deref(), Some("AXS160eec8a16d00578"));
    assert_eq!(nozzle.axis_z_id.as_deref(), Some("AXS160eec8a16d12a0c"));
    assert_eq!(
        nozzle.axis_rotation_id.as_deref(),
        Some("AXS160eec8a16d193e8")
    );
    assert_eq!(nozzle.current_nozzle_tip_id.as_deref(), Some("NT1"));
    assert!(!nozzle.changer_enabled);
    assert_eq!(nozzle.version, 200);
    assert!(nozzle.limit_rotation);
    assert_eq!(nozzle.compatible_nozzle_tip_ids, ["NT1"]);
    assert_eq!(nozzle.head_offsets, openpnp::model::Location::origin());
    assert_eq!(
        nozzle.safe_z,
        Some(Length::new(0.0, LengthUnit::Millimeters))
    );
    assert_eq!(nozzle.vacuum_sense_actuator_name.as_deref(), Some("A1"));
    assert_eq!(nozzle.vacuum_actuator_name.as_deref(), Some("A1"));
    assert!(configuration.reference_nozzle("missing").is_none());
    assert_eq!(configuration.nozzles().len(), 1);
    assert_eq!(configuration.nozzles()[0].id, "N1");
    assert!(configuration.nozzle_tip("NT1").is_some());
}

#[test]
fn loads_all_heads_into_reference_models_while_runtime_uses_first_head() {
    let directory = tempfile::tempdir().unwrap();
    let machine = r#"<openpnp-machine>
        <machine class="org.openpnp.machine.reference.ReferenceMachine">
            <heads>
                <head class="org.openpnp.machine.reference.ReferenceHead" id="H1" name="H1">
                    <nozzles>
                        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"
                            name="N1" changer-enabled="true">
                            <head-offsets units="Millimeters" x="-20" y="0" z="0" rotation="0"/>
                        </nozzle>
                    </nozzles>
                </head>
                <head class="org.openpnp.machine.reference.ReferenceHead" id="H2" name="H2">
                    <nozzles>
                        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2"
                            name="N2" rotation-mode="MinimalRotation">
                            <head-offsets units="Millimeters" x="20" y="0" z="0" rotation="0"/>
                        </nozzle>
                    </nozzles>
                </head>
            </heads>
        </machine>
    </openpnp-machine>"#;
    write_minimal(directory.path(), machine);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_nozzles().len(), 2);
    let first = configuration.reference_nozzle("N1").unwrap();
    assert_eq!(first.head_id.as_deref(), Some("H1"));
    assert_eq!(first.head_offsets.x(), -20.0);
    let second = configuration.reference_nozzle("N2").unwrap();
    assert_eq!(second.head_id.as_deref(), Some("H2"));
    assert_eq!(second.rotation_mode, NozzleRotationMode::MinimalRotation);
    assert_eq!(second.head_offsets.x(), 20.0);
    assert_eq!(configuration.nozzles().len(), 1);
    assert_eq!(configuration.nozzles()[0].id, "N1");
}

#[test]
fn rejects_nozzle_reference_errors_in_machine_configuration() {
    let duplicate = minimal_machine(r#"<nozzle id="N1"/><nozzle id="N1"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &duplicate);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate nozzle ID"));

    let unknown_tip = minimal_machine(r#"<nozzle id="N1" current-nozzle-tip-id="MISSING"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &unknown_tip);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("unknown loaded tip"));

    let bad_mode = minimal_machine(r#"<nozzle id="N1" rotation-mode="Sideways"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &bad_mode);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("nozzle N1"));
    assert!(message.contains("unsupported nozzle rotation mode"));

    let two_loaded = r#"<openpnp-machine>
        <machine class="org.openpnp.machine.reference.ReferenceMachine">
            <nozzle-tips>
                <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="NT1" name="NT1"/>
            </nozzle-tips>
            <heads>
                <head class="org.openpnp.machine.reference.ReferenceHead" id="H1" name="H1">
                    <nozzles>
                        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"
                            current-nozzle-tip-id="NT1"/>
                        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2"
                            current-nozzle-tip-id="NT1"/>
                    </nozzles>
                </head>
            </heads>
        </machine>
    </openpnp-machine>"#;
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), two_loaded);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("loaded on multiple nozzles"));
}
