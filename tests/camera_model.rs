use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    CameraBackgroundScenario, CameraLooking, CameraSettleMethod, FocusSensingMethod, Identifiable,
    Length, LengthUnit, Named, ReferenceCamera,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(cameras: &str, heads: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                <heads>{heads}</heads>
                <cameras>{cameras}</cameras>
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn loads_sample_machine_cameras_through_configuration() {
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
    let cameras = configuration.reference_cameras();
    assert_eq!(cameras.len(), 2);
    let top = configuration.reference_camera("C1").unwrap();
    assert_eq!(top.id(), "C1");
    assert_eq!(top.name(), "Top");
    assert_eq!(top.head_id.as_deref(), Some("H1"));
    assert_eq!(
        top.class_name.as_deref(),
        Some("org.openpnp.machine.reference.camera.ImageCamera")
    );
    assert_eq!(top.short_class_name(), Some("ImageCamera"));
    assert_eq!(top.looking, CameraLooking::Down);
    assert!(!top.looks_up());
    assert_eq!(top.axis_x_id.as_deref(), Some("AXS160eec8e1016a79c"));
    assert_eq!(top.axis_y_id.as_deref(), Some("AXS160eec8a16d00578"));
    assert_eq!(top.axis_z_id.as_deref(), Some("AXS1610cec555448300"));
    assert_eq!(top.axis_rotation_id.as_deref(), Some("AXS1610ced371c1f70c"));
    assert_eq!(top.width, Some(640));
    assert_eq!(top.height, Some(480));
    assert_eq!(top.fps, 24.0);
    assert_eq!(top.units_per_pixel.x(), 0.04233);
    assert_eq!(top.units_per_pixel.y(), 0.04233);
    assert_eq!(top.head_offsets.x(), 0.0);
    assert_eq!(top.safe_z, Some(Length::new(0.0, LengthUnit::Millimeters)));
    assert_eq!(
        top.vision_provider_class.as_deref(),
        Some("org.openpnp.machine.reference.vision.OpenCvVisionProvider")
    );
    assert_eq!(
        top.source_uri.as_deref(),
        Some("classpath://samples/pnp-test/pnp-test.png")
    );
    assert_eq!(
        top.light_actuator_id.as_deref(),
        Some("ACT16585258b3af5bf0")
    );
    assert!(top.before_capture_light_on);
    assert!(top.user_action_light_on);
    assert!(top.after_capture_light_off);
    assert!(top.anti_glare_light_off);
    assert!(!top.allow_machine_actuators);
    assert_eq!(top.settle_method, Some(CameraSettleMethod::Euclidean));
    assert_eq!(top.settle_time_ms, 0);
    assert_eq!(top.settle_timeout_ms, 500);
    assert_eq!(top.settle_threshold, 0.28);
    assert_eq!(top.settle_debounce, 3);
    assert!(top.settle_diagnostics);
    assert_eq!(top.pick_location_tolerance_mm, 0.1);
    assert_eq!(top.pick_location_minimum_score, 0.85);
    assert_eq!(top.place_location_tolerance_mm, 0.1);
    assert_eq!(top.place_location_minimum_score, 0.58);
    assert!(top.filter_test_image_vision);
    assert!(top.sub_pixel_rendering);
    assert!(!top.calibration.enabled);
    assert_eq!(top.calibration.camera_matrix.len(), 9);
    assert!(
        top.calibration
            .camera_matrix
            .iter()
            .all(|value| *value == 0.0)
    );
    assert_eq!(top.calibration.distortion_coefficients.len(), 5);

    let bottom = configuration.reference_camera("C2").unwrap();
    assert_eq!(bottom.head_id, None);
    assert_eq!(bottom.name(), "Bottom");
    assert_eq!(bottom.looking, CameraLooking::Up);
    assert!(bottom.looks_up());
    assert_eq!(bottom.short_class_name(), Some("SimulatedUpCamera"));
    assert_eq!(bottom.width, Some(640));
    assert_eq!(bottom.height, Some(480));
    assert_eq!(bottom.units_per_pixel.x(), 0.0134375);
    assert_eq!(bottom.head_offsets.x(), 118.799);
    assert_eq!(bottom.head_offsets.y(), 7.117);
    assert_eq!(bottom.head_offsets.z(), -10.0);
    assert_eq!(bottom.error_offsets.x(), 0.0);
    assert_eq!(bottom.settle_threshold, 0.2);
    assert_eq!(bottom.source_uri, None);
    assert_eq!(
        bottom.background_scenario,
        Some(CameraBackgroundScenario::Dark)
    );
    assert_eq!(
        bottom.focal_length,
        Some(Length::new(6.0, LengthUnit::Millimeters))
    );
    assert_eq!(
        bottom.sensor_diagonal,
        Some(Length::new(4.4, LengthUnit::Millimeters))
    );

    let machine = configuration.machine_configuration();
    assert_eq!(machine.reference_cameras().len(), 2);
    assert!(machine.reference_camera("C1").is_some());
    assert!(machine.reference_camera("missing").is_none());
}

#[test]
fn parses_full_reference_camera_fields_and_capture_metadata() {
    let camera = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.OpenPnpCaptureCamera"
            id="C9" name="Capture" looking="Up"
            axis-X-id="AX" axis-y-id="AY" axis-Z-id="AZ" axis-rotation-id="AR"
            width="1280" height="720" fps="30.5" suspend-preview-in-tasks="true"
            auto-visible="true" shown-in-multi-camera-view="false"
            before-capture-light-on="false" user-action-light-on="false"
            after-capture-light-off="true" anti-glare-light-off="true"
            light-actuator-id="LIGHT" allow-machine-actuators="true"
            rotation="90" flip-x="true" flip-y="true" offset-x="3" offset-y="-4"
            crop-width="10" crop-height="20" scale-width="30" scale-height="40"
            deinterlace="true" red-balance="1.1" green-balance="1.2"
            blue-balance="1.3" red-gamma="2.1" green-gamma="2.2" blue-gamma="2.3"
            white-balance-lead-fractile="0.75" white-balance-clip-fractile="0.95"
            white-balance-gamma-fractile="0.45" capture-try-count="7"
            capture-try-timeout-ms="3000" focus-sensing-method="AutoFocus"
            enable-units-per-pixel-3-d="true" auto-view-plane-z="true"
            max-relative-motion="0.1" min-motion-template-match-score="0.8"
            min-contrast-range="12" settle-method="Motion" settle-time-ms="123"
            settle-timeout-ms="456" settle-threshold="0.15" settle-debounce="2"
            settle-full-color="true" settle-gaussian-blur="5" settle-gradients="true"
            settle-mask-circle="0.3" settle-contrast-enhance="0.2"
            settle-diagnostics="true" pick-location-tolerance-mm="0.2"
            pick-location-minimum-score="0.7" place-location-tolerance-mm="0.3"
            place-location-minimum-score="0.6" filter-test-image-vision="false"
            sub-pixel-rendering="false" unique-id="USB-CAM" format-id="4"
            freeze-properties="true" deviceIndex="2" preferredWidth="800"
            preferredHeight="600">
          <units-per-pixel units="Millimeters" x="0.05" y="0.06" z="7" rotation="1"/>
          <units-per-pixel-secondary units="Millimeters" x="0.04" y="0.045" z="8" rotation="2"/>
          <camera-primary-z units="Millimeters" value="7.5"/>
          <camera-secondary-z units="Millimeters" value="8.5"/>
          <default-z units="Millimeters" value="9.5"/>
          <roaming-radius units="Millimeters" value="4.5"/>
          <vision-provider class="example.VisionProvider"/>
          <focus-provider class="example.FocusProvider"/>
          <head-offsets units="Millimeters" x="10" y="20" z="30" rotation="45"/>
          <safe-z units="Millimeters" value="12"/>
          <error-offsets units="Millimeters" x="0.5" y="0.25" z="0" rotation="0"/>
          <calibration enabled="true">
            <camera-matrix length="9">1, 0, 2, 0, 3, 4, 0, 0, 1</camera-matrix>
            <distortion-coefficients length="5">0.1, 0.2, 0.3, 0.4, 0.5</distortion-coefficients>
          </calibration>
          <advanced-calibration enabled="true"
              overriding-old-transforms-and-distortion-correction-settings="true"
              valid="true" data-available="true" alpha-percent="0"
              raw-cropped-image-width="1920" raw-cropped-image-height="1080">
            <camera-matrix length="9">1, 0, 0, 0, 1, 0, 0, 0, 1</camera-matrix>
            <distortion-coefficients length="5">0, 0, 0, 0, 0</distortion-coefficients>
            <rectification-matrix length="9">1, 0, 0, 0, 1, 0, 0, 0, 1</rectification-matrix>
            <calibrated-offsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
          </advanced-calibration>
          <red-color-map>1, 2, 3</red-color-map>
          <green-color-map length="2">4 5</green-color-map>
          <blue-color-map>6,7</blue-color-map>
          <exposure property="Exposure" value="12" auto="true"/>
          <white-balance property="WhiteBalance" value="5000"/>
          <future-field keep="true"/>
        </camera>"#,
    )
    .unwrap();

    assert_eq!(camera.id(), "C9");
    assert_eq!(camera.name(), "Capture");
    assert_eq!(camera.head_id, None);
    assert_eq!(camera.looking, CameraLooking::Up);
    assert_eq!(camera.axis_x_id.as_deref(), Some("AX"));
    assert_eq!(camera.axis_y_id.as_deref(), Some("AY"));
    assert_eq!(camera.axis_z_id.as_deref(), Some("AZ"));
    assert_eq!(camera.axis_rotation_id.as_deref(), Some("AR"));
    assert_eq!(camera.width, Some(1280));
    assert_eq!(camera.height, Some(720));
    assert_eq!(camera.fps, 30.5);
    assert!(camera.suspend_preview_in_tasks);
    assert!(camera.auto_visible);
    assert!(!camera.shown_in_multi_camera_view);
    assert!(!camera.before_capture_light_on);
    assert!(!camera.user_action_light_on);
    assert!(camera.after_capture_light_off);
    assert!(camera.anti_glare_light_off);
    assert_eq!(camera.light_actuator_id.as_deref(), Some("LIGHT"));
    assert!(camera.allow_machine_actuators);
    assert_eq!(camera.rotation, 90.0);
    assert!(camera.flip_x && camera.flip_y);
    assert_eq!((camera.offset_x, camera.offset_y), (3, -4));
    assert_eq!((camera.crop_width, camera.crop_height), (10, 20));
    assert_eq!((camera.scale_width, camera.scale_height), (30, 40));
    assert!(camera.deinterlace);
    assert_eq!(camera.red_balance, 1.1);
    assert_eq!(camera.green_balance, 1.2);
    assert_eq!(camera.blue_balance, 1.3);
    assert_eq!(camera.red_gamma, 2.1);
    assert_eq!(camera.green_gamma, 2.2);
    assert_eq!(camera.blue_gamma, 2.3);
    assert_eq!(camera.white_balance_lead_fractile, 0.75);
    assert_eq!(camera.white_balance_clip_fractile, 0.95);
    assert_eq!(camera.white_balance_gamma_fractile, 0.45);
    assert_eq!(camera.capture_try_count, 7);
    assert_eq!(camera.capture_try_timeout_ms, 3000);
    assert_eq!(camera.focus_sensing_method, FocusSensingMethod::AutoFocus);
    assert_eq!(camera.units_per_pixel.x(), 0.05);
    assert_eq!(camera.units_per_pixel.rotation(), 1.0);
    assert_eq!(camera.units_per_pixel_secondary.unwrap().y(), 0.045);
    assert_eq!(
        camera.camera_primary_z,
        Some(Length::new(7.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        camera.camera_secondary_z,
        Some(Length::new(8.5, LengthUnit::Millimeters))
    );
    assert_eq!(
        camera.default_z,
        Some(Length::new(9.5, LengthUnit::Millimeters))
    );
    assert!(camera.enable_units_per_pixel_3d);
    assert!(camera.auto_view_plane_z);
    assert_eq!(camera.roaming_radius.value(), 4.5);
    assert_eq!(
        camera.vision_provider_class.as_deref(),
        Some("example.VisionProvider")
    );
    assert_eq!(
        camera.focus_provider_class.as_deref(),
        Some("example.FocusProvider")
    );
    assert_eq!(camera.head_offsets.x(), 10.0);
    assert_eq!(camera.head_offsets.rotation(), 45.0);
    assert_eq!(
        camera.safe_z,
        Some(Length::new(12.0, LengthUnit::Millimeters))
    );
    assert_eq!(camera.error_offsets.y(), 0.25);
    assert!(camera.calibration.enabled);
    assert_eq!(
        camera.calibration.camera_matrix,
        [1.0, 0.0, 2.0, 0.0, 3.0, 4.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        camera.calibration.distortion_coefficients,
        [0.1, 0.2, 0.3, 0.4, 0.5]
    );
    let advanced = camera.advanced_calibration.as_ref().unwrap();
    assert!(advanced.enabled);
    assert!(advanced.overriding_old_transforms_and_distortion_correction_settings);
    assert!(advanced.valid);
    assert!(advanced.data_available);
    assert_eq!(advanced.alpha_percent, 0);
    assert_eq!(advanced.raw_cropped_image_width, Some(1920));
    assert_eq!(advanced.raw_cropped_image_height, Some(1080));
    assert_eq!(advanced.rectification_matrix.len(), 9);
    assert_eq!(advanced.calibrated_offsets.unwrap().z(), 3.0);
    assert_eq!(camera.calibrated_head_offsets().x(), 11.0);
    assert_eq!(camera.calibrated_head_offsets().y(), 22.0);
    assert_eq!(camera.calibrated_head_offsets().z(), 33.0);
    assert_eq!(camera.calibrated_head_offsets().rotation(), 49.0);
    assert_eq!(camera.red_color_map, [1.0, 2.0, 3.0]);
    assert_eq!(camera.green_color_map, [4.0, 5.0]);
    assert_eq!(camera.blue_color_map, [6.0, 7.0]);
    assert_eq!(camera.pick_location_tolerance_mm, 0.2);
    assert_eq!(camera.pick_location_minimum_score, 0.7);
    assert_eq!(camera.place_location_tolerance_mm, 0.3);
    assert_eq!(camera.place_location_minimum_score, 0.6);
    assert!(!camera.filter_test_image_vision);
    assert!(!camera.sub_pixel_rendering);
    assert_eq!(camera.unique_id.as_deref(), Some("USB-CAM"));
    assert_eq!(camera.format_id, Some(4));
    assert!(camera.freeze_properties);
    assert_eq!(camera.device_index, Some(2));
    assert_eq!(camera.preferred_width, Some(800));
    assert_eq!(camera.preferred_height, Some(600));
    let exposure = camera.capture_properties.get("exposure").unwrap();
    assert_eq!(exposure.property.as_deref(), Some("Exposure"));
    assert_eq!(exposure.value, Some(12));
    assert_eq!(exposure.auto, Some(true));
    let white_balance = camera.capture_properties.get("white-balance").unwrap();
    assert_eq!(white_balance.value, Some(5000));
    assert_eq!(white_balance.auto, None);
}

#[test]
fn defaults_and_legacy_camel_case_fields_are_readable() {
    let minimal = ReferenceCamera::from_xml(r#"<camera id="C0"/>"#).unwrap();
    assert_eq!(minimal.name, None);
    assert_eq!(minimal.head_id, None);
    assert_eq!(minimal.looking, CameraLooking::Down);
    assert_eq!(minimal.head_offsets.x(), 0.0);
    assert_eq!(minimal.units_per_pixel.x(), 0.0);
    assert_eq!(minimal.width, None);
    assert_eq!(minimal.height, None);
    assert_eq!(minimal.fps, 5.0);
    assert!(minimal.before_capture_light_on);
    assert!(minimal.user_action_light_on);
    assert!(!minimal.after_capture_light_off);
    assert!(!minimal.anti_glare_light_off);
    assert!(minimal.shown_in_multi_camera_view);
    assert!(!minimal.auto_visible);
    assert_eq!(minimal.settle_method, None);
    assert_eq!(minimal.settle_time_ms, 250);
    assert_eq!(minimal.settle_timeout_ms, 500);
    assert_eq!(minimal.settle_threshold, 0.0);
    assert_eq!(minimal.settle_debounce, 0);
    assert_eq!(minimal.max_relative_motion, 0.05);
    assert_eq!(minimal.min_motion_template_match_score, 0.9);
    assert_eq!(minimal.min_contrast_range, 16.0);
    assert_eq!(minimal.capture_try_count, 4);
    assert_eq!(minimal.capture_try_timeout_ms, 2000);
    assert_eq!(minimal.focus_sensing_method, FocusSensingMethod::None);
    assert_eq!(minimal.red_balance, 1.0);
    assert_eq!(minimal.blue_gamma, 1.0);
    assert_eq!(minimal.white_balance_lead_fractile, 0.8);
    assert_eq!(minimal.white_balance_clip_fractile, 0.99);
    assert_eq!(minimal.white_balance_gamma_fractile, 0.5);
    assert_eq!(minimal.roaming_radius.value(), 0.0);
    assert!(!minimal.calibration.enabled);
    assert!(minimal.advanced_calibration.is_none());
    assert_eq!(minimal.source_uri, None);
    assert_eq!(minimal.background_scenario, None);
    assert!(minimal.capture_properties.is_empty());

    let legacy = ReferenceCamera::from_xml(
        r#"<camera id="C1" autoVisible="true" beforeCaptureLightOn="false"
            afterCaptureLightOff="true" shownInMultiCameraView="false"
            axisXId="AX" axisYId="AY" axisZId="AZ" axisRotationId="AR"
            settleMethod="Mean" settleTimeMs="10" settleTimeoutMs="20"
            settleThreshold="0.5" settleDebounce="4" settleFullColor="true"
            settleGaussianBlur="3" settleGradients="true" settleMaskCircle="0.2"
            settleContrastEnhance="0.1" settleDiagnostics="true"
            captureTryCount="9" captureTryTimeoutMs="99" focusSensingMethod="AutoFocus"
            flipX="true" flipY="true" offsetX="1" offsetY="2" cropWidth="3"
            cropHeight="4" scaleWidth="5" scaleHeight="6" deinterlace="true"
            redBalance="1.5" greenBalance="1.4" blueBalance="1.3"
            redGamma="2.0" greenGamma="2.1" blueGamma="2.2"
            whiteBalanceLeadFractile="0.7" whiteBalanceClipFractile="0.9"
            whiteBalanceGammaFractile="0.4" lightActuatorId="LA"
            allowMachineActuators="true" autoViewPlaneZ="true"
            enableUnitsPerPixel3D="true" suspendPreviewInTasks="true">
          <unitsPerPixel units="Inches" x="0.1" y="0.2" z="0" rotation="0"/>
          <headOffsets units="Millimeters" x="7" y="8" z="9" rotation="10"/>
          <safeZ units="Millimeters" value="11"/>
          <defaultZ units="Millimeters" value="12"/>
          <cameraPrimaryZ units="Millimeters" value="13"/>
          <cameraSecondaryZ units="Millimeters" value="14"/>
          <unitsPerPixelSecondary units="Millimeters" x="0.3" y="0.4" z="0" rotation="0"/>
          <visionProvider class="Legacy.Provider"/>
        </camera>"#,
    )
    .unwrap();
    assert!(legacy.auto_visible);
    assert!(!legacy.before_capture_light_on);
    assert!(legacy.after_capture_light_off);
    assert!(!legacy.shown_in_multi_camera_view);
    assert_eq!(legacy.axis_x_id.as_deref(), Some("AX"));
    assert_eq!(legacy.axis_y_id.as_deref(), Some("AY"));
    assert_eq!(legacy.axis_z_id.as_deref(), Some("AZ"));
    assert_eq!(legacy.axis_rotation_id.as_deref(), Some("AR"));
    assert_eq!(legacy.settle_method, Some(CameraSettleMethod::Mean));
    assert_eq!(legacy.settle_time_ms, 10);
    assert_eq!(legacy.settle_timeout_ms, 20);
    assert_eq!(legacy.settle_threshold, 0.5);
    assert_eq!(legacy.settle_debounce, 4);
    assert!(legacy.settle_full_color);
    assert_eq!(legacy.settle_gaussian_blur, 3);
    assert!(legacy.settle_gradients);
    assert_eq!(legacy.settle_mask_circle, 0.2);
    assert_eq!(legacy.settle_contrast_enhance, 0.1);
    assert!(legacy.settle_diagnostics);
    assert_eq!(legacy.capture_try_count, 9);
    assert_eq!(legacy.capture_try_timeout_ms, 99);
    assert_eq!(legacy.focus_sensing_method, FocusSensingMethod::AutoFocus);
    assert!(legacy.flip_x && legacy.flip_y);
    assert_eq!((legacy.offset_x, legacy.offset_y), (1, 2));
    assert_eq!((legacy.crop_width, legacy.crop_height), (3, 4));
    assert_eq!((legacy.scale_width, legacy.scale_height), (5, 6));
    assert!(legacy.deinterlace);
    assert_eq!(legacy.red_balance, 1.5);
    assert_eq!(legacy.green_balance, 1.4);
    assert_eq!(legacy.blue_balance, 1.3);
    assert_eq!(legacy.red_gamma, 2.0);
    assert_eq!(legacy.green_gamma, 2.1);
    assert_eq!(legacy.blue_gamma, 2.2);
    assert_eq!(legacy.white_balance_lead_fractile, 0.7);
    assert_eq!(legacy.white_balance_clip_fractile, 0.9);
    assert_eq!(legacy.white_balance_gamma_fractile, 0.4);
    assert_eq!(legacy.light_actuator_id.as_deref(), Some("LA"));
    assert!(legacy.allow_machine_actuators);
    assert!(legacy.auto_view_plane_z);
    assert!(legacy.enable_units_per_pixel_3d);
    assert!(legacy.suspend_preview_in_tasks);
    assert_eq!(legacy.units_per_pixel.x(), 0.1);
    assert_eq!(legacy.units_per_pixel.units(), Some(LengthUnit::Inches));
    assert_eq!(legacy.head_offsets.y(), 8.0);
    assert_eq!(legacy.safe_z.unwrap().value(), 11.0);
    assert_eq!(legacy.default_z.unwrap().value(), 12.0);
    assert_eq!(legacy.camera_primary_z.unwrap().value(), 13.0);
    assert_eq!(legacy.camera_secondary_z.unwrap().value(), 14.0);
    assert_eq!(legacy.units_per_pixel_secondary.unwrap().y(), 0.4);
    assert_eq!(
        legacy.vision_provider_class.as_deref(),
        Some("Legacy.Provider")
    );
}

#[test]
fn image_and_simulated_up_defaults_follow_java_constructors() {
    let image = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.ImageCamera" id="IMG"/>"#,
    )
    .unwrap();
    assert_eq!(image.looking, CameraLooking::Down);
    assert_eq!(image.width, Some(640));
    assert_eq!(image.height, Some(480));
    assert_eq!(image.units_per_pixel.x(), 0.04233);
    assert_eq!(image.units_per_pixel.y(), 0.04233);
    assert_eq!(
        image.source_uri.as_deref(),
        Some("classpath://samples/pnp-test/pnp-test.png")
    );
    assert_eq!(
        image.focal_length,
        Some(Length::new(6.0, LengthUnit::Millimeters))
    );
    assert_eq!(
        image.sensor_diagonal,
        Some(Length::new(4.4, LengthUnit::Millimeters))
    );

    let simulated = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.SimulatedUpCamera" id="SIM"/>"#,
    )
    .unwrap();
    assert_eq!(simulated.looking, CameraLooking::Up);
    assert_eq!(simulated.width, Some(640));
    assert_eq!(simulated.height, Some(480));
    assert_eq!(simulated.units_per_pixel.x(), 0.0234375);
    assert_eq!(simulated.units_per_pixel.y(), 0.0234375);
    assert_eq!(simulated.source_uri, None);
    assert_eq!(
        simulated.background_scenario,
        Some(CameraBackgroundScenario::Dark)
    );
    assert_eq!(simulated.focal_length.unwrap().value(), 6.0);
    assert_eq!(simulated.sensor_diagonal.unwrap().value(), 4.4);
}

#[test]
fn loads_cameras_from_machine_and_multiple_heads() {
    let directory = tempfile::tempdir().unwrap();
    let machine = minimal_machine(
        r#"<camera id="C0" name="Machine"/>"#,
        r#"<head id="H1" name="H1"><cameras><camera id="C1" name="Head One" looking="Up"/></cameras></head>
           <head id="H2" name="H2"><cameras><camera id="C2" name="Head Two"/></cameras></head>"#,
    );
    write_minimal(directory.path(), &machine);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.reference_cameras().len(), 3);
    assert_eq!(configuration.reference_camera("C0").unwrap().head_id, None);
    assert_eq!(
        configuration
            .reference_camera("C1")
            .unwrap()
            .head_id
            .as_deref(),
        Some("H1")
    );
    assert_eq!(
        configuration
            .reference_camera("C2")
            .unwrap()
            .head_id
            .as_deref(),
        Some("H2")
    );
    let machine = MachineConfiguration::load(directory.path()).unwrap();
    assert_eq!(
        machine.reference_camera("C1").unwrap().looking,
        CameraLooking::Up
    );
    assert!(machine.reference_camera("unknown").is_none());
}

#[test]
fn loads_advanced_calibration_fixture_through_configuration() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/advanced-camera.xml");
    let source = fs::read_to_string(fixture).unwrap();
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &source);
    let configuration = Configuration::load(directory.path()).unwrap();
    let top = configuration.reference_camera("ADV_TOP").unwrap();
    assert_eq!(top.looking, CameraLooking::Down);
    assert_eq!(top.default_z.unwrap().value(), 5.6);
    let advanced = top.advanced_calibration.as_ref().unwrap();
    assert!(advanced.enabled);
    assert!(advanced.overriding_old_transforms_and_distortion_correction_settings);
    assert!(advanced.valid);
    assert_eq!(advanced.raw_cropped_image_width, Some(3840));
    assert_eq!(advanced.raw_cropped_image_height, Some(2160));
    assert_eq!(advanced.camera_matrix.len(), 9);
    assert_eq!(advanced.distortion_coefficients.len(), 5);
    assert_eq!(advanced.rectification_matrix.len(), 9);
    assert_eq!(advanced.alpha_percent, 0);
    let offsets = top.calibrated_head_offsets();
    assert!((offsets.x() - 0.20619568506610086).abs() < 1e-12);
    assert!((offsets.y() + 0.788088272974758).abs() < 1e-12);
    assert_eq!(offsets.z(), 0.0);

    let bottom = configuration.reference_camera("ADV_BOTTOM").unwrap();
    assert_eq!(bottom.looking, CameraLooking::Up);
    assert_eq!(bottom.head_offsets.x(), 167.59434992048654);
    assert_eq!(
        bottom
            .advanced_calibration
            .as_ref()
            .unwrap()
            .distortion_coefficients
            .len(),
        5
    );
    assert!((bottom.calibrated_head_offsets().x() - 167.61969593673106).abs() < 1e-9);
    assert!((bottom.calibrated_head_offsets().y() - 106.40042350782377).abs() < 1e-9);
    assert!((bottom.calibrated_head_offsets().z() - 4.826666666666666).abs() < 1e-12);
}

