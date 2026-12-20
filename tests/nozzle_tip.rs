use std::{fs, path::Path};

use openpnp::{
    configuration::Configuration,
    machine::MachineConfiguration,
    model::{
        Identifiable, Named, NozzleTip, RecalibrationTrigger, RunoutCompensationAlgorithm,
        VacuumMeasurementMethod, VisionCalibration, VisionCalibrationTrigger, ZCalibrationTrigger,
    },
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(
        directory.join("parts.xml"),
        "<openpnp-parts></openpnp-parts>",
    )
    .unwrap();
    fs::write(
        directory.join("packages.xml"),
        "<openpnp-packages></openpnp-packages>",
    )
    .unwrap();
}

#[test]
fn parses_full_reference_nozzle_tip_and_calibration() {
    let tip = NozzleTip::from_xml(
        r#"<nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip"
            id="NT1" name="Tip One" pick-dwell-milliseconds="15"
            place-dwell-milliseconds="25" place-blow-off-level="12.5"
            vision-calibration="SecondLocation" vision-calibration-trigger="NozzleTipChange"
            vision-match-minimum-score="0.75" vision-calibration-max-passes="5"
            z-calibration-trigger="MachineHome" z-calibration-fail-homing="false"
            template-nozzle-tip="true" template-locked="true"
            establish-part-on-level="true" establish-part-off-level="true"
            part-off-probing-milliseconds="30" part-off-dwell-milliseconds="40"
            is-push-and-drag-allowed="true">
          <changer-start-location units="Inches" x="1" y="2" z="3" rotation="45"/>
          <changer-start-to-mid-speed>0.5</changer-start-to-mid-speed>
          <changer-mid-location units="Millimeters" x="4" y="5" z="6" rotation="7"/>
          <changer-mid-to-mid-2-speed>0.6</changer-mid-to-mid-2-speed>
          <changer-mid-location-2 units="Millimeters" x="8" y="9" z="10" rotation="11"/>
          <changer-mid-2-to-end-speed>0.7</changer-mid-2-to-end-speed>
          <changer-end-location units="Millimeters" x="12" y="13" z="14" rotation="15"/>
          <touch-location units="Millimeters" x="16" y="17" z="18" rotation="19"/>
          <vision-calibration-z-adjust value="0.4" units="Millimeters"/>
          <vision-template-dimension-x value="12" units="Millimeters"/>
          <vision-template-dimension-y value="13" units="Millimeters"/>
          <vision-template-tolerance value="2.5" units="Millimeters"/>
          <vision-calibration-tolerance value="0.35" units="Millimeters"/>
          <vision-template-image-empty hash="empty-hash"/>
          <vision-template-image-occupied hash="occupied-hash"/>
          <vision-calibration-offset units="Millimeters" x="1.5" y="2.5" z="0" rotation="0"/>
          <min-part-diameter value="0.5" units="Millimeters"/>
          <max-part-diameter value="25" units="Millimeters"/>
          <max-part-height value="6" units="Millimeters"/>
          <max-pick-tolerance value="1.25" units="Millimeters"/>
          <calibration angle-subdivisions="8" allow-misdetections="2" angle-start="-90"
              angle-stop="90" excenter-ratio="0.3" enabled="true" fail-homing="false"
              bore-calibration="true" runout-compensation-algorithm="ModelCameraOffsetAffine"
              version="2.1" recalibration-trigger="Manual"
              background-calibration-method="Brightness" background-min-hue="1"
              background-max-hue="2" background-tol-hue="3" background-min-saturation="4"
              background-max-saturation="5" background-tol-saturation="6"
              background-min-value="7" background-max-value="8" background-tol-value="9"
              min-background-mask-value="10" max-background-mask-value="200"
              background-worst-saturation="11" background-worst-hue-span="12"
              background-worst-value="13" background-diagnostics="diag"
              angle-increment="1.5" offset-threshold="0.8" detection-threshold-margin="0.6">
            <pipeline>
              <stages>
                <cv-stage class="example.ImageCapture" name="img" enabled="false"/>
                <cv-stage class="example.Detect" name="results"/>
              </stages>
            </pipeline>
            <bore-focus-start value="0.1" units="Millimeters"/>
            <bore-focus-end value="0.2" units="Millimeters"/>
            <runout-compensation-lookup class="java.util.HashMap">
              <entry>
                <string>N1</string>
                <runout-compensation class="example.ModelBased"
                    center-x="-0.1" center-y="0.2" radius="0.4" phase-shift="61.5"
                    units="Millimeters" peak-error="0.01" rms-error="0.02"/>
              </entry>
            </runout-compensation-lookup>
            <minimum-detail-size value="0.3" units="Millimeters"/>
            <offset-threshold-length value="0.6" units="Millimeters"/>
            <calibration-Z-offset value="0.2" units="Millimeters"/>
            <calibration-tip-diameter value="0.9" units="Millimeters"/>
          </calibration>
          <method-part-on>Difference</method-part-on>
          <part-on-check-after-pick>false</part-on-check-after-pick>
          <part-on-check-align>false</part-on-check-align>
          <part-on-check-before-place>false</part-on-check-before-place>
          <vacuum-level-part-on-low>10</vacuum-level-part-on-low>
          <vacuum-level-part-on-high>20</vacuum-level-part-on-high>
          <vacuum-difference-part-on-low>30</vacuum-difference-part-on-low>
          <vacuum-difference-part-on-high>40</vacuum-difference-part-on-high>
          <method-part-off>Absolute</method-part-off>
          <part-off-check-after-place>false</part-off-check-after-place>
          <part-off-check-before-pick>false</part-off-check-before-pick>
          <vacuum-level-part-off-low>50</vacuum-level-part-off-low>
          <vacuum-level-part-off-high>60</vacuum-level-part-off-high>
          <vacuum-difference-part-off-low>70</vacuum-difference-part-off-low>
          <vacuum-difference-part-off-high>80</vacuum-difference-part-off-high>
          <diameter-low value="0.2" units="Millimeters"/>
          <changer-actuator-post-step-one>Latch1</changer-actuator-post-step-one>
          <changer-actuator-post-step-two>Latch2</changer-actuator-post-step-two>
          <changer-actuator-post-step-three>Latch3</changer-actuator-post-step-three>
          <future-element><nested/></future-element>
        </nozzle-tip>"#,
    )
    .unwrap();

    assert_eq!(tip.id(), "NT1");
    assert_eq!(tip.name(), "Tip One");
    assert_eq!(
        tip.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceNozzleTip")
    );
    assert_eq!(tip.pick_dwell_milliseconds, 15);
    assert_eq!(tip.place_dwell_milliseconds, 25);
    assert_eq!(tip.place_blow_off_level, 12.5);
    assert_eq!(
        tip.changer_start_location.units(),
        Some(openpnp::model::LengthUnit::Inches)
    );
    assert_eq!(tip.changer_start_location.x(), 1.0);
    assert_eq!(tip.changer_start_to_mid_speed, 0.5);
    assert_eq!(tip.changer_mid_location.x(), 4.0);
    assert_eq!(tip.changer_mid_to_mid2_speed, 0.6);
    assert_eq!(tip.changer_mid_location_2.x(), 8.0);
    assert_eq!(tip.changer_mid2_to_end_speed, 0.7);
    assert_eq!(tip.changer_end_location.x(), 12.0);
    assert_eq!(tip.touch_location.x(), 16.0);
    assert_eq!(tip.vision_calibration_z_adjust.value(), 0.4);
    assert_eq!(tip.vision_calibration, VisionCalibration::SecondLocation);
    assert_eq!(
        tip.vision_calibration_trigger,
        VisionCalibrationTrigger::NozzleTipChange
    );
    assert_eq!(tip.vision_calibration_location().unwrap().x(), 4.0);
    assert_eq!(tip.vision_template_dimension_x.value(), 12.0);
    assert_eq!(tip.vision_template_dimension_y.value(), 13.0);
    assert_eq!(tip.vision_match_minimum_score, 0.75);
    assert_eq!(tip.vision_template_tolerance.value(), 2.5);
    assert_eq!(tip.vision_calibration_max_passes, 5);
    assert_eq!(tip.vision_calibration_tolerance.value(), 0.35);
    assert_eq!(
        tip.vision_template_image_empty_hash.as_deref(),
        Some("empty-hash")
    );
    assert_eq!(
        tip.vision_template_image_occupied_hash.as_deref(),
        Some("occupied-hash")
    );
    let offset = tip.vision_calibration_offset.unwrap();
    assert_eq!((offset.x(), offset.y()), (1.5, 2.5));
    assert_eq!(tip.z_calibration_trigger, ZCalibrationTrigger::MachineHome);
    assert!(!tip.z_calibration_fail_homing);
    assert!(tip.template_nozzle_tip);
    assert!(tip.template_locked);
    assert_eq!(tip.min_part_diameter.value(), 0.5);
    assert_eq!(tip.max_part_diameter.value(), 25.0);
    assert_eq!(tip.max_part_height.value(), 6.0);
    assert_eq!(tip.max_pick_tolerance.value(), 1.25);

    let calibration = &tip.calibration;
    assert_eq!(calibration.version, 2.1);
    assert_eq!(calibration.angle_subdivisions, 8);
    assert_eq!(calibration.allow_misdetections, 2);
    assert_eq!(calibration.angle_start, -90.0);
    assert_eq!(calibration.angle_stop, 90.0);
    assert_eq!(calibration.excenter_ratio, 0.3);
    assert!(calibration.enabled);
    assert!(!calibration.fail_homing);
    assert!(calibration.bore_calibration);
    assert_eq!(calibration.bore_focus_start.value(), 0.1);
    assert_eq!(calibration.bore_focus_end.value(), 0.2);
    assert_eq!(
        calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine
    );
    assert_eq!(
        calibration.recalibration_trigger,
        RecalibrationTrigger::Manual
    );
    assert_eq!(
        calibration.background_calibration_method,
        openpnp::model::BackgroundCalibrationMethod::Brightness
    );
    assert_eq!(calibration.background_min_hue, 1);
    assert_eq!(calibration.background_max_hue, 2);
    assert_eq!(calibration.background_tol_hue, 3);
    assert_eq!(calibration.background_min_saturation, 4);
    assert_eq!(calibration.background_max_saturation, 5);
    assert_eq!(calibration.background_tol_saturation, 6);
    assert_eq!(calibration.background_min_value, 7);
    assert_eq!(calibration.background_max_value, 8);
    assert_eq!(calibration.background_tol_value, 9);
    assert_eq!(calibration.min_background_mask_value, 10);
    assert_eq!(calibration.max_background_mask_value, 200);
    assert_eq!(calibration.background_worst_saturation, 11);
    assert_eq!(calibration.background_worst_hue_span, 12);
    assert_eq!(calibration.background_worst_value, 13);
    assert_eq!(calibration.background_diagnostics.as_deref(), Some("diag"));
    assert_eq!(calibration.angle_increment, Some(1.5));
    assert_eq!(calibration.offset_threshold, Some(0.8));
    assert_eq!(calibration.offset_threshold_length.value(), 0.6);
    assert_eq!(calibration.detection_threshold_margin, 0.6);
    assert_eq!(calibration.calibration_z_offset.value(), 0.2);
    assert_eq!(calibration.calibration_tip_diameter.value(), 0.9);
    assert_eq!(calibration.minimum_detail_size.value(), 0.3);
    let pipeline = calibration.pipeline.as_ref().unwrap();
    assert_eq!(pipeline.stages.len(), 2);
    assert_eq!(
        pipeline.stages[0].class_name.as_deref(),
        Some("example.ImageCapture")
    );
    assert_eq!(pipeline.stages[0].name.as_deref(), Some("img"));
    assert!(!pipeline.stages[0].enabled);
    assert!(pipeline.stages[1].enabled);
    let record = &calibration.runout_compensation_lookup[0];
    assert_eq!(record.key, "N1");
    assert_eq!(record.center_x, -0.1);
    assert_eq!(record.center_y, 0.2);
    assert_eq!(record.radius, 0.4);
    assert_eq!(record.phase_shift, 61.5);
    assert_eq!(record.peak_error, 0.01);
    assert_eq!(record.rms_error, 0.02);

    assert_eq!(tip.method_part_on, VacuumMeasurementMethod::Difference);
    assert!(tip.method_part_on.is_difference_method());
    assert!(!tip.part_on_check_after_pick);
    assert!(!tip.part_on_check_align);
    assert!(!tip.part_on_check_before_place);
    assert!(tip.establish_part_on_level);
    assert_eq!(tip.vacuum_level_part_on_low, 10.0);
    assert_eq!(tip.vacuum_level_part_on_high, 20.0);
    assert_eq!(tip.vacuum_difference_part_on_low, 30.0);
    assert_eq!(tip.vacuum_difference_part_on_high, 40.0);
    assert_eq!(tip.method_part_off, VacuumMeasurementMethod::Absolute);
    assert!(tip.establish_part_off_level);
    assert!(!tip.part_off_check_after_place);
    assert!(!tip.part_off_check_before_pick);
    assert_eq!(tip.vacuum_level_part_off_low, 50.0);
    assert_eq!(tip.vacuum_level_part_off_high, 60.0);
    assert_eq!(tip.vacuum_difference_part_off_low, 70.0);
    assert_eq!(tip.vacuum_difference_part_off_high, 80.0);
    assert_eq!(tip.part_off_probing_milliseconds, 30);
    assert_eq!(tip.part_off_dwell_milliseconds, 40);
    assert_eq!(tip.diameter_low.value(), 0.2);
    assert!(tip.push_and_drag_allowed);
    assert_eq!(
        tip.changer_actuator_post_step_one.as_deref(),
        Some("Latch1")
    );
    assert_eq!(
        tip.changer_actuator_post_step_two.as_deref(),
        Some("Latch2")
    );
    assert_eq!(
        tip.changer_actuator_post_step_three.as_deref(),
        Some("Latch3")
    );
}

