use super::{
    MainPanel, feeder_display_details, format_dimensions, format_model_location,
    format_nozzle_tip_calibration, format_nozzle_tip_changer, format_nozzle_tip_part_detection,
    format_nozzle_tip_summary, format_reference_actuator_axes,
    format_reference_actuator_coordination, format_reference_actuator_interlock,
    format_reference_actuator_profiles, format_reference_actuator_states,
    format_reference_actuator_summary, format_reference_actuator_values,
    format_reference_axis_backlash, format_reference_axis_limits, format_reference_axis_mapped_cam,
    format_reference_axis_motion, format_reference_axis_summary, format_reference_axis_transform,
    format_reference_camera_calibration, format_reference_camera_capture,
    format_reference_camera_mounting, format_reference_camera_optics,
    format_reference_camera_settling, format_reference_camera_summary,
    format_reference_camera_transform, format_reference_driver_async, format_reference_driver_axes,
    format_reference_driver_commands, format_reference_driver_communications,
    format_reference_driver_motion_rates, format_reference_driver_summary,
    format_reference_head_children, format_reference_head_fiducials, format_reference_head_homing,
    format_reference_head_limits, format_reference_head_summary, format_reference_nozzle_actuators,
    format_reference_nozzle_axes, format_reference_nozzle_summary, format_vision_pipeline_summary,
    format_vision_pipeline_validation, sorted_configured_feeders, sorted_feeders,
    sorted_nozzle_tips, sorted_reference_actuators, sorted_reference_cameras,
    sorted_reference_drivers, sorted_reference_heads, sorted_reference_nozzles,
    vision_catalog_summary, vision_stage_catalog_status, vision_stage_count,
};
use openpnp::configuration::Configuration;
use openpnp::model::{
    LengthUnit, Location, NozzleTip, ReferenceActuator, ReferenceAxis, ReferenceCamera,
    ReferenceDriver, ReferenceHead, ReferenceNozzle, VisionSettings,
};
use openpnp::spi::concrete::ConfigMachine;
use std::path::Path;

#[test]
fn lists_enabled_feeders_sorted_by_id_with_part_ids() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(fixtures).unwrap();
    let feeders = sorted_feeders(&configuration);
    assert!(!feeders.is_empty());
    assert!(feeders.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert!(feeders.contains(&("f0805-1k", "R0805-1K")));
}

