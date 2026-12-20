use std::{fs, path::Path};

use openpnp::configuration::Configuration;
use openpnp::machine::MachineConfiguration;
use openpnp::model::{
    AxisKind, AxisType, BacklashCompensationMethod, Identifiable, Length, LengthUnit, Named,
    ReferenceAxis,
};

fn write_minimal(directory: &Path, machine: &str) {
    fs::write(directory.join("machine.xml"), machine).unwrap();
    fs::write(directory.join("parts.xml"), "<openpnp-parts/>").unwrap();
    fs::write(directory.join("packages.xml"), "<openpnp-packages/>").unwrap();
}

fn minimal_machine(axes: &str) -> String {
    format!(
        r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                {axes}
            </machine>
        </openpnp-machine>"#
    )
}

#[test]
fn loads_sample_machine_axes_through_configuration() {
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
    assert_eq!(configuration.reference_axes().len(), 7);

    let x = configuration.reference_axis("AXS160eec8a16c57c98").unwrap();
    assert_eq!(x.name(), "X-non-square");
    assert_eq!(x.kind, AxisKind::Controller);
    assert_eq!(x.axis_type, Some(AxisType::X));
    assert_eq!(x.driver_id.as_deref(), Some("DRV165852d288e966d4"));
    assert_eq!(x.letter.as_deref(), Some("X"));
    assert_eq!(x.home_coordinate, Length::new(1.0, LengthUnit::Millimeters));
    assert_eq!(
        x.soft_limit_low,
        Length::new(-2.02, LengthUnit::Millimeters)
    );
    assert_eq!(
        x.soft_limit_high,
        Length::new(300.0, LengthUnit::Millimeters)
    );
    assert!(x.soft_limit_low_enabled);
    assert!(x.soft_limit_high_enabled);
    assert!(!x.safe_zone_low_enabled);
    assert!(!x.safe_zone_high_enabled);
    assert_eq!(
        x.feedrate_per_second,
        Length::new(2000.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        x.acceleration_per_second_2,
        Length::new(8000.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        x.jerk_per_second_3,
        Length::new(100000.0, LengthUnit::Millimeters)
    );
    assert_eq!(x.resolution, 0.0001);
    assert_eq!(
        x.backlash_compensation_method,
        BacklashCompensationMethod::None
    );
    assert_eq!(x.backlash_speed_factor, 0.1);
    assert!(x.limit_rotation);
    assert!(x.wrap_around_rotation);
    assert!(!x.invert_linear_rotational);

    let transform = configuration.reference_axis("AXS160eec8e1016a79c").unwrap();
    assert_eq!(transform.kind, AxisKind::LinearTransform);
    assert_eq!(transform.axis_type, Some(AxisType::X));
    assert_eq!(transform.factor_x, 1.0);
    assert_eq!(transform.factor_y, 0.02);
    assert_eq!(transform.factor_z, 0.0);
    assert_eq!(transform.factor_rotation, 0.0);
    assert!(transform.compensation);
    assert_eq!(
        transform.input_axis_x_id.as_deref(),
        Some("AXS160eec8a16c57c98")
    );
    assert_eq!(
        transform.input_axis_y_id.as_deref(),
        Some("AXS160eec8a16d00578")
    );
    assert_eq!(
        transform.primary_input_axis_id(),
        Some("AXS160eec8a16c57c98")
    );
    assert_eq!(
        transform.linear_transform_coefficients().unwrap(),
        [1.0, 0.02, 0.0, 0.0, 0.0]
    );

    let virtual_axis = configuration.reference_axis("AXS1610cec555448300").unwrap();
    assert_eq!(virtual_axis.kind, AxisKind::Virtual);
    assert_eq!(virtual_axis.axis_type, Some(AxisType::Z));
    assert_eq!(
        virtual_axis.home_coordinate,
        Length::new(0.0, LengthUnit::Millimeters)
    );
    assert!(configuration.reference_axis("missing").is_none());
}

#[test]
fn parses_full_controller_axis_with_units_and_backlash_settings() {
    let axis = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis"
            id="AX9" name="Lift" type="Z" driver-id="DRV1" letter="U"
            version="2.0" backlash-compensation-method="DirectionalSneakUp"
            backlash-speed-factor="0.4" limit-rotation="true"
            wrap-around-rotation="true" invert-linear-rotational="true"
            soft-limit-low-enabled="true" soft-limit-high-enabled="true"
            safe-zone-low-enabled="true" safe-zone-high-enabled="true">
          <home-coordinate value="0.5" units="Inches"/>
          <acceptable-tolerance value="1" units="Millimeters"/>
          <backlash-offset value="0.25" units="Millimeters"/>
          <sneak-up-offset value="0.1" units="Millimeters"/>
          <soft-limit-low value="-5" units="Millimeters"/>
          <soft-limit-high value="100" units="Millimeters"/>
          <safe-zone-low value="-1" units="Millimeters"/>
          <safe-zone-high value="90" units="Millimeters"/>
          <feedrate-per-second value="10" units="Centimeters"/>
          <acceleration-per-second-2 value="20" units="Centimeters"/>
          <jerk-per-second-3 value="30" units="Centimeters"/>
          <resolution>0.005</resolution>
          <pre-move-command><![CDATA[G4 P10]]></pre-move-command>
          <future-element keep="true"/>
        </axis>"#,
    )
    .unwrap();
    assert_eq!(axis.id(), "AX9");
    assert_eq!(axis.name(), "Lift");
    assert_eq!(
        axis.class_name.as_deref(),
        Some("org.openpnp.machine.reference.axis.ReferenceControllerAxis")
    );
    assert_eq!(axis.kind, AxisKind::Controller);
    assert!(axis.is_controller_axis());
    assert!(!axis.is_linear_transform_axis());
    assert_eq!(axis.short_class_name(), Some("ReferenceControllerAxis"));
    assert_eq!(axis.axis_type, Some(AxisType::Z));
    assert_eq!(axis.effective_letter(), "U");
    assert_eq!(axis.driver_id.as_deref(), Some("DRV1"));
    assert_eq!(axis.home_coordinate.value(), 0.5);
    assert_eq!(axis.home_coordinate.units(), Some(LengthUnit::Inches));
    assert_eq!(
        axis.backlash_compensation_method,
        BacklashCompensationMethod::DirectionalSneakUp
    );
    assert!(axis.backlash_compensation_method.is_directional_method());
    assert!(
        axis.backlash_compensation_method
            .is_speed_controlled_method()
    );
    assert!(
        !axis
            .backlash_compensation_method
            .is_one_sided_positioning_method()
    );
    assert_eq!(axis.backlash_speed_factor, 0.4);
    assert_eq!(
        axis.acceptable_tolerance,
        Length::new(1.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        axis.backlash_offset,
        Length::new(0.25, LengthUnit::Millimeters)
    );
    assert_eq!(
        axis.sneak_up_offset,
        Length::new(0.1, LengthUnit::Millimeters)
    );
    assert!(axis.limit_rotation);
    assert!(axis.wrap_around_rotation);
    assert!(axis.invert_linear_rotational);
    assert_eq!(axis.pre_move_command.as_deref(), Some("G4 P10"));
    assert_eq!(axis.soft_limit_low.value(), -5.0);
    assert_eq!(axis.soft_limit_high.value(), 100.0);
    assert!(axis.soft_limit_low_enabled && axis.soft_limit_high_enabled);
    assert_eq!(axis.safe_zone_low.value(), -1.0);
    assert_eq!(axis.safe_zone_high.value(), 90.0);
    assert!(axis.safe_zone_low_enabled && axis.safe_zone_high_enabled);
    assert_eq!(axis.feedrate_per_second.value(), 10.0);
    assert_eq!(
        axis.feedrate_per_second.units(),
        Some(LengthUnit::Centimeters)
    );
    assert_eq!(axis.acceleration_per_second_2.value(), 20.0);
    assert_eq!(axis.jerk_per_second_3.value(), 30.0);
    assert_eq!(axis.resolution, 0.005);
    assert_eq!(axis.version, 2.0);

    let mut renamed = axis.clone();
    renamed.set_name("New Lift".to_owned());
    assert_eq!(renamed.name(), "New Lift");
}

#[test]
fn applies_defaults_and_java_commit_migration() {
    let defaults = ReferenceAxis::from_xml(r#"<axis id="A0"/>"#).unwrap();
    assert_eq!(defaults.kind, AxisKind::Other);
    assert_eq!(defaults.axis_type, None);
    assert_eq!(defaults.effective_letter(), "");
    assert_eq!(
        defaults.home_coordinate,
        Length::new(0.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        defaults.backlash_compensation_method,
        BacklashCompensationMethod::None
    );
    assert_eq!(
        defaults.acceptable_tolerance,
        Length::new(0.025, LengthUnit::Millimeters)
    );
    assert_eq!(
        defaults.backlash_offset,
        Length::new(0.0, LengthUnit::Millimeters)
    );
    assert_eq!(defaults.backlash_speed_factor, 0.25);
    assert!(!defaults.limit_rotation);
    assert!(!defaults.wrap_around_rotation);
    assert!(!defaults.invert_linear_rotational);
    assert_eq!(defaults.pre_move_command, None);
    assert_eq!(
        defaults.feedrate_per_second,
        Length::new(250.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        defaults.acceleration_per_second_2,
        Length::new(500.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        defaults.jerk_per_second_3,
        Length::new(2000.0, LengthUnit::Millimeters)
    );
    assert_eq!(defaults.resolution, 0.0001);
    assert_eq!(defaults.factor_x, 0.0);
    assert!(!defaults.compensation);
    assert_eq!(
        defaults.map_input_1,
        Length::new(1.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        defaults.cam_radius,
        Length::new(24.0, LengthUnit::Millimeters)
    );
    assert_eq!(defaults.cam_arms_angle, 180.0);

    let legacy = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis"
            id="R1" type="Rotation" softLimitLowEnabled="true"
            softLimitHighEnabled="true" backlashCompensationMethod="OneSidedPositioning">
          <softLimitLow value="-30" units="Millimeters"/>
          <softLimitHigh value="30" units="Millimeters"/>
          <resolution>-1</resolution>
        </axis>"#,
    )
    .unwrap();
    assert_eq!(legacy.version, 2.0);
    assert!(!legacy.soft_limit_low_enabled);
    assert!(!legacy.soft_limit_high_enabled);
    assert_eq!(
        legacy.soft_limit_low,
        Length::new(-180.0, LengthUnit::Millimeters)
    );
    assert_eq!(
        legacy.soft_limit_high,
        Length::new(180.0, LengthUnit::Millimeters)
    );
    assert_eq!(legacy.resolution, 0.0001);
    assert_eq!(
        legacy.backlash_compensation_method,
        BacklashCompensationMethod::OneSidedPositioning
    );
}

#[test]
fn parses_transform_mapped_and_cam_axis_variants() {
    let transform = ReferenceAxis::from_xml(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceLinearTransformAxis"
            id="T1" name="Tilt" type="Rotation"
            inputAxisRotationId="R0" input-axis-Y-id="Y0"
            factor_x="1.0" factorY="0.5"
            compensation="true">
          <offset value="2" units="Inches"/>
        </axis>"#,
    )
    .unwrap();
    assert_eq!(transform.kind, AxisKind::LinearTransform);
    assert!(transform.is_linear_transform_axis());
    assert!(!transform.is_controller_axis());
    assert_eq!(transform.primary_input_axis_id(), Some("R0"));
    assert_eq!(
        transform.linear_transform_coefficients().unwrap(),
        [0.0, 0.5, 0.0, 0.0, 50.8]
    );

    let missing = ReferenceAxis::from_xml(
        r#"<axis class="ReferenceLinearTransformAxis" id="T2" factor-x="1.0"/>"#,
    )
    .unwrap();
    let error = missing.linear_transform_coefficients().unwrap_err();
    assert!(format!("{error:#}").contains("has X factor but no input axis"));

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
    assert_eq!(mapped.kind, AxisKind::Mapped);
    assert_eq!(mapped.input_axis_id.as_deref(), Some("X0"));
    assert_eq!(mapped.mapped_scale(), -1.0);

    let zero_width = ReferenceAxis::from_xml(
        r#"<axis class="ReferenceMappedAxis" id="M2">
          <map-input-0 value="1" units="Millimeters"/>
          <map-input-1 value="1" units="Millimeters"/>
        </axis>"#,
    )
    .unwrap();
    assert_eq!(zero_width.mapped_scale(), 1.0);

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
    assert_eq!(cam.kind, AxisKind::CamCounterClockwise);
    assert!(cam.is_controller_axis());
    assert_eq!(cam.cam_radius.value(), 30.0);
    assert_eq!(cam.cam_arms_angle, 90.0);
    assert_eq!(cam.cam_wheel_radius.value(), 2.0);
    assert_eq!(cam.cam_wheel_gap.value(), 0.5);
}

#[test]
fn rejects_malformed_axis_configuration() {
    for (source, message) in [
        (r#"<axis name="No ID"/>"#, "requires id"),
        (r#"<axis id="  "/>"#, "requires id"),
        (r#"<axis id="A" type="Sideways"/>"#, "invalid axis type"),
        (
            r#"<axis id="A" backlash-compensation-method="Magic"/>"#,
            "invalid backlash-compensation-method",
        ),
        (
            r#"<axis id="A" limit-rotation="maybe"/>"#,
            "invalid boolean",
        ),
        (
            r#"<axis id="A"><home-coordinate units="Parsecs" value="1"/></axis>"#,
            "invalid units",
        ),
        (
            r#"<axis id="A"><soft-limit-low value="NaN" units="Millimeters"/></axis>"#,
            "non-finite",
        ),
        (r#"<axis id="A" factor-x="NaN"/>"#, "non-finite"),
        (
            r#"<axis id="A" backlash-speed-factor="-1"/>"#,
            "must not be negative",
        ),
        (r#"<axis id="A" version="-1"/>"#, "must not be negative"),
        (
            r#"<axis id="A"><resolution>NaN</resolution></axis>"#,
            "non-finite",
        ),
        (
            r#"<axis id="A"><cam-arms-angle>NaN</cam-arms-angle></axis>"#,
            "non-finite",
        ),
        (
            r#"<axis id="A"><feedrate-per-second value="1" units="Parsecs"/></axis>"#,
            "invalid units",
        ),
    ] {
        let error = ReferenceAxis::from_xml(source).unwrap_err();
        assert!(
            format!("{error:#}").contains(message),
            "expected {message:?} in {error:#}"
        );
    }
}

#[test]
fn rejects_duplicate_and_missing_axis_ids_in_machine_configuration() {
    let duplicate = minimal_machine(
        r#"<axes>
            <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="A1" type="X"/>
            <axis class="org.openpnp.machine.reference.axis.ReferenceVirtualAxis" id="A1" type="Y"/>
           </axes>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &duplicate);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate axis ID"));

    let missing = minimal_machine(
        r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" type="X"/>"#,
    );
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &missing);
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("requires id"));

    let malformed =
        minimal_machine(r#"<axis class="ReferenceControllerAxis" id="A1" type="Sideways"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &malformed);
    let error = Configuration::load(directory.path()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("axis A1"), "{message}");
    assert!(message.contains("invalid axis type"), "{message}");

    let direct = minimal_machine(r#"<axis class="ReferenceControllerAxis" id="D1" type="Z"/>"#);
    let directory = tempfile::tempdir().unwrap();
    write_minimal(directory.path(), &direct);
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(
        configuration.reference_axis("D1").unwrap().axis_type,
        Some(AxisType::Z)
    );
}