#[test]
fn loads_sample_machine_tips_through_configuration_and_machine() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        directory.path().join("machine.xml"),
    )
    .unwrap();
    for name in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(name),
            directory.path().join(name),
        )
        .unwrap();
    }

    let machine = MachineConfiguration::load(directory.path()).unwrap();
    assert_eq!(machine.nozzle_tips().len(), 1);
    let tip = machine.nozzle_tip("NT1").unwrap();
    assert_eq!(tip.id, "NT1");
    assert_eq!(tip.name.as_deref(), Some("NT1"));
    assert_eq!(
        tip.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceNozzleTip")
    );
    assert_eq!(tip.calibration.version, 2.1);
    assert_eq!(
        tip.calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine
    );
    assert_eq!(
        tip.calibration.recalibration_trigger,
        RecalibrationTrigger::MachineHome
    );
    assert!(tip.calibration.enabled);
    assert_eq!(tip.calibration.angle_subdivisions, 6);
    assert_eq!(tip.calibration.angle_start, -180.0);
    assert_eq!(tip.calibration.angle_stop, 180.0);
    assert_eq!(tip.calibration.excenter_ratio, 0.25);
    assert_eq!(tip.calibration.offset_threshold, Some(0.0));
    assert_eq!(tip.calibration.offset_threshold_length.value(), 0.5);
    assert_eq!(tip.calibration.calibration_z_offset.value(), 0.0);
    let pipeline = tip.calibration.pipeline.as_ref().unwrap();
    assert_eq!(pipeline.stages.len(), 9);
    assert_eq!(pipeline.stages[0].name.as_deref(), Some("0"));
    assert_eq!(pipeline.stages[8].name.as_deref(), Some("7"));
    assert!(!pipeline.stages[8].enabled);
    assert_eq!(tip.calibration.runout_compensation_lookup.len(), 1);
    let record = &tip.calibration.runout_compensation_lookup[0];
    assert_eq!(record.key, "N1");
    assert!((record.center_x + 0.006_718_750_000_000_028).abs() < 1e-12);
    assert!((record.radius - 0.401_027_552_147_533_83).abs() < 1e-12);
    assert_eq!(record.units, openpnp::model::LengthUnit::Millimeters);
    assert_eq!(tip.method_part_on, VacuumMeasurementMethod::None);
    assert_eq!(tip.method_part_off, VacuumMeasurementMethod::None);
    assert_eq!(tip.part_off_probing_milliseconds, 0);
    assert_eq!(tip.part_off_dwell_milliseconds, 0);
    assert_eq!(tip.diameter_low.value(), 0.0);
    assert_eq!(
        tip.calibration.runout_compensation_lookup[0]
            .class_name
            .as_deref(),
        Some(
            "org.openpnp.machine.reference.ReferenceNozzleTipCalibration$ModelBasedRunoutCameraOffsetCompensation"
        )
    );

    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.nozzle_tips().len(), 1);
    assert_eq!(
        configuration.nozzle_tip("NT1").unwrap().name.as_deref(),
        Some("NT1")
    );
    assert!(configuration.nozzle_tip("missing").is_none());
}

