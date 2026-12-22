//! Formatting and label helpers shared by desktop shell panels.

use openpnp::motion_profile::{MotionPlannerConfig, MotionPlannerKind, PlannerLocation};

use super::*;

/// Configured nozzle tips sorted by tip ID.
pub(super) fn sorted_nozzle_tips(configuration: &Configuration) -> Vec<&NozzleTip> {
    let mut tips: Vec<_> = configuration.nozzle_tips().values().collect();
    tips.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    tips
}

/// Configured reference nozzles sorted by nozzle ID.
pub(super) fn sorted_reference_nozzles(configuration: &Configuration) -> Vec<&ReferenceNozzle> {
    let mut nozzles: Vec<_> = configuration.reference_nozzles().values().collect();
    nozzles.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    nozzles
}

/// Configured reference cameras sorted by camera ID.
pub(super) fn sorted_reference_cameras(configuration: &Configuration) -> Vec<&ReferenceCamera> {
    let mut cameras: Vec<_> = configuration.reference_cameras().values().collect();
    cameras.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    cameras
}

/// Configured reference heads sorted by head ID.
pub(super) fn sorted_reference_heads(configuration: &Configuration) -> Vec<&ReferenceHead> {
    let mut heads: Vec<_> = configuration.reference_heads().values().collect();
    heads.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    heads
}

/// Configured reference actuators sorted by actuator ID.
pub(super) fn sorted_reference_actuators(configuration: &Configuration) -> Vec<&ReferenceActuator> {
    let mut actuators: Vec<_> = configuration.reference_actuators().values().collect();
    actuators.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    actuators
}

/// Configured reference drivers sorted by driver ID.
pub(super) fn sorted_reference_drivers(configuration: &Configuration) -> Vec<&ReferenceDriver> {
    let mut drivers: Vec<_> = configuration.reference_drivers().values().collect();
    drivers.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    drivers
}

/// Configured reference axes sorted by axis ID.
pub(super) fn sorted_reference_axes(configuration: &Configuration) -> Vec<&ReferenceAxis> {
    let mut axes: Vec<_> = configuration.reference_axes().values().collect();
    axes.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    axes
}

pub(super) fn axis_kind_label(kind: AxisKind) -> &'static str {
    match kind {
        AxisKind::Controller => "Controller",
        AxisKind::LinearTransform => "LinearTransform",
        AxisKind::Virtual => "Virtual",
        AxisKind::Mapped => "Mapped",
        AxisKind::CamClockwise => "CamClockwise",
        AxisKind::CamCounterClockwise => "CamCounterClockwise",
        AxisKind::Other => "Other",
    }
}

pub(super) fn format_reference_axis_summary(axis: &ReferenceAxis) -> String {
    format!(
        "{}; type {}; driver {}; letter {}; resolution {}",
        axis_kind_label(axis.kind),
        or_dash(axis.axis_type.map(|kind| kind.as_str())),
        or_dash(axis.driver_id.as_deref()),
        or_dash(axis.letter.as_deref()),
        axis.resolution
    )
}

pub(super) fn format_reference_axis_motion(axis: &ReferenceAxis) -> String {
    format!(
        "home {}; feed {}; acceleration {}; jerk {}; resolution {}; version {}; pre-move {}",
        format_optional_length(Some(axis.home_coordinate)),
        format_optional_length(Some(axis.feedrate_per_second)),
        format_optional_length(Some(axis.acceleration_per_second_2)),
        format_optional_length(Some(axis.jerk_per_second_3)),
        axis.resolution,
        axis.version,
        or_dash(axis.pre_move_command.as_deref())
    )
}

pub(super) fn format_reference_axis_limits(axis: &ReferenceAxis) -> String {
    format!(
        "soft low {} ({}), high {} ({}); safe zone low {} ({}), high {} ({})",
        format_optional_length(Some(axis.soft_limit_low)),
        yes_no(axis.soft_limit_low_enabled),
        format_optional_length(Some(axis.soft_limit_high)),
        yes_no(axis.soft_limit_high_enabled),
        format_optional_length(Some(axis.safe_zone_low)),
        yes_no(axis.safe_zone_low_enabled),
        format_optional_length(Some(axis.safe_zone_high)),
        yes_no(axis.safe_zone_high_enabled)
    )
}

pub(super) fn format_reference_axis_backlash(axis: &ReferenceAxis) -> String {
    format!(
        "method {}; acceptable tolerance {}; backlash offset {}; sneak-up offset {}; speed factor {}; limit rotation {}; wrap around {}; invert linear rotational {}",
        axis.backlash_compensation_method.as_str(),
        format_optional_length(Some(axis.acceptable_tolerance)),
        format_optional_length(Some(axis.backlash_offset)),
        format_optional_length(Some(axis.sneak_up_offset)),
        axis.backlash_speed_factor,
        yes_no(axis.limit_rotation),
        yes_no(axis.wrap_around_rotation),
        yes_no(axis.invert_linear_rotational)
    )
}