#[test]
fn rejects_invalid_camera_configuration() {
    let cases = [
        (r#"<camera/>"#, "requires id"),
        (r#"<camera id="  "/>"#, "requires id"),
        (
            r#"<camera id="C1" looking="Sideways"/>"#,
            "invalid camera looking",
        ),
        (
            r#"<camera id="C1" settle-method="Teleport"/>"#,
            "invalid settle-method",
        ),
        (
            r#"<camera id="C1" focus-sensing-method="Telepathy"/>"#,
            "invalid focus-sensing-method",
        ),
        (
            r#"<camera id="C1" background-scenario="Rainbow"/>"#,
            "invalid background-scenario",
        ),
        (r#"<camera id="C1" rotation="NaN"/>"#, "non-finite rotation"),
        (r#"<camera id="C1" width="-1"/>"#, "invalid width"),
        (r#"<camera id="C1" height="tall"/>"#, "invalid height"),
        (r#"<camera id="C1" fps="0"/>"#, "fps must be positive"),
        (r#"<camera id="C1" flip-x="maybe"/>"#, "invalid flip-x"),
        (
            r#"<camera id="C1" crop-width="-2"/>"#,
            "crop-width must not be negative",
        ),
        (
            r#"<camera id="C1" capture-try-count="-1"/>"#,
            "capture-try-count must not be negative",
        ),
        (
            r#"<camera id="C1"><units-per-pixel units="Parsecs" x="1"/></camera>"#,
            "invalid units",
        ),
        (
            r#"<camera id="C1"><units-per-pixel units="Millimeters" x="NaN"/></camera>"#,
            "non-finite x",
        ),
        (
            r#"<camera id="C1"><calibration><camera-matrix length="3">1,2,3</camera-matrix></calibration></camera>"#,
            "requires 9 values",
        ),
        (
            r#"<camera id="C1"><calibration><distortion-coefficients length="2">1,2</distortion-coefficients></calibration></camera>"#,
            "require 5 values",
        ),
        (
            r#"<camera id="C1"><advanced-calibration><rectification-matrix length="2">1,2</rectification-matrix></advanced-calibration></camera>"#,
            "requires 9 values",
        ),
        (
            r#"<camera id="C1"><red-color-map length="3">1, 2</red-color-map></camera>"#,
            "does not match",
        ),
        (
            r#"<camera id="C1"><red-color-map>1, nope</red-color-map></camera>"#,
            "invalid float array value",
        ),
        (
            r#"<camera id="C1"><exposure/></camera>"#,
            "has no saved values",
        ),
    ];
    for (source, message) in cases {
        let error = ReferenceCamera::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?}, got {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_camera_ids_across_machine_and_heads() {
    let directory = tempfile::tempdir().unwrap();
    let machine = minimal_machine(
        r#"<camera id="C1"/>"#,
        r#"<head id="H1"><cameras><camera id="C1"/></cameras></head>"#,
    );
    write_minimal(directory.path(), &machine);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate camera ID"));
    assert!(format!("{error:#}").contains("C1"));

    let directory = tempfile::tempdir().unwrap();
    let machine = minimal_machine(
        "",
        r#"<head id="H1"><cameras><camera id="C1"/></cameras></head>
           <head id="H2"><cameras><camera id="C1"/></cameras></head>"#,
    );
    write_minimal(directory.path(), &machine);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate camera ID"));
    assert!(format!("{error:#}").contains("C1"));

    let directory = tempfile::tempdir().unwrap();
    figure_invalid_id(directory.path());
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("requires id"));
    assert!(format!("{error:#}").contains("machine.xml"));
}

fn figure_invalid_id(directory: &Path) {
    write_minimal(
        directory,
        &minimal_machine(
            "",
            r#"<head id="H1"><cameras><camera name="No ID"/></cameras></head>"#,
        ),
    );
}

#[test]
fn mjpg_capture_camera_defaults_and_attributes_follow_java() {
    let defaults = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.MjpgCaptureCamera" id="M0"/>"#,
    )
    .unwrap();
    assert_eq!(defaults.looking, CameraLooking::Down);
    assert_eq!(defaults.units_per_pixel.x(), 0.04233);
    assert_eq!(defaults.units_per_pixel.y(), 0.04233);
    assert_eq!(defaults.mjpg_url, None);
    assert_eq!(defaults.mjpg_timeout_ms, 3000);

    let saved = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.MjpgCaptureCamera" id="M1"
            mjpgURL="http://192.168.1.66:5802/stream" timeout="2500"/>"#,
    )
    .unwrap();
    assert_eq!(
        saved.mjpg_url.as_deref(),
        Some("http://192.168.1.66:5802/stream")
    );
    assert_eq!(saved.mjpg_timeout_ms, 2500);

    let hyphenated = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.MjpgCaptureCamera" id="M2"
            mjpg-url="http://cam.local/video" timeout="0"/>"#,
    )
    .unwrap();
    assert_eq!(
        hyphenated.mjpg_url.as_deref(),
        Some("http://cam.local/video")
    );
    assert_eq!(hyphenated.mjpg_timeout_ms, 0);

    let error = ReferenceCamera::from_xml(
        r#"<camera class="org.openpnp.machine.reference.camera.MjpgCaptureCamera" id="M3"
            timeout="-5"/>"#,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("timeout"), "{error:#}");

    // Other camera classes keep their existing defaults and ignore MJPEG fields.
    let plain = ReferenceCamera::from_xml(r#"<camera id="P"/>"#).unwrap();
    assert_eq!(plain.mjpg_url, None);
    assert_eq!(plain.mjpg_timeout_ms, 3000);
    assert_eq!(plain.units_per_pixel.x(), 0.0);
}