#[test]
fn formats_nozzle_tip_summary_without_panicking() {
    let tip = NozzleTip::from_xml(
        r#"<nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip"
            id="NT1" name="Tip 1" pick-dwell-milliseconds="25"
            place-dwell-milliseconds="40" is-push-and-drag-allowed="true">
            <changer-start-to-mid-speed>1.5</changer-start-to-mid-speed>
            <changer-actuator-post-step-one>Release</changer-actuator-post-step-one>
            <calibration enabled="true" version="2.1"
                runout-compensation-algorithm="ModelAffine"
                recalibration-trigger="Manual">
                <pipeline><stages>
                    <cv-stage class="example.Threshold" name="0"/>
                    <cv-stage class="example.DetectCircles" name="results"/>
                </stages></pipeline>
                <runout-compensation-lookup>
                    <entry><string>N1</string>
                        <runout-compensation class="example.Model" center-x="0" center-y="0" radius="0.1" phase-shift="0" units="Millimeters"/>
                    </entry>
                </runout-compensation-lookup>
            </calibration>
            <method-part-on>Absolute</method-part-on>
            <method-part-off>Difference</method-part-off>
        </nozzle-tip>"#,
    )
    .unwrap();
    let summary = format_nozzle_tip_summary(&tip);
    assert!(summary.contains("pick/place dwell 25 / 40 ms"));
    assert!(summary.contains("push and drag allowed"));
    assert!(summary.contains("calibration enabled (ModelAffine)"));
    assert!(summary.contains("2 calibration stage(s)"));
    assert!(summary.contains("1 runout record(s)"));
    let changer = format_nozzle_tip_changer(&tip);
    assert!(changer.contains("speeds 1.50x"));
    assert!(changer.contains("step 1 Release"));
    let detection = format_nozzle_tip_part_detection(&tip);
    assert!(detection.contains("part on Absolute"));
    assert!(detection.contains("part off Difference"));
    let calibration = format_nozzle_tip_calibration(&tip);
    assert!(calibration.contains("algorithm ModelAffine"));
    assert!(calibration.contains("recalibration Manual"));
    assert!(calibration.contains("2 calibration pipeline stage(s)"));

    let minimal = NozzleTip::from_xml(r#"<nozzle-tip id="Bare"/>"#).unwrap();
    assert!(!format_nozzle_tip_summary(&minimal).is_empty());
    assert!(!format_nozzle_tip_changer(&minimal).is_empty());
    assert!(!format_nozzle_tip_part_detection(&minimal).is_empty());
    assert!(!format_nozzle_tip_calibration(&minimal).is_empty());
}

#[test]
fn summarizes_vision_stage_catalog_validation_and_statuses() {
    let catalog = vision_catalog_summary();
    assert!(catalog.contains("descriptor(s)"));
    assert!(catalog.contains("executable"));
    assert!(catalog.contains("not executable"));

    let settings = VisionSettings::from_xml(
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="B" enabled="true">
                <cv-pipeline><stages>
                    <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold" name="binary"
                        threshold="120" future-option="keep"/>
                    <cv-stage class="example.CustomStage" name="custom"/>
                </stages></cv-pipeline>
            </visionSettings>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    let pipeline = settings[0].pipeline.as_ref().unwrap();
    let (known, execution) = vision_stage_catalog_status(&pipeline.stages[0]);
    assert!(known.contains("known"));
    assert!(known.contains("Threshold"));
    assert_eq!(execution, "ported: stage execution is ported");
    let (known, execution) = vision_stage_catalog_status(&pipeline.stages[1]);
    assert_eq!(known, "unknown");
    assert!(execution.contains("unknown stage class"));

    let validation = format_vision_pipeline_validation(pipeline);
    assert!(validation.contains("known stage(s)"));
    assert!(validation.contains("custom"));
    assert!(validation.contains("future-option"));
}

#[test]
fn summarizes_saved_vision_pipelines_and_sorts_tips() {
    let settings = VisionSettings::from_xml(
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="B" enabled="true">
                <cv-pipeline><stages>
                    <cv-stage class="example.A" name="one"/>
                    <cv-stage class="example.B" name="two" enabled="false"/>
                </stages></cv-pipeline>
            </visionSettings>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    assert_eq!(vision_stage_count(&settings[0]), 2);
    let summary = format_vision_pipeline_summary(&settings[0]);
    assert!(summary.contains("kind Bottom"));
    assert!(summary.contains("2 stage(s)"));

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(fixtures).unwrap();
    let tips = sorted_nozzle_tips(&configuration);
    assert_eq!(tips.len(), 3);
    assert_eq!(tips[0].id, "NT1");
    assert!(tips.windows(2).all(|pair| pair[0].id <= pair[1].id));

    let machine = ConfigMachine::from_configuration(&configuration);
    let feeders = sorted_configured_feeders(&machine);
    assert!(
        feeders
            .windows(2)
            .all(|pair| { pair[0].configured_id() <= pair[1].configured_id() })
    );
}

#[test]
fn summarizes_reference_nozzles_and_cameras_without_panicking() {
    let nozzle = ReferenceNozzle::from_xml(
        r#"<nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"
            name="Nozzle 1" rotation-mode="PlacementAngle"
            pick-dwell-milliseconds="5" place-dwell-milliseconds="7"
            changer-enabled="true" current-nozzle-tip-id="NT1"
            axis-X-id="AX" axis-Y-id="AY" axis-Z-id="AZ" axis-rotation-id="AR"
            max-pick-articulation-angle="10" max-alignment-articulation-angle="20"
            version="200">
            <head-offsets units="Millimeters" x="1" y="2" z="3" rotation="0"/>
            <vacuum-actuator-name>VA</vacuum-actuator-name>
            <vacuum-sense-actuator-name>VS</vacuum-sense-actuator-name>
            <blow-off-actuator-name>BO</blow-off-actuator-name>
            <compatible-nozzle-tip-ids>
                <string>NT1</string>
                <string>NT2</string>
            </compatible-nozzle-tip-ids>
            <bottom-camera-offsets>
                <entry><string>C2</string>
                    <location units="Millimeters" x="3" y="4" z="0" rotation="0"/>
                </entry>
            </bottom-camera-offsets>
        </nozzle>"#,
    )
    .unwrap();
    let summary = format_reference_nozzle_summary(&nozzle);
    assert!(summary.contains("PlacementAngle"));
    assert!(summary.contains("pick/place dwell 5 / 7 ms"));
    assert!(summary.contains("changer yes"));
    assert!(summary.contains("loaded tip NT1"));
    let axes = format_reference_nozzle_axes(&nozzle);
    assert!(axes.contains("X AX"));
    assert!(axes.contains("head offsets"));
    assert!(axes.contains("articulation pick 10°"));
    let actuators = format_reference_nozzle_actuators(&nozzle);
    assert!(actuators.contains("vacuum VA"));
    assert!(actuators.contains("vacuum sense VS"));
    assert!(actuators.contains("blow-off BO"));
    assert!(actuators.contains("version 200"));

    let bare_nozzle = ReferenceNozzle::from_xml(r#"<nozzle id="Bare"/>"#).unwrap();
    assert!(!format_reference_nozzle_summary(&bare_nozzle).is_empty());
    assert!(!format_reference_nozzle_axes(&bare_nozzle).is_empty());
    assert!(!format_reference_nozzle_actuators(&bare_nozzle).is_empty());

    let camera = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.ImageCamera" id="C1"
            name="Camera 1" looking="Up" width="640" height="480" fps="24.5"
            rotation="90" flip-x="true" offset-x="2" offset-y="3"
            crop-width="10" crop-height="20" scale-width="30" scale-height="40"
            deinterlace="true" capture-try-count="4" capture-try-timeout-ms="500"
            focus-sensing-method="AutoFocus" settle-method="Mean"
            settle-time-ms="250" settle-threshold="0.8" device-index="2"
            preferred-width="1024" preferred-height="768">
            <head-offsets units="Millimeters" x="10" y="20" z="30" rotation="0"/>
            <units-per-pixel units="Millimeters" x="0.05" y="0.05" z="0" rotation="0"/>
            <calibration enabled="true">
                <camera-matrix>1 0 0 0 1 0 0 0 1</camera-matrix>
                <distortion-coefficients>0 0 0 0 0</distortion-coefficients>
            </calibration>
        </camera>"#,
    )
    .unwrap();
    let summary = format_reference_camera_summary(&camera);
    assert!(summary.contains("Up"));
    assert!(summary.contains("640 × 480"));
    assert!(summary.contains("24.5 fps"));
    assert!(format_reference_camera_mounting(&camera).contains("head offsets"));
    assert!(format_reference_camera_optics(&camera).contains("units/pixel"));
    let transform = format_reference_camera_transform(&camera);
    assert!(transform.contains("rotation 90°"));
    assert!(transform.contains("flip X yes"));
    let capture = format_reference_camera_capture(&camera);
    assert!(capture.contains("retries 4"));
    assert!(capture.contains("focus AutoFocus"));
    assert!(capture.contains("1024 × 768"));
    let settling = format_reference_camera_settling(&camera);
    assert!(settling.contains("method Mean"));
    assert!(settling.contains("threshold 0.800"));
    let calibration = format_reference_camera_calibration(&camera);
    assert!(calibration.contains("lens yes (9 matrix value(s), 5 distortion value(s))"));
    assert!(calibration.contains("advanced none"));

    let bare_camera = ReferenceCamera::from_xml(r#"<camera id="Bare"/>"#).unwrap();
    assert!(!format_reference_camera_summary(&bare_camera).is_empty());
    assert!(!format_reference_camera_mounting(&bare_camera).is_empty());
    assert!(!format_reference_camera_optics(&bare_camera).is_empty());
    assert!(!format_reference_camera_transform(&bare_camera).is_empty());
    assert!(!format_reference_camera_capture(&bare_camera).is_empty());
    assert!(!format_reference_camera_settling(&bare_camera).is_empty());
    assert!(!format_reference_camera_calibration(&bare_camera).is_empty());

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(fixtures).unwrap();
    let nozzles = sorted_reference_nozzles(&configuration);
    assert_eq!(nozzles.len(), 2);
    assert!(nozzles.windows(2).all(|pair| pair[0].id <= pair[1].id));
    let cameras = sorted_reference_cameras(&configuration);
    assert_eq!(cameras.len(), 2);
    assert!(cameras.windows(2).all(|pair| pair[0].id <= pair[1].id));
}

#[test]
fn summarizes_reference_heads_and_actuators_without_panicking() {
    let head = ReferenceHead::from_xml(
        r#"<head id="H1" name="Head One"
            class="org.openpnp.machine.reference.ReferenceHead"
            visual-homing-method="ResetToFiducialLocation"
            vacuum-pump-control="KeepRunning" pump-on-wait-milliseconds="250"
            nozzle-solution="DualCam" nozzle-solutions-multiplier="2">
            <park-location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
            <soft-limits-enabled>true</soft-limits-enabled>
            <min-location units="Millimeters" x="0" y="0" z="-50" rotation="0"/>
            <max-location units="Millimeters" x="200" y="200" z="0" rotation="360"/>
            <z-probe-actuator-name>Probe</z-probe-actuator-name>
            <pump-actuator-name>Pump</pump-actuator-name>
            <homing-fiducial-location units="Millimeters" x="1" y="2" z="0" rotation="0"/>
            <calibration-primary-fiducial-location units="Millimeters" x="3" y="4" z="0" rotation="0"/>
            <calibration-primary-fiducial-diameter value="1.5" units="Millimeters"/>
            <calibration-secondary-fiducial-location units="Millimeters" x="5" y="6" z="0" rotation="0"/>
            <calibration-secondary-fiducial-diameter value="2" units="Millimeters"/>
            <calibration-test-object-diameter value="3" units="Millimeters"/>
            <nozzles><nozzle id="N1"/></nozzles>
            <cameras><camera id="C1"/></cameras>
            <actuators><actuator id="A1"/></actuators>
        </head>"#,
    )
    .unwrap();
    let summary = format_reference_head_summary(&head);
    assert!(summary.contains("ResetToFiducialLocation"));
    assert!(summary.contains("KeepRunning"));
    assert!(summary.contains("1 nozzle(s), 1 camera(s), 1 actuator(s)"));
    assert!(format_reference_head_homing(&head).contains("pump wait 250 ms"));
    let limits = format_reference_head_limits(&head);
    assert!(limits.contains("soft limits yes"));
    assert!(limits.contains("min"));
    let fiducials = format_reference_head_fiducials(&head);
    assert!(fiducials.contains("diameter 1.5"));
    assert!(fiducials.contains("test object diameter 3"));
    let children = format_reference_head_children(&head);
    assert!(children.contains("DualCam (multiplier 2)"));
    assert!(children.contains("nozzles [N1]"));

    let bare_head = ReferenceHead::from_xml(r#"<head id="Bare"/>"#).unwrap();
    assert!(!format_reference_head_summary(&bare_head).is_empty());
    assert!(!format_reference_head_homing(&bare_head).is_empty());
    assert!(!format_reference_head_limits(&bare_head).is_empty());
    assert!(!format_reference_head_fiducials(&bare_head).is_empty());
    assert!(!format_reference_head_children(&bare_head).is_empty());

    let actuator = ReferenceActuator::from_xml(
        r#"<actuator id="A1" name="Actuator One"
            class="org.openpnp.machine.reference.ReferenceActuator"
            driver-id="D1" index="2" version="1.1" value-type="Double"
            value-type-confirmed="true" default-on-double="2.5"
            default-on-string="on" default-off-double="0" default-off-string="off"
            interlock-actuator="true" coordinated-before-actuate-enum="WaitForStillstand"
            coordinated-after-actuate-enum="CommandStillstand"
            coordinated-before-read-enum="None"
            enabled-actuation="ActuateOn" homed-actuation="ActuateOff"
            disabled-actuation="AssumeUnknown" axis-X-id="AX" axis-Y-id="AY"
            axis-Z-id="AZ" axis-rotation-id="AR">
            <head-offsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
            <safe-z value="9" units="Millimeters"/>
            <interlock-monitor interlock-type="SignalAxesParked"
                interlock-axis1-id="AX" confirmation-good-min="0"
                confirmation-good-max="10" confirmation-pattern="ok"
                confirmation-by-regex="true" conditional-actuator-id="A2"
                conditional-actuator-state="SwitchedOff"
                conditional-speed-min="0" conditional-speed-max="100"/>
            <actuator-profiles actuator1-id="A1" actuator2-id="A2">
                <profile name="P1" default-on="true" default-off="false">
                    <value1 class="java.lang.Double">1.0</value1>
                    <value2 class="java.lang.String">two</value2>
                </profile>
            </actuator-profiles>
        </actuator>"#,
    )
    .unwrap();
    let summary = format_reference_actuator_summary(&actuator);
    assert!(summary.contains("driver D1 index 2"));
    assert!(summary.contains("type Double"));
    assert!(summary.contains("1 profile(s)"));
    let values = format_reference_actuator_values(&actuator);
    assert!(values.contains("version 1.1"));
    assert!(values.contains("on double 2.5 string on"));
    let coordination = format_reference_actuator_coordination(&actuator);
    assert!(coordination.contains("before actuate WaitForStillstand"));
    assert!(coordination.contains("after actuate CommandStillstand"));
    let interlock = format_reference_actuator_interlock(&actuator);
    assert!(interlock.contains("interlock actuator yes"));
    assert!(interlock.contains("monitor type SignalAxesParked"));
    assert!(interlock.contains("conditional A2 is SwitchedOff"));
    let states = format_reference_actuator_states(&actuator);
    assert!(states.contains("enabled ActuateOn"));
    assert!(states.contains("disabled AssumeUnknown"));
    let axes = format_reference_actuator_axes(&actuator);
    assert!(axes.contains("X AX"));
    assert!(axes.contains("safe Z 9"));
    let profiles = format_reference_actuator_profiles(&actuator);
    assert!(profiles.contains("linked actuators [A1, A2, -, -, -, -]"));
    assert!(profiles.contains("P1 (default on yes, off no, 2 value(s))"));

    let bare_actuator = ReferenceActuator::from_xml(r#"<actuator id="Bare"/>"#).unwrap();
    assert!(!format_reference_actuator_summary(&bare_actuator).is_empty());
    assert!(!format_reference_actuator_values(&bare_actuator).is_empty());
    assert!(!format_reference_actuator_coordination(&bare_actuator).is_empty());
    assert!(!format_reference_actuator_interlock(&bare_actuator).is_empty());
    assert!(!format_reference_actuator_states(&bare_actuator).is_empty());
    assert!(!format_reference_actuator_axes(&bare_actuator).is_empty());
    assert_eq!(format_reference_actuator_profiles(&bare_actuator), "none");

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(fixtures).unwrap();
    let heads = sorted_reference_heads(&configuration);
    assert!(!heads.is_empty());
    assert!(heads.windows(2).all(|pair| pair[0].id <= pair[1].id));
    let actuators = sorted_reference_actuators(&configuration);
    assert!(!actuators.is_empty());
    assert!(actuators.windows(2).all(|pair| pair[0].id <= pair[1].id));
}

#[test]
fn summarizes_reference_drivers_and_feeder_details_without_panicking() {
    let driver = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.GcodeAsyncDriver"
            id="D1" name="Async" motion-control-type="Simulated3rdOrderControl"
            communications="tcp" units="Inches" max-feed-rate="1200"
            connecting-wait="false" supporting-pre-move="false"
            writer-polling-interval="250" writer-queue-timeout="90000"
            max-commands-queued="250" interpolation-max-steps="64"
            interpolation-jerk-steps="8" interpolation-time-step="0.002"
            interpolation-min-step="8">
          <serial line-ending-type="CRLF" port-name="COM7" baud="57600"
              flow-control="RtsCts" data-bits="Seven" stop-bits="Two" parity="Even"/>
          <tcp line-ending-type="CR" ip-address="192.168.1.20" port="2323"/>
          <homing-fiducial-location units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          <detected-firmware>FIRMWARE_NAME:Test</detected-firmware>
          <command type="MOVE_TO_COMMAND" head-mountable-id="N1"><text>G1</text></command>
          <command type="COMMAND_CONFIRM_REGEX"><text>^ok</text></command>
          <axes><axis id="AX1"/></axes>
          <junction-deviation value="0.05" units="Millimeters"/>
        </driver>"#,
    )
    .unwrap();
    let summary = format_reference_driver_summary(&driver);
    assert!(summary.contains("GcodeAsyncDriver"));
    assert!(summary.contains("communications tcp"));
    assert!(summary.contains("Simulated3rdOrderControl"));
    assert!(summary.contains("2 command(s)"));
    assert!(summary.contains("1 axis binding(s)"));
    let communications = format_reference_driver_communications(&driver);
    assert!(communications.contains("selected tcp"));
    assert!(communications.contains("serial port COM7 baud 57600"));
    assert!(communications.contains("data bits 7"));
    assert!(communications.contains("parity Even"));
    assert!(communications.contains("tcp 192.168.1.20:2323 line ending CR"));
    let motion = format_reference_driver_motion_rates(&driver);
    assert!(motion.contains("motion Simulated3rdOrderControl"));
    assert!(motion.contains("units \""));
    assert!(motion.contains("max feed 1200"));
    assert!(motion.contains("pre-move no"));
    assert!(motion.contains("firmware FIRMWARE_NAME:Test"));
    let async_settings = format_reference_driver_async(&driver);
    assert!(async_settings.contains("async yes"));
    assert!(async_settings.contains("polling 250 ms"));
    assert!(async_settings.contains("max queued 250"));
    assert!(async_settings.contains("junction deviation 0.050mm"));
    let commands = format_reference_driver_commands(&driver);
    assert!(commands.contains("2 command(s): MOVE_TO_COMMAND [N1], COMMAND_CONFIRM_REGEX"));
    assert_eq!(format_reference_driver_axes(&driver), "AX1");

    let bare_driver = ReferenceDriver::from_xml(
        r#"<driver class="org.openpnp.machine.reference.driver.NullDriver" id="Bare"/>"#,
    )
    .unwrap();
    assert!(!format_reference_driver_summary(&bare_driver).is_empty());
    assert!(!format_reference_driver_communications(&bare_driver).is_empty());
    assert!(!format_reference_driver_motion_rates(&bare_driver).is_empty());
    assert!(!format_reference_driver_async(&bare_driver).is_empty());
    assert_eq!(format_reference_driver_commands(&bare_driver), "none");
    assert_eq!(format_reference_driver_axes(&bare_driver), "-");

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(fixtures).unwrap();
    let drivers = sorted_reference_drivers(&configuration);
    assert!(!drivers.is_empty());
    assert!(drivers.windows(2).all(|pair| pair[0].id <= pair[1].id));
    let details = feeder_display_details(&configuration);
    let feeder = details.get("f0805-1k").unwrap();
    assert_eq!(feeder.class_name.as_deref(), Some("ReferenceAutoFeeder"));
    assert_eq!(feeder.feed_options.as_deref(), Some("Normal"));
    assert!(
        feeder
            .location
            .as_deref()
            .is_some_and(|location| location.contains("x 145.0"))
    );
    assert!(
        feeder
            .saved_state
            .iter()
            .any(|state| state == "feed-retry-count 3")
    );
}

#[test]
fn exposes_mainframe_sections_in_order() {
    assert_eq!(
        MainPanel::ALL.map(MainPanel::label),
        [
            "Job",
            "Panels",
            "Boards",
            "Parts",
            "Packages",
            "Vision",
            "Feeders",
            "Machine Setup",
            "Issues and Solutions",
            "Log",
            "Simulation",
            "Live Run",
            "Setup",
            "Camera",
        ]
    );
    assert_eq!(MainPanel::default(), MainPanel::Job);
}

#[test]
fn summarizes_reference_axes_without_panicking() {
    let controller = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis"
            id="AX1" name="Lift" type="Z" driver-id="D1" letter="U"
            version="2.0" backlash-compensation-method="DirectionalSneakUp"
            backlash-speed-factor="0.4" limit-rotation="true"
            wrap-around-rotation="true" invert-linear-rotational="true"
            soft-limit-low-enabled="true" soft-limit-high-enabled="true"
            safe-zone-low-enabled="true" safe-zone-high-enabled="true">
          <home-coordinate value="0.5" units="Millimeters"/>
          <acceptable-tolerance value="1" units="Millimeters"/>
          <backlash-offset value="0.25" units="Millimeters"/>
          <sneak-up-offset value="0.1" units="Millimeters"/>
          <soft-limit-low value="-5" units="Millimeters"/>
          <soft-limit-high value="100" units="Millimeters"/>
          <safe-zone-low value="-1" units="Millimeters"/>
          <safe-zone-high value="90" units="Millimeters"/>
          <feedrate-per-second value="10" units="Millimeters"/>
          <acceleration-per-second-2 value="20" units="Millimeters"/>
          <jerk-per-second-3 value="30" units="Millimeters"/>
          <resolution>0.005</resolution>
          <pre-move-command>G4 P10</pre-move-command>
        </axis>"#,
    )
    .unwrap();
    let summary = format_reference_axis_summary(&controller);
    assert!(summary.contains("Controller"));
    assert!(summary.contains("type Z"));
    assert!(summary.contains("driver D1"));
    assert!(summary.contains("letter U"));
    let motion = format_reference_axis_motion(&controller);
    assert!(motion.contains("feed"));
    assert!(motion.contains("pre-move G4 P10"));
    let limits = format_reference_axis_limits(&controller);
    assert!(limits.contains("soft low"));
    assert!(limits.contains("safe zone low"));
    let backlash = format_reference_axis_backlash(&controller);
    assert!(backlash.contains("DirectionalSneakUp"));
    assert!(backlash.contains("limit rotation yes"));
    assert!(format_reference_axis_transform(&controller).contains("mm coefficients"));
    assert!(!format_reference_axis_mapped_cam(&controller).is_empty());

    let transform = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceLinearTransformAxis"
            id="T1" name="Tilt" type="Rotation" input-axis-Y-id="Y0"
            factor-x="1.0" factor-y="0.5" compensation="true">
          <offset value="2" units="Millimeters"/>
        </axis>"#,
    )
    .unwrap();
    let transform_details = format_reference_axis_transform(&transform);
    assert!(transform_details.contains("inputs X - Y Y0"));
    assert!(transform_details.contains("factors X 1 Y 0.5"));
    assert!(transform_details.contains("compensation yes"));
    assert!(transform_details.contains("mm coefficients"));

    let mapped = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceMappedAxis"
            id="M1" type="X" input-axis-id="X0">
          <map-input-0 value="0" units="Millimeters"/>
          <map-output-0 value="10" units="Millimeters"/>
          <map-input-1 value="10" units="Millimeters"/>
          <map-output-1 value="0" units="Millimeters"/>
        </axis>"#,
    )
    .unwrap();
    let mapped_details = format_reference_axis_mapped_cam(&mapped);
    assert!(mapped_details.contains("mapped input X0"));
    assert!(mapped_details.contains("scale -1.000000"));

    let cam = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceCamCounterClockwiseAxis"
            id="C1" type="Rotation" input-axis-id="X0">
          <cam-radius value="30" units="Millimeters"/>
          <cam-arms-angle>90</cam-arms-angle>
          <cam-wheel-radius value="2" units="Millimeters"/>
          <cam-wheel-gap value="0.5" units="Millimeters"/>
        </axis>"#,
    )
    .unwrap();
    let cam_details = format_reference_axis_mapped_cam(&cam);
    assert!(cam_details.contains("cam radius"));
    assert!(cam_details.contains("arms angle 90"));

    let bare = ReferenceAxis::from_xml(r#"<axis id="Bare"/>"#).unwrap();
    assert!(!format_reference_axis_summary(&bare).is_empty());
    assert!(!format_reference_axis_motion(&bare).is_empty());
    assert!(!format_reference_axis_limits(&bare).is_empty());
    assert!(!format_reference_axis_backlash(&bare).is_empty());
    assert!(!format_reference_axis_transform(&bare).is_empty());
    assert!(!format_reference_axis_mapped_cam(&bare).is_empty());
}

#[test]
fn formats_model_locations_and_dimensions_without_panicking() {
    let inches = Location::new(LengthUnit::Inches, 1.0, 2.0, 0.0, 0.0);
    let dimensions = format_dimensions(inches);
    assert!(dimensions.contains("1.000 × 2.000 \""));
    assert!(dimensions.contains("25.400 × 50.800 mm"));

    let placement = format_model_location(inches);
    assert_eq!(placement, "25.400, 50.800 mm");

    let no_units = Location::from_optional_units(None, 3.0, 4.0, 0.0, 0.0);
    assert!(format_dimensions(no_units).contains("cannot convert"));
    assert_eq!(format_model_location(no_units), "3.000, 4.000 ?");
}