pub(super) fn format_reference_axis_transform(axis: &ReferenceAxis) -> String {
    let coefficients = match axis.linear_transform_coefficients() {
        Ok(values) => format!(
            "[{:.6}, {:.6}, {:.6}, {:.6}, {:.6}]",
            values[0], values[1], values[2], values[3], values[4]
        ),
        Err(error) => format!("invalid ({error})"),
    };
    format!(
        "primary input {}; inputs X {} Y {} Z {} rotation {}; factors X {} Y {} Z {} rotation {}; offset {}; compensation {}; mm coefficients {}",
        or_dash(axis.primary_input_axis_id()),
        or_dash(axis.input_axis_x_id.as_deref()),
        or_dash(axis.input_axis_y_id.as_deref()),
        or_dash(axis.input_axis_z_id.as_deref()),
        or_dash(axis.input_axis_rotation_id.as_deref()),
        axis.factor_x,
        axis.factor_y,
        axis.factor_z,
        axis.factor_rotation,
        format_optional_length(Some(axis.offset)),
        yes_no(axis.compensation),
        coefficients
    )
}

pub(super) fn format_reference_axis_mapped_cam(axis: &ReferenceAxis) -> String {
    format!(
        "mapped input {}; map {} -> {}, {} -> {}; scale {:.6}; cam radius {}; arms angle {}; wheel radius {}; wheel gap {}",
        or_dash(axis.input_axis_id.as_deref()),
        format_optional_length(Some(axis.map_input_0)),
        format_optional_length(Some(axis.map_output_0)),
        format_optional_length(Some(axis.map_input_1)),
        format_optional_length(Some(axis.map_output_1)),
        axis.mapped_scale(),
        format_optional_length(Some(axis.cam_radius)),
        axis.cam_arms_angle,
        format_optional_length(Some(axis.cam_wheel_radius)),
        format_optional_length(Some(axis.cam_wheel_gap))
    )
}

pub(super) fn format_reference_driver_summary(driver: &ReferenceDriver) -> String {
    format!(
        "{}; communications {}; {}; max feed {}; {} command(s); {} axis binding(s)",
        or_dash(driver.short_class_name().or(driver.class_name.as_deref())),
        driver.communications.as_str(),
        driver.motion_control_type.as_str(),
        driver.max_feed_rate,
        driver.commands.len(),
        driver.bound_axis_ids.len()
    )
}

pub(super) fn format_reference_driver_communications(driver: &ReferenceDriver) -> String {
    format!(
        "selected {}; serial port {} baud {} data bits {} parity {} stop bits {} flow {} DTR {} RTS {} line ending {}; tcp {}:{} line ending {}; simulated line ending {}",
        driver.communications.as_str(),
        text_or_dash(&driver.serial.port_name),
        driver.serial.baud,
        driver.serial.data_bits.bit_count(),
        driver.serial.parity.as_str(),
        driver.serial.stop_bits.as_str(),
        driver.serial.flow_control.as_str(),
        yes_no(driver.serial.set_dtr),
        yes_no(driver.serial.set_rts),
        driver.serial.line_ending.as_str(),
        text_or_dash(&driver.tcp.ip_address),
        driver.tcp.port,
        driver.tcp.line_ending.as_str(),
        driver.simulated.line_ending.as_str()
    )
}

pub(super) fn format_reference_driver_motion_rates(driver: &ReferenceDriver) -> String {
    format!(
        "motion {}; units {}; max feed {}; backlash X/Y/Z/R {} / {} / {} / {}; non-squareness {}; backlash feed factor {}; timeout {} ms; connect wait {} ms; dollar wait {} ms; infinity timeout {} ms; keep alive {}; sync initial {}; allow unhomed {}; visual homing {}; escaped chars {}; remove comments {}; compress gcode {} (exclude {}); logging {}; pre-move {}; letter variables {}; homing fiducial {}; firmware {}; reported axes {}; configured axes {}; null feed rate {}",
        driver.motion_control_type.as_str(),
        driver.units.short_name(),
        driver.max_feed_rate,
        driver.backlash_offset_x,
        driver.backlash_offset_y,
        driver.backlash_offset_z,
        driver.backlash_offset_r,
        driver.non_squareness_factor,
        driver.backlash_feed_rate_factor,
        driver.timeout_milliseconds,
        driver.connect_wait_time_milliseconds,
        driver.dollar_wait_time_milliseconds,
        driver.infinity_timeout_milliseconds,
        yes_no(driver.connection_keep_alive),
        yes_no(driver.sync_initial_location),
        yes_no(driver.allow_unhomed_motion),
        yes_no(driver.visual_homing_enabled),
        yes_no(driver.backslash_escaped_characters_enabled),
        yes_no(driver.remove_comments),
        yes_no(driver.compress_gcode),
        text_or_dash(&driver.compression_excludes),
        yes_no(driver.logging_gcode),
        yes_no(driver.supporting_pre_move),
        yes_no(driver.using_letter_variables),
        format_model_location(driver.homing_fiducial_location),
        or_dash(driver.detected_firmware.as_deref()),
        or_dash(driver.reported_axes.as_deref()),
        or_dash(driver.configured_axes.as_deref()),
        driver
            .null_driver_feed_rate_mm_per_minute
            .map(|rate| rate.to_string())
            .unwrap_or_else(|| "-".to_owned())
    )
}