#[test]
fn applies_defaults_and_java_commit_compatibility() {
    let defaults = NozzleTip::from_xml(r#"<nozzle-tip id="T"/>"#).unwrap();
    assert_eq!(defaults.name, None);
    assert_eq!(defaults.class_name, None);
    assert_eq!(defaults.pick_dwell_milliseconds, 0);
    assert_eq!(defaults.place_dwell_milliseconds, 0);
    assert_eq!(defaults.changer_start_to_mid_speed, 1.0);
    assert_eq!(defaults.changer_mid_to_mid2_speed, 1.0);
    assert_eq!(defaults.changer_mid2_to_end_speed, 1.0);
    assert_eq!(defaults.vision_calibration, VisionCalibration::None);
    assert_eq!(defaults.vision_calibration_location(), None);
    assert_eq!(
        defaults.vision_calibration_trigger,
        VisionCalibrationTrigger::Manual
    );
    assert_eq!(defaults.vision_template_dimension_x.value(), 10.0);
    assert_eq!(defaults.vision_template_dimension_y.value(), 10.0);
    assert_eq!(defaults.vision_match_minimum_score, 0.2);
    assert_eq!(defaults.vision_template_tolerance.value(), 4.0);
    assert_eq!(defaults.vision_calibration_max_passes, 3);
    assert_eq!(defaults.vision_calibration_tolerance.value(), 0.7);
    assert_eq!(defaults.z_calibration_trigger, ZCalibrationTrigger::Manual);
    assert!(!defaults.z_calibration_trigger.is_per_nozzle_tip());
    assert!(defaults.z_calibration_fail_homing);
    assert!(!defaults.template_nozzle_tip);
    assert!(!defaults.template_locked);
    assert_eq!(defaults.min_part_diameter.value(), 0.0);
    assert_eq!(defaults.max_part_diameter.value(), 20.0);
    assert_eq!(defaults.max_part_height.value(), 5.0);
    assert_eq!(defaults.max_pick_tolerance.value(), 1.0);
    assert_eq!(defaults.method_part_on, VacuumMeasurementMethod::None);
    assert_eq!(defaults.method_part_off, VacuumMeasurementMethod::None);
    assert!(defaults.part_on_check_after_pick);
    assert!(defaults.part_on_check_align);
    assert!(defaults.part_on_check_before_place);
    assert!(defaults.part_off_check_after_place);
    assert!(defaults.part_off_check_before_pick);
    assert!(!defaults.push_and_drag_allowed);
    let calibration = &defaults.calibration;
    assert_eq!(calibration.version, 2.1);
    assert_eq!(
        calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine
    );
    assert!(!calibration.enabled);
    assert!(calibration.fail_homing);
    assert_eq!(calibration.angle_start, -180.0);
    assert_eq!(calibration.angle_stop, 180.0);
    assert_eq!(calibration.excenter_ratio, 0.25);
    assert_eq!(calibration.min_background_mask_value, 32);
    assert_eq!(calibration.max_background_mask_value, 128);
    assert_eq!(calibration.background_worst_saturation, 63);
    assert_eq!(calibration.background_worst_hue_span, 42);
    assert_eq!(calibration.background_worst_value, 127);
    assert_eq!(calibration.background_tol_hue, 8);
    assert_eq!(calibration.background_tol_saturation, 8);
    assert_eq!(calibration.background_tol_value, 8);
    assert_eq!(calibration.offset_threshold_length.value(), 0.5);
    assert_eq!(calibration.detection_threshold_margin, 0.4);

    let legacy = NozzleTip::from_xml(
        r#"<nozzle-tip id="L" pick-dwell-milliseconds="55">
             <method-part-on>Absolute</method-part-on>
             <vacuum-level-part-off-low>10</vacuum-level-part-off-low>
             <vacuum-level-part-off-high>20</vacuum-level-part-off-high>
             <calibration version="2.0" runout-compensation-algorithm="Model"/>
           </nozzle-tip>"#,
    )
    .unwrap();
    assert_eq!(legacy.method_part_on, VacuumMeasurementMethod::Absolute);
    assert_eq!(legacy.method_part_off, VacuumMeasurementMethod::Absolute);
    assert_eq!(legacy.part_off_probing_milliseconds, 55);
    assert_eq!(legacy.calibration.version, 2.1);
    assert_eq!(
        legacy.calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::ModelAffine
    );

    let old = NozzleTip::from_xml(
        r#"<nozzle-tip id="O" pick-dwell-milliseconds="12">
             <vacuum-level-part-on-low>5</vacuum-level-part-on-low>
             <vacuum-level-part-on-high>9</vacuum-level-part-on-high>
             <calibration version="1.5" runout-compensation-algorithm="Table"/>
           </nozzle-tip>"#,
    )
    .unwrap();
    assert_eq!(old.method_part_on, VacuumMeasurementMethod::Absolute);
    assert_eq!(old.method_part_off, VacuumMeasurementMethod::None);
    assert_eq!(old.part_off_probing_milliseconds, 12);
    assert_eq!(old.calibration.version, 2.1);
    assert_eq!(
        old.calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine
    );

    let camel = NozzleTip::from_xml(
        r#"<nozzle-tip id="C" pickDwellMilliseconds="7">
             <changerStartToMidSpeed>0.25</changerStartToMidSpeed>
             <visionCalibrationOffset units="Millimeters" x="1" y="2" z="0" rotation="0"/>
             <calibration version="2.1" runoutCompensationAlgorithm="Table">
               <calibrationZOffset value="0.3" units="Millimeters"/>
             </calibration>
           </nozzle-tip>"#,
    )
    .unwrap();
    assert_eq!(camel.pick_dwell_milliseconds, 7);
    assert_eq!(camel.changer_start_to_mid_speed, 0.25);
    assert_eq!(camel.vision_calibration_offset.unwrap().x(), 1.0);
    assert_eq!(camel.calibration.calibration_z_offset.value(), 0.3);
    assert_eq!(
        camel.calibration.runout_compensation_algorithm,
        RunoutCompensationAlgorithm::Table
    );
}

#[test]
fn resolves_each_vision_calibration_location() {
    let tip = NozzleTip::from_xml(
        r#"<nozzle-tip id="V" vision-calibration="TouchLocation">
             <changer-start-location units="Millimeters" x="1"/>
             <changer-mid-location units="Millimeters" x="2"/>
             <changer-mid-location-2 units="Millimeters" x="3"/>
             <changer-end-location units="Millimeters" x="4"/>
             <touch-location units="Millimeters" x="5"/>
           </nozzle-tip>"#,
    )
    .unwrap();
    assert_eq!(tip.vision_calibration_location().unwrap().x(), 5.0);
    for (value, expected) in [
        ("FirstLocation", 1.0),
        ("SecondLocation", 2.0),
        ("ThirdLocation", 3.0),
        ("LastLocation", 4.0),
        ("TouchLocation", 5.0),
    ] {
        let variant = NozzleTip::from_xml(&format!(
            r#"<nozzle-tip id="V" vision-calibration="{value}">
                 <changer-start-location units="Millimeters" x="1"/>
                 <changer-mid-location units="Millimeters" x="2"/>
                 <changer-mid-location-2 units="Millimeters" x="3"/>
                 <changer-end-location units="Millimeters" x="4"/>
                 <touch-location units="Millimeters" x="5"/>
               </nozzle-tip>"#
        ))
        .unwrap();
        assert_eq!(variant.vision_calibration_location().unwrap().x(), expected);
    }
    assert_eq!(tip.id(), "V");
    assert_eq!(tip.name(), "");
}

#[test]
fn supports_named_trait_and_rejects_malformed_tips() {
    let mut tip = NozzleTip::from_xml(r#"<nozzle-tip id="N"/>"#).unwrap();
    openpnp::model::Named::set_name(&mut tip, "Renamed".to_owned());
    assert_eq!(tip.name(), "Renamed");

    let cases = [
        (r#"<nozzle-tip/>"#, "requires id"),
        (
            r#"<nozzle-tip id="N" pick-dwell-milliseconds="abc"/>"#,
            "invalid pick-dwell-milliseconds",
        ),
        (
            r#"<nozzle-tip id="N" vision-calibration="Sideways"/>"#,
            "invalid vision-calibration",
        ),
        (
            r#"<nozzle-tip id="N" vision-calibration-trigger="Never"/>"#,
            "invalid vision-calibration-trigger",
        ),
        (
            r#"<nozzle-tip id="N" z-calibration-trigger="Never"/>"#,
            "invalid z-calibration-trigger",
        ),
        (
            r#"<nozzle-tip id="N"><changer-start-to-mid-speed>NaN</changer-start-to-mid-speed></nozzle-tip>"#,
            "non-finite changer-start-to-mid-speed",
        ),
        (
            r#"<nozzle-tip id="N"><changer-start-location units="Millimeters" x="NaN"/></nozzle-tip>"#,
            "non-finite x",
        ),
        (
            r#"<nozzle-tip id="N"><method-part-on>Sideways</method-part-on></nozzle-tip>"#,
            "invalid vacuum measurement method",
        ),
        (
            r#"<nozzle-tip id="N"><part-on-check-after-pick>maybe</part-on-check-after-pick></nozzle-tip>"#,
            "invalid part-on-check-after-pick",
        ),
        (
            r#"<nozzle-tip id="N"><max-part-height value="1" units="Parsecs"/></nozzle-tip>"#,
            "invalid units",
        ),
        (
            r#"<nozzle-tip id="N"><calibration version="NaN"/></nozzle-tip>"#,
            "non-finite version",
        ),
        (
            r#"<nozzle-tip id="N"><calibration runout-compensation-algorithm="Magic"/></nozzle-tip>"#,
            "invalid runout-compensation-algorithm",
        ),
        (
            r#"<nozzle-tip id="N"><calibration recalibration-trigger="Never"/></nozzle-tip>"#,
            "invalid recalibration-trigger",
        ),
        (
            r#"<nozzle-tip id="N"><calibration background-calibration-method="Magic"/></nozzle-tip>"#,
            "invalid background-calibration-method",
        ),
        (
            r#"<nozzle-tip id="N"><calibration><runout-compensation-lookup>
                  <entry><string>N</string></entry>
                </runout-compensation-lookup></calibration></nozzle-tip>"#,
            "missing record",
        ),
    ];
    for (source, expected) in cases {
        let error = NozzleTip::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(expected),
            "expected {expected:?}, got {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_tip_ids_and_keeps_unknown_xml_readable() {
    let directory = tempfile::tempdir().unwrap();
    let machine = r#"<openpnp-machine><machine><nozzle-tips>
        <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T"/>
        <nozzle-tip id="T"/>
      </nozzle-tips></machine></openpnp-machine>"#;
    write_minimal(directory.path(), machine);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate nozzle tip ID"));

    let tip = NozzleTip::from_xml(
        r#"<nozzle-tip id="U" future-attribute="x">
             <future-element><nested/></future-element>
             <changer-start-to-mid-speed>0.5</changer-start-to-mid-speed>
           </nozzle-tip>"#,
    )
    .unwrap();
    assert_eq!(tip.id, "U");
    assert_eq!(tip.changer_start_to_mid_speed, 0.5);
}