pub(super) fn format_reference_driver_async(driver: &ReferenceDriver) -> String {
    format!(
        "async {}; polling {} ms; queue timeout {} ms; max queued {}; confirmation flow control {}; reported location confirmation {}; interpolation max/jerk/time/min {} / {} / {} / {}; junction deviation {}",
        yes_no(driver.is_async_gcode_driver()),
        driver.writer_polling_interval,
        driver.writer_queue_timeout,
        driver.max_commands_queued,
        yes_no(driver.confirmation_flow_control),
        yes_no(driver.reported_location_confirmation),
        driver.interpolation_max_steps,
        driver.interpolation_jerk_steps,
        driver.interpolation_time_step,
        driver.interpolation_min_step,
        driver.junction_deviation
    )
}

pub(super) fn format_reference_driver_commands(driver: &ReferenceDriver) -> String {
    if driver.commands.is_empty() {
        return "none".to_owned();
    }
    let commands: Vec<String> = driver
        .commands
        .iter()
        .map(|command| match command.head_mountable_id.as_deref() {
            Some(mount) if !mount.is_empty() => {
                format!("{} [{mount}]", command.command_type.as_str())
            }
            _ => command.command_type.as_str().to_owned(),
        })
        .collect();
    format!("{} command(s): {}", commands.len(), commands.join(", "))
}

pub(super) fn format_reference_driver_axes(driver: &ReferenceDriver) -> String {
    if driver.bound_axis_ids.is_empty() {
        "-".to_owned()
    } else {
        driver.bound_axis_ids.join(", ")
    }
}

pub(super) fn nozzle_rotation_mode_label(mode: NozzleRotationMode) -> &'static str {
    match mode {
        NozzleRotationMode::AbsolutePartAngle => "AbsolutePartAngle",
        NozzleRotationMode::PlacementAngle => "PlacementAngle",
        NozzleRotationMode::MinimalRotation => "MinimalRotation",
        NozzleRotationMode::LimitedArticulation => "LimitedArticulation",
    }
}

pub(super) fn camera_looking_label(looking: CameraLooking) -> &'static str {
    match looking {
        CameraLooking::Down => "Down",
        CameraLooking::Up => "Up",
    }
}

pub(super) fn camera_settle_method_label(method: Option<CameraSettleMethod>) -> &'static str {
    match method {
        Some(method) => method.as_str(),
        None => "-",
    }
}

pub(super) fn focus_sensing_method_label(method: FocusSensingMethod) -> &'static str {
    match method {
        FocusSensingMethod::None => "None",
        FocusSensingMethod::AutoFocus => "AutoFocus",
    }
}

pub(super) fn format_optional_u32(value: Option<u32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned())
}

pub(super) fn format_optional_i32(value: Option<i32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned())
}

pub(super) fn format_optional_model_location(location: Option<Location>) -> String {
    location
        .map(format_model_location)
        .unwrap_or_else(|| "-".to_owned())
}

pub(super) fn text_or_dash(value: &str) -> &str {
    if value.is_empty() { "-" } else { value }
}

pub(super) fn format_reference_head_summary(head: &ReferenceHead) -> String {
    format!(
        "{}; pump {} ({} ms); park {}; {} nozzle(s), {} camera(s), {} actuator(s)",
        head.visual_homing_method.as_str(),
        head.vacuum_pump_control.as_str(),
        head.pump_on_wait_milliseconds,
        format_model_location(head.park_location),
        head.nozzle_ids.len(),
        head.camera_ids.len(),
        head.actuator_ids.len()
    )
}

pub(super) fn format_reference_head_homing(head: &ReferenceHead) -> String {
    format!(
        "visual homing {}; pump control {}; pump wait {} ms; z probe actuator {}; pump actuator {}; homing fiducial {}",
        head.visual_homing_method.as_str(),
        head.vacuum_pump_control.as_str(),
        head.pump_on_wait_milliseconds,
        or_dash(head.z_probe_actuator_name.as_deref()),
        or_dash(head.pump_actuator_name.as_deref()),
        format_model_location(head.homing_fiducial_location)
    )
}

pub(super) fn format_reference_head_limits(head: &ReferenceHead) -> String {
    format!(
        "soft limits {}; min {}; max {}; park {}",
        yes_no(head.soft_limits_enabled),
        format_optional_model_location(head.min_location),
        format_optional_model_location(head.max_location),
        format_model_location(head.park_location)
    )
}

pub(super) fn format_reference_head_fiducials(head: &ReferenceHead) -> String {
    format!(
        "homing {}; calibration primary {} (diameter {}); secondary {} (diameter {}); test object diameter {}",
        format_model_location(head.homing_fiducial_location),
        format_model_location(head.calibration_primary_fiducial_location),
        format_optional_length(head.calibration_primary_fiducial_diameter),
        format_model_location(head.calibration_secondary_fiducial_location),
        format_optional_length(head.calibration_secondary_fiducial_diameter),
        format_optional_length(head.calibration_test_object_diameter)
    )
}

pub(super) fn format_reference_head_children(head: &ReferenceHead) -> String {
    let list = |values: &[String]| {
        if values.is_empty() {
            "-".to_owned()
        } else {
            values.join(", ")
        }
    };
    format!(
        "nozzle solution {} (multiplier {}); nozzles [{}]; cameras [{}]; actuators [{}]",
        or_dash(head.nozzle_solution.map(|solution| solution.as_str())),
        head.nozzle_solutions_multiplier,
        list(&head.nozzle_ids),
        list(&head.camera_ids),
        list(&head.actuator_ids)
    )
}

pub(super) fn format_reference_actuator_summary(actuator: &ReferenceActuator) -> String {
    format!(
        "head {}; driver {} index {}; type {}; {} profile(s)",
        or_dash(actuator.head_id.as_deref()),
        or_dash(actuator.driver_id.as_deref()),
        actuator.index,
        actuator.value_type.as_str(),
        actuator
            .actuator_profiles
            .as_ref()
            .map_or(0, |profiles| profiles.profiles.len())
    )
}

pub(super) fn format_reference_actuator_values(actuator: &ReferenceActuator) -> String {
    format!(
        "driver {}; index {}; version {}; type {} (confirmed {}); on double {} string {}; off double {} string {}",
        or_dash(actuator.driver_id.as_deref()),
        actuator.index,
        actuator.version,
        actuator.value_type.as_str(),
        yes_no(actuator.value_type_confirmed),
        actuator.default_on_double,
        text_or_dash(&actuator.default_on_string),
        actuator.default_off_double,
        text_or_dash(&actuator.default_off_string)
    )
}

pub(super) fn format_reference_actuator_coordination(actuator: &ReferenceActuator) -> String {
    format!(
        "before actuate {} (legacy bool {}); after actuate {} (legacy bool {}); before read {} (legacy bool {})",
        actuator.coordinated_before_actuate_enum.as_str(),
        yes_no(actuator.coordinated_before_actuate),
        actuator.coordinated_after_actuate_enum.as_str(),
        yes_no(actuator.coordinated_after_actuate),
        actuator.coordinated_before_read_enum.as_str(),
        yes_no(actuator.coordinated_before_read)
    )
}

pub(super) fn format_reference_actuator_interlock(actuator: &ReferenceActuator) -> String {
    let Some(monitor) = &actuator.interlock_monitor else {
        return format!(
            "interlock actuator {}; monitor none",
            yes_no(actuator.interlock_actuator)
        );
    };
    format!(
        "interlock actuator {}; monitor type {}; axes {} {} {} {}; confirmation {}..{} (pattern {}, regex {}); conditional {} is {}; conditional speed {}..{}",
        yes_no(actuator.interlock_actuator),
        monitor
            .interlock_type
            .map(|kind| kind.as_str())
            .unwrap_or("-"),
        or_dash(monitor.interlock_axis1_id.as_deref()),
        or_dash(monitor.interlock_axis2_id.as_deref()),
        or_dash(monitor.interlock_axis3_id.as_deref()),
        or_dash(monitor.interlock_axis4_id.as_deref()),
        monitor.confirmation_good_min,
        monitor.confirmation_good_max,
        or_dash(monitor.confirmation_pattern.as_deref()),
        yes_no(monitor.confirmation_by_regex),
        or_dash(monitor.conditional_actuator_id.as_deref()),
        monitor.conditional_actuator_state.as_str(),
        monitor.conditional_speed_min,
        monitor.conditional_speed_max
    )
}

pub(super) fn format_reference_actuator_states(actuator: &ReferenceActuator) -> String {
    format!(
        "enabled {}; homed {}; disabled {}",
        actuator.enabled_actuation.as_str(),
        actuator.homed_actuation.as_str(),
        actuator.disabled_actuation.as_str()
    )
}

pub(super) fn format_reference_actuator_axes(actuator: &ReferenceActuator) -> String {
    format!(
        "X {}; Y {}; Z {}; rotation {}; head offsets {}; safe Z {}",
        or_dash(actuator.axis_x_id.as_deref()),
        or_dash(actuator.axis_y_id.as_deref()),
        or_dash(actuator.axis_z_id.as_deref()),
        or_dash(actuator.axis_rotation_id.as_deref()),
        format_model_location(actuator.head_offsets),
        format_optional_length(actuator.safe_z)
    )
}

pub(super) fn format_reference_actuator_profiles(actuator: &ReferenceActuator) -> String {
    let Some(linked) = &actuator.actuator_profiles else {
        return "none".to_owned();
    };
    let linked_ids: Vec<String> = (1..=6)
        .map(|number| or_dash(linked.actuator_id(number)).to_owned())
        .collect();
    let profiles: Vec<String> = linked
        .profiles
        .iter()
        .map(|profile| {
            let values = (1..=6)
                .filter(|number| profile.value(*number).is_some())
                .count();
            format!(
                "{} (default on {}, off {}, {} value(s))",
                profile.name,
                yes_no(profile.default_on),
                yes_no(profile.default_off),
                values
            )
        })
        .collect();
    format!(
        "linked actuators [{}]; profiles {}",
        linked_ids.join(", "),
        if profiles.is_empty() {
            "none".to_owned()
        } else {
            profiles.join(", ")
        }
    )
}

pub(super) fn format_reference_nozzle_summary(nozzle: &ReferenceNozzle) -> String {
    format!(
        "{}; pick/place dwell {} / {} ms; changer {}; loaded tip {}",
        nozzle_rotation_mode_label(nozzle.rotation_mode),
        nozzle.pick_dwell_milliseconds,
        nozzle.place_dwell_milliseconds,
        yes_no(nozzle.changer_enabled),
        or_dash(nozzle.current_nozzle_tip_id.as_deref())
    )
}

pub(super) fn format_reference_nozzle_axes(nozzle: &ReferenceNozzle) -> String {
    format!(
        "X {}; Y {}; Z {}; rotation {}; head offsets {}; safe Z {}; manual tip change {}; limit rotation {}; aligning rotation mode {}; articulation pick {}°, alignment {}°; dynamic safe Z {}",
        or_dash(nozzle.axis_x_id.as_deref()),
        or_dash(nozzle.axis_y_id.as_deref()),
        or_dash(nozzle.axis_z_id.as_deref()),
        or_dash(nozzle.axis_rotation_id.as_deref()),
        format_model_location(nozzle.head_offsets),
        format_optional_length(nozzle.safe_z),
        if nozzle.is_manual_nozzle_tip_change_location_undefined() {
            "undefined".to_owned()
        } else {
            format_model_location(nozzle.manual_nozzle_tip_change_location)
        },
        yes_no(nozzle.limit_rotation),
        yes_no(nozzle.aligning_rotation_mode),
        nozzle.max_pick_articulation_angle,
        nozzle.max_alignment_articulation_angle,
        yes_no(nozzle.enable_dynamic_safe_z)
    )
}

pub(super) fn format_reference_nozzle_actuators(nozzle: &ReferenceNozzle) -> String {
    format!(
        "vacuum {}; vacuum sense {}; blow-off {}; blow-off closing valve {}; tip changed on manual feed {}; version {}",
        or_dash(nozzle.effective_vacuum_actuator_name()),
        or_dash(nozzle.effective_vacuum_sense_actuator_name()),
        or_dash(nozzle.blow_off_actuator_name.as_deref()),
        yes_no(nozzle.blow_off_closing_valve),
        yes_no(nozzle.nozzle_tip_changed_on_manual_feed),
        nozzle.version
    )
}

pub(super) fn format_reference_camera_summary(camera: &ReferenceCamera) -> String {
    format!(
        "{}; {} × {}; {:.1} fps; head {}",
        camera_looking_label(camera.looking),
        format_optional_u32(camera.width),
        format_optional_u32(camera.height),
        camera.fps,
        or_dash(camera.head_id.as_deref())
    )
}

pub(super) fn format_reference_camera_mounting(camera: &ReferenceCamera) -> String {
    format!(
        "head offsets {}; safe Z {}; error offsets {}; axes X {}; Y {}; Z {}; rotation {}",
        format_model_location(camera.head_offsets),
        format_optional_length(camera.safe_z),
        format_model_location(camera.error_offsets),
        or_dash(camera.axis_x_id.as_deref()),
        or_dash(camera.axis_y_id.as_deref()),
        or_dash(camera.axis_z_id.as_deref()),
        or_dash(camera.axis_rotation_id.as_deref())
    )
}

pub(super) fn format_reference_camera_optics(camera: &ReferenceCamera) -> String {
    format!(
        "units/pixel {}; secondary {}; primary Z {}; secondary Z {}; default Z {}; 3D units/pixel {}; auto view plane Z {}; roaming radius {}; vision provider {}; focus provider {}",
        format_model_location(camera.units_per_pixel),
        format_optional_model_location(camera.units_per_pixel_secondary),
        format_optional_length(camera.camera_primary_z),
        format_optional_length(camera.camera_secondary_z),
        format_optional_length(camera.default_z),
        yes_no(camera.enable_units_per_pixel_3d),
        yes_no(camera.auto_view_plane_z),
        camera.roaming_radius,
        or_dash(camera.vision_provider_class.as_deref()),
        or_dash(camera.focus_provider_class.as_deref())
    )
}

pub(super) fn format_reference_camera_transform(camera: &ReferenceCamera) -> String {
    format!(
        "rotation {}°; flip X {}; flip Y {}; offset {}, {}; crop {} × {}; scale {} × {}; deinterlace {}; before-capture light {}; user-action light {}; after-capture light off {}; anti-glare light off {}; light actuator {}; machine actuators {}; preview suspended {}; auto-visible {}; multi-camera view {}",
        camera.rotation,
        yes_no(camera.flip_x),
        yes_no(camera.flip_y),
        camera.offset_x,
        camera.offset_y,
        camera.crop_width,
        camera.crop_height,
        camera.scale_width,
        camera.scale_height,
        yes_no(camera.deinterlace),
        yes_no(camera.before_capture_light_on),
        yes_no(camera.user_action_light_on),
        yes_no(camera.after_capture_light_off),
        yes_no(camera.anti_glare_light_off),
        or_dash(camera.light_actuator_id.as_deref()),
        yes_no(camera.allow_machine_actuators),
        yes_no(camera.suspend_preview_in_tasks),
        yes_no(camera.auto_visible),
        yes_no(camera.shown_in_multi_camera_view)
    )
}

pub(super) fn format_reference_camera_capture(camera: &ReferenceCamera) -> String {
    format!(
        "retries {}; timeout {} ms; focus {}; source URI {}; device index {}; preferred size {} × {}; capture properties {}",
        camera.capture_try_count,
        camera.capture_try_timeout_ms,
        focus_sensing_method_label(camera.focus_sensing_method),
        or_dash(camera.source_uri.as_deref()),
        format_optional_i32(camera.device_index),
        format_optional_u32(camera.preferred_width),
        format_optional_u32(camera.preferred_height),
        camera.capture_properties.len()
    )
}

pub(super) fn format_reference_camera_settling(camera: &ReferenceCamera) -> String {
    format!(
        "method {}; time {} ms; timeout {} ms; threshold {:.3}; debounce {}; full color {}; gaussian blur {}; gradients {}; mask circle {:.3}; contrast enhance {:.3}; diagnostics {}",
        camera_settle_method_label(camera.settle_method),
        camera.settle_time_ms,
        camera.settle_timeout_ms,
        camera.settle_threshold,
        camera.settle_debounce,
        yes_no(camera.settle_full_color),
        camera.settle_gaussian_blur,
        yes_no(camera.settle_gradients),
        camera.settle_mask_circle,
        camera.settle_contrast_enhance,
        yes_no(camera.settle_diagnostics)
    )
}

pub(super) fn format_reference_camera_calibration(camera: &ReferenceCamera) -> String {
    let mut parts = vec![format!(
        "lens {} ({} matrix value(s), {} distortion value(s))",
        yes_no(camera.calibration.enabled),
        camera.calibration.camera_matrix.len(),
        camera.calibration.distortion_coefficients.len()
    )];
    match &camera.advanced_calibration {
        Some(advanced) => parts.push(format!(
            "advanced {} (valid {}, data available {}, alpha {}%, matrix {} value(s), distortion {} value(s), rectification {} value(s), calibrated offsets {})",
            yes_no(advanced.enabled),
            yes_no(advanced.valid),
            yes_no(advanced.data_available),
            advanced.alpha_percent,
            advanced.camera_matrix.len(),
            advanced.distortion_coefficients.len(),
            advanced.rectification_matrix.len(),
            format_optional_model_location(advanced.calibrated_offsets)
        )),
        None => parts.push("advanced none".to_owned()),
    }
    parts.join("; ")
}

pub(super) fn format_nozzle_tip_summary(tip: &NozzleTip) -> String {
    let mut parts = Vec::new();
    parts.push(format!(
        "pick/place dwell {} / {} ms",
        tip.pick_dwell_milliseconds, tip.place_dwell_milliseconds
    ));
    parts.push(format!(
        "part diameter {} to {}, max height {}, pick tolerance {}",
        tip.min_part_diameter, tip.max_part_diameter, tip.max_part_height, tip.max_pick_tolerance
    ));
    if tip.push_and_drag_allowed {
        parts.push("push and drag allowed".to_owned());
    }
    if tip.calibration.enabled {
        parts.push(format!(
            "calibration enabled ({})",
            runout_compensation_label(tip.calibration.runout_compensation_algorithm)
        ));
    } else {
        parts.push("calibration disabled".to_owned());
    }
    if let Some(pipeline) = &tip.calibration.pipeline {
        parts.push(format!("{} calibration stage(s)", pipeline.stages.len()));
    }
    if !tip.calibration.runout_compensation_lookup.is_empty() {
        parts.push(format!(
            "{} runout record(s)",
            tip.calibration.runout_compensation_lookup.len()
        ));
    }
    parts.join("; ")
}

pub(super) fn format_nozzle_tip_changer(tip: &NozzleTip) -> String {
    let mut actuators = Vec::new();
    for (step, name) in [
        ("1", &tip.changer_actuator_post_step_one),
        ("2", &tip.changer_actuator_post_step_two),
        ("3", &tip.changer_actuator_post_step_three),
    ] {
        if let Some(name) = name {
            actuators.push(format!("step {step} {name}"));
        }
    }
    let post_steps = if actuators.is_empty() {
        "none".to_owned()
    } else {
        actuators.join(", ")
    };
    format!(
        "speeds {:.2}x / {:.2}x / {:.2}x; start {}; mid {}; mid 2 {}; end {}; touch {}; post-step actuators {post_steps}",
        tip.changer_start_to_mid_speed,
        tip.changer_mid_to_mid2_speed,
        tip.changer_mid2_to_end_speed,
        format_model_location(tip.changer_start_location),
        format_model_location(tip.changer_mid_location),
        format_model_location(tip.changer_mid_location_2),
        format_model_location(tip.changer_end_location),
        format_model_location(tip.touch_location)
    )
}

pub(super) fn format_nozzle_tip_part_detection(tip: &NozzleTip) -> String {
    format!(
        "part on {} (after pick {}, align {}, before place {}); part off {} (after place {}, before pick {}); blow-off level {:.3}; probing {} ms; dwell {} ms",
        vacuum_method_label(tip.method_part_on),
        yes_no(tip.part_on_check_after_pick),
        yes_no(tip.part_on_check_align),
        yes_no(tip.part_on_check_before_place),
        vacuum_method_label(tip.method_part_off),
        yes_no(tip.part_off_check_after_place),
        yes_no(tip.part_off_check_before_pick),
        tip.place_blow_off_level,
        tip.part_off_probing_milliseconds,
        tip.part_off_dwell_milliseconds
    )
}

pub(super) fn format_nozzle_tip_calibration(tip: &NozzleTip) -> String {
    let calibration = &tip.calibration;
    let mut parts = vec![format!(
        "{}; algorithm {}; recalibration {}; background {}",
        yes_no(calibration.enabled),
        runout_compensation_label(calibration.runout_compensation_algorithm),
        recalibration_trigger_label(calibration.recalibration_trigger),
        background_calibration_label(calibration.background_calibration_method)
    )];
    parts.push(format!(
        "angle {} to {} in {} step(s), {} misdetection(s) allowed",
        calibration.angle_start,
        calibration.angle_stop,
        calibration.angle_subdivisions,
        calibration.allow_misdetections
    ));
    parts.push(format!(
        "vision calibration {} (trigger {}, z trigger {}, max passes {}, tolerance {}, z adjust {})",
        vision_calibration_label(tip.vision_calibration),
        vision_calibration_trigger_label(tip.vision_calibration_trigger),
        z_calibration_trigger_label(tip.z_calibration_trigger),
        tip.vision_calibration_max_passes,
        tip.vision_calibration_tolerance,
        tip.vision_calibration_z_adjust
    ));
    if let Some(pipeline) = &calibration.pipeline {
        parts.push(format!(
            "{} calibration pipeline stage(s)",
            pipeline.stages.len()
        ));
    }
    parts.join("; ")
}

pub(super) fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

pub(super) fn vacuum_method_label(method: VacuumMeasurementMethod) -> &'static str {
    match method {
        VacuumMeasurementMethod::None => "None",
        VacuumMeasurementMethod::Absolute => "Absolute",
        VacuumMeasurementMethod::Difference => "Difference",
    }
}

pub(super) fn runout_compensation_label(algorithm: RunoutCompensationAlgorithm) -> &'static str {
    match algorithm {
        RunoutCompensationAlgorithm::Model => "Model",
        RunoutCompensationAlgorithm::ModelAffine => "ModelAffine",
        RunoutCompensationAlgorithm::ModelNoOffset => "ModelNoOffset",
        RunoutCompensationAlgorithm::ModelNoOffsetAffine => "ModelNoOffsetAffine",
        RunoutCompensationAlgorithm::ModelCameraOffset => "ModelCameraOffset",
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine => "ModelCameraOffsetAffine",
        RunoutCompensationAlgorithm::Table => "Table",
    }
}

pub(super) fn recalibration_trigger_label(trigger: RecalibrationTrigger) -> &'static str {
    match trigger {
        RecalibrationTrigger::NozzleTipChange => "NozzleTipChange",
        RecalibrationTrigger::NozzleTipChangeInJob => "NozzleTipChangeInJob",
        RecalibrationTrigger::MachineHome => "MachineHome",
        RecalibrationTrigger::Manual => "Manual",
    }
}

pub(super) fn background_calibration_label(method: BackgroundCalibrationMethod) -> &'static str {
    match method {
        BackgroundCalibrationMethod::None => "None",
        BackgroundCalibrationMethod::Brightness => "Brightness",
        BackgroundCalibrationMethod::BrightnessAndKeyColor => "BrightnessAndKeyColor",
    }
}

pub(super) fn vision_calibration_label(calibration: VisionCalibration) -> &'static str {
    match calibration {
        VisionCalibration::None => "None",
        VisionCalibration::FirstLocation => "FirstLocation",
        VisionCalibration::SecondLocation => "SecondLocation",
        VisionCalibration::ThirdLocation => "ThirdLocation",
        VisionCalibration::LastLocation => "LastLocation",
        VisionCalibration::TouchLocation => "TouchLocation",
    }
}

pub(super) fn vision_calibration_trigger_label(trigger: VisionCalibrationTrigger) -> &'static str {
    match trigger {
        VisionCalibrationTrigger::Manual => "Manual",
        VisionCalibrationTrigger::MachineHome => "MachineHome",
        VisionCalibrationTrigger::NozzleTipChange => "NozzleTipChange",
    }
}

pub(super) fn z_calibration_trigger_label(trigger: ZCalibrationTrigger) -> &'static str {
    match trigger {
        ZCalibrationTrigger::Manual => "Manual",
        ZCalibrationTrigger::MachineHome => "MachineHome",
        ZCalibrationTrigger::NozzleTipChange => "NozzleTipChange",
    }
}

pub(super) fn axis_type_label(axis_type: AxisType) -> &'static str {
    match axis_type {
        AxisType::X => "X",
        AxisType::Y => "Y",
        AxisType::Z => "Z",
        AxisType::Rotation => "Rotation",
    }
}

pub(super) fn looking_label(looking: Looking) -> &'static str {
    match looking {
        Looking::Up => "Up",
        Looking::Down => "Down",
    }
}

pub(super) fn or_dash(value: Option<&str>) -> &str {
    value.unwrap_or("-")
}

pub(super) fn format_dimensions(location: Location) -> String {
    let units = location.units().map(LengthUnit::short_name).unwrap_or("?");
    let saved = format!("{:.3} × {:.3} {units}", location.x(), location.y());
    match location.to_pose() {
        Ok(pose) if location.units() != Some(LengthUnit::Millimeters) => {
            format!("{saved} ({:.3} × {:.3} mm)", pose.x_mm, pose.y_mm)
        }
        Ok(_) => saved,
        Err(_) => format!("{saved} (cannot convert)"),
    }
}

pub(super) fn format_model_location(location: Location) -> String {
    match location.to_pose() {
        Ok(pose) => format!("{:.3}, {:.3} mm", pose.x_mm, pose.y_mm),
        Err(_) => format!(
            "{:.3}, {:.3} {}",
            location.x(),
            location.y(),
            location.units().map(LengthUnit::short_name).unwrap_or("?")
        ),
    }
}

pub(super) fn legacy_panel_summary(panel: &Panel) -> Option<String> {
    let has_legacy_field = panel.legacy_id.is_some()
        || panel.legacy_columns.is_some()
        || panel.legacy_rows.is_some()
        || panel.x_gap.is_some()
        || panel.y_gap.is_some()
        || panel.legacy_part_id.is_some()
        || panel.check_fids.is_some();
    if !has_legacy_field {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(id) = &panel.legacy_id {
        parts.push(format!("legacy ID {id}"));
    }
    if panel.legacy_columns.is_some() || panel.legacy_rows.is_some() {
        parts.push(format!(
            "array {} row(s) × {} column(s)",
            panel
                .legacy_rows
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            panel
                .legacy_columns
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_owned())
        ));
    }
    if panel.x_gap.is_some() || panel.y_gap.is_some() {
        parts.push(format!(
            "gaps X {}, Y {}",
            format_optional_length(panel.x_gap),
            format_optional_length(panel.y_gap)
        ));
    }
    if let Some(part_id) = &panel.legacy_part_id {
        parts.push(format!("legacy part {part_id}"));
    }
    if let Some(check_fids) = panel.check_fids {
        parts.push(format!(
            "check fiducials: {}",
            if check_fids { "yes" } else { "no" }
        ));
    }
    Some(format!("Legacy data: {}", parts.join("; ")))
}

pub(super) fn format_optional_length(length: Option<openpnp::model::Length>) -> String {
    match length {
        Some(length) => length.to_string(),
        None => "-".to_owned(),
    }
}

pub(super) fn side_label(side: Side) -> &'static str {
    match side {
        Side::Top => "Top",
        Side::Bottom => "Bottom",
    }
}

pub(super) fn holder_kind_label(kind: HolderKind) -> &'static str {
    match kind {
        HolderKind::Board => "Board",
        HolderKind::Panel => "Panel",
    }
}

fn format_planner_location(location: &PlannerLocation) -> String {
    format!(
        "x {} y {} z {} rotation {} ({})",
        location.x,
        location.y,
        location.z,
        location.rotation,
        location.units.short_name()
    )
}

pub(super) fn format_motion_planner_fields(
    config: &MotionPlannerConfig,
) -> Vec<(&'static str, String)> {
    let flag = |value: bool| if value { "on" } else { "off" };
    vec![
        ("Class", config.class_name.clone()),
        ("Summary", config.summary()),
        ("Plan history", format!("{} s", config.maximum_plan_history)),
        (
            "Motion options",
            format!(
                "continuous motion {}; uncoordinated {}; diagnostics {}; interpolation retiming {}; show approximation {}",
                flag(config.allow_continuous_motion),
                flag(config.allow_uncoordinated),
                flag(config.diagnostics_enabled),
                flag(config.interpolation_retiming),
                flag(config.show_approximation),
            ),
        ),
        (
            "Speeds",
            format!(
                "minimum {}; to mid 1 {}; to mid 2 {}; to end {}",
                config.minimum_speed,
                config.to_mid_1_speed,
                config.to_mid_2_speed,
                config.to_end_speed,
            ),
        ),
        (
            "Waypoint features",
            format!(
                "start {}; mid 1 {}; mid 2 {}; end {}; safe-Z: to mid 1 {}; to mid 2 {}; to end {}",
                flag(config.start_location_enabled),
                flag(config.mid_1_location_enabled),
                flag(config.mid_2_location_enabled),
                flag(config.end_location_enabled),
                flag(config.to_mid_1_safe_z),
                flag(config.to_mid_2_safe_z),
                flag(config.to_end_safe_z),
            ),
        ),
        (
            "Locations",
            format!(
                "start {}; mid 1 {}; mid 2 {}; end {}",
                format_planner_location(&config.start_location),
                format_planner_location(&config.mid_location_1),
                format_planner_location(&config.mid_location_2),
                format_planner_location(&config.end_location),
            ),
        ),
    ]
}

pub(super) fn motion_planner_warnings(config: &MotionPlannerConfig) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Err(error) = config.validate() {
        warnings.push(format!("{error:#}"));
    }
    if config.kind == MotionPlannerKind::Unknown {
        warnings.push(format!(
            "Motion planner class {} is preserved read-only.",
            config.class_name
        ));
    }
    warnings
}
