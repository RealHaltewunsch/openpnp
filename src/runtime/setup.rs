//! Setup-only motion in the controller frame, with all nozzle heights held fixed.

use std::{path::Path, time::Duration};

use anyhow::{Context, Result, ensure};

use super::live::Reservation;
use crate::{
    camera::homing::{HomeMeasurement, VisualHome},
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::{
        ConnectedController, ControllerQuery, PositionReport, validate_camera_light,
        validate_live_move_axes,
    },
    gcode::GcodeConfiguration,
    motion::{AxisCoordinate, AxisUnit, Kinematics},
    routes::BooleanActuation,
    vision::{VisionClient, VisionHints, VisionTask},
    xml,
};

pub struct SafeXyOptions<'a> {
    pub machine: &'a Path,
    pub driver_id: &'a str,
    pub serial_port: Option<&'a str>,
    pub x_mm: f64,
    pub y_mm: f64,
    pub feed_mm_per_min: f64,
    pub home: bool,
}

pub struct VisualHomeOptions<'a> {
    pub machine: &'a Path,
    pub driver_id: &'a str,
    pub serial_port: Option<&'a str>,
    pub device: &'a str,
    pub vision: &'a VisionClient,
    pub max_correction_mm: f64,
    pub approach_feed_mm_per_min: Option<f64>,
    pub home: bool,
}

#[derive(serde::Serialize)]
pub struct VisualHomeReport {
    pub measurement: HomeMeasurement,
    pub position: PositionReport,
}

/// Rebase a homed controller from an exposure taken at a stationary Safe Z pose.
pub fn visual_home_at_safe_z(options: VisualHomeOptions<'_>) -> Result<VisualHomeReport> {
    let VisualHomeOptions {
        machine,
        driver_id,
        serial_port,
        device,
        vision,
        max_correction_mm,
        approach_feed_mm_per_min,
        home: raw_home,
    } = options;
    ensure!(
        max_correction_mm.is_finite() && max_correction_mm > 0.0,
        "visual homing correction limit must be finite and positive"
    );
    ensure!(
        approach_feed_mm_per_min.is_none_or(|feed| feed.is_finite() && feed > 0.0),
        "visual homing approach feed must be finite and positive"
    );
    ensure!(
        !raw_home || approach_feed_mm_per_min.is_some(),
        "raw homing before visual homing requires an approach feed rate"
    );
    let home = VisualHome::load(machine)?;
    let transform = CameraImageTransform::load(machine, home.camera_id())?;
    let kinematics = Kinematics::load(machine)?;
    let gcode = GcodeConfiguration::load(machine)?;
    let camera = homing_camera_mount(machine, home.camera_id(), driver_id, &gcode)?;
    let query = ControllerQuery::load(machine, driver_id)?;
    query.validate_live_start()?;
    if raw_home {
        query.validate_home_for_setup()?;
    }
    let configuration = machine
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut reservation = Reservation::acquire(configuration, Path::new("controller visual home"))?;
    let mut controller = query.connect(serial_port)?;
    let before = if raw_home {
        reservation.retain = true;
        controller.home_for_setup()?
    } else {
        controller.begin_live()?
    };
    let [x, y] = reported_xy(&before)?;
    let (_, current) = kinematics.checked_xy_at_safe_z(driver_id, &before, x, y)?;
    ensure!(
        current
            .iter()
            .map(|axis| axis.id.as_str())
            .eq(camera.xy_ids.iter().map(String::as_str)),
        "homing camera must use the nozzles' direct X/Y controller axes"
    );
    let [nominal_x, nominal_y] = home.nominal_xy_mm();
    let exposure = if let Some(feed) = approach_feed_mm_per_min {
        let target = [
            nominal_x - camera.offset.x_mm,
            nominal_y - camera.offset.y_mm,
        ];
        let after = move_xy_at_safe_z(
            &mut controller,
            &mut reservation,
            &kinematics,
            &gcode,
            driver_id,
            &before,
            (target, feed),
        )?;
        reservation.retain = false;
        after
    } else {
        before
    };
    let [x, y] = reported_xy(&exposure)?;
    let xy = [x + camera.offset.x_mm, y + camera.offset.y_mm];
    ensure!(
        (xy[0] - nominal_x).hypot(xy[1] - nominal_y) <= max_correction_mm,
        "position the camera within {max_correction_mm} mm of the configured homing fiducial"
    );
    if let Some(on) = &camera.light_on {
        reservation.retain = true;
        controller.execute_camera_light(on)?;
        reservation.retain = false;
    }
    std::thread::sleep(camera.settle);
    let frame = capture_rgb(device, &transform);
    if let Some(off) = &camera.light_off {
        reservation.retain = true;
        controller
            .execute_camera_light(off)
            .context("switching off the homing camera light")?;
        reservation.retain = false;
    }
    let frame = frame?;
    let detection = vision.infer_rgb(VisionTask::Homing, &frame, &VisionHints::default())?;
    let measurement = home.measure(&detection, xy, Some(camera.offset.z_mm))?;
    let [dx, dy] = measurement.coordinate_shift_mm;
    ensure!(
        dx.hypot(dy) <= max_correction_mm,
        "visual homing correction exceeds {max_correction_mm} mm"
    );
    let (_, target) = kinematics.checked_xy_at_safe_z(driver_id, &exposure, x + dx, y + dy)?;
    let command = gcode.preview_xy_rebase(driver_id, &target)?;
    reservation.retain = true;
    let position = controller.rebase_xy(&command, &target, &exposure)?;
    drop(controller);
    reservation.release()?;
    Ok(VisualHomeReport {
        measurement,
        position,
    })
}

fn reported_xy(position: &PositionReport) -> Result<[f64; 2]> {
    let coordinate = |letter| {
        position
            .axes
            .iter()
            .find(|axis| axis.letter == letter && axis.unit == AxisUnit::Millimeters)
            .map(|axis| axis.coordinate)
            .with_context(|| format!("visual homing position is missing {letter}"))
    };
    Ok([coordinate("X")?, coordinate("Y")?])
}

struct HomingCameraMount {
    xy_ids: [String; 2],
    offset: crate::geometry::Pose,
    settle: Duration,
    light_on: Option<BooleanActuation>,
    light_off: Option<BooleanActuation>,
}

fn homing_camera_mount(
    machine: &Path,
    camera_id: &str,
    driver_id: &str,
    gcode: &GcodeConfiguration,
) -> Result<HomingCameraMount> {
    xml::read(machine, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let camera = super::actuator::unique(head, "cameras", "id", camera_id)?;
        let xy_ids = [
            xml::required(camera, "axis-X-id")?.to_owned(),
            xml::required(camera, "axis-Y-id")?.to_owned(),
        ];
        let mut offset = xml::location(camera, "head-offsets")?;
        if let Some(id) = camera.attribute("axis-Z-id").filter(|id| !id.is_empty()) {
            let axis = super::actuator::unique(machine, "axes", "id", id)?;
            ensure!(
                axis.attribute("class")
                    == Some("org.openpnp.machine.reference.axis.ReferenceVirtualAxis"),
                "visual homing requires fixed camera Z"
            );
            offset.z_mm += xml::length_mm(axis, "home-coordinate")?;
        }
        ensure!(offset.z_mm.is_finite(), "invalid homing camera Z");
        let settle = camera
            .attribute("settle-time-ms")
            .unwrap_or("250")
            .parse::<u64>()
            .context("invalid homing camera settle time")?;
        let settle = if matches!(camera.attribute("settle-method"), None | Some("FixedTime")) {
            settle
        } else {
            settle.max(
                camera
                    .attribute("settle-timeout-ms")
                    .unwrap_or("500")
                    .parse()
                    .context("invalid homing camera settle timeout")?,
            )
        };
        let before = xml::bool_attr(camera, "before-capture-light-on", true)?;
        let after = xml::bool_attr(camera, "after-capture-light-off", false)?;
        let mut light_on = None;
        let mut light_off = None;
        if let Some(id) = camera
            .attribute("light-actuator-id")
            .filter(|id| !id.is_empty() && (before || after))
        {
            let (owner, actuator) = std::iter::once(machine)
                .chain(xml::elements(machine, "heads"))
                .find_map(|owner| {
                    xml::elements(owner, "actuators")
                        .find(|actuator| actuator.attribute("id") == Some(id))
                        .map(|actuator| (owner, actuator))
                })
                .with_context(|| format!("missing homing camera light actuator {id}"))?;
            let [off, on] = super::actuator::boolean_actuator_node(owner, actuator, gcode)?;
            if before {
                validate_camera_light(&on, driver_id)?;
                light_on = Some(on);
            }
            if after {
                validate_camera_light(&off, driver_id)?;
                light_off = Some(off);
            }
        }
        Ok(HomingCameraMount {
            xy_ids,
            offset,
            settle: Duration::from_millis(settle),
            light_on,
            light_off,
        })
    })
}

/// Traverse X/Y at the existing, configured Safe Z for every nozzle. The
/// coordinates are controller coordinates, independent of any visual home.
pub fn jog_xy_at_safe_z(options: SafeXyOptions<'_>) -> Result<PositionReport> {
    ensure!(
        options.x_mm.is_finite()
            && options.y_mm.is_finite()
            && options.feed_mm_per_min.is_finite()
            && options.feed_mm_per_min > 0.0,
        "invalid controller XY target or feed rate"
    );
    let kinematics = Kinematics::load(options.machine)?;
    let gcode = GcodeConfiguration::load(options.machine)?;
    let query = ControllerQuery::load(options.machine, options.driver_id)?;
    query.validate_live_start()?;
    if options.home {
        query.validate_home_for_setup()?;
    }
    let configuration = options
        .machine
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut reservation = Reservation::acquire(configuration, Path::new("controller XY setup"))?;
    let mut controller = query.connect(options.serial_port)?;
    let before = if options.home {
        reservation.retain = true;
        controller.home_for_setup()?
    } else {
        controller.begin_live()?
    };
    let after = move_xy_at_safe_z(
        &mut controller,
        &mut reservation,
        &kinematics,
        &gcode,
        options.driver_id,
        &before,
        ([options.x_mm, options.y_mm], options.feed_mm_per_min),
    )?;
    drop(controller);
    reservation.release()?;
    Ok(after)
}

fn move_xy_at_safe_z(
    controller: &mut ConnectedController,
    reservation: &mut Reservation,
    kinematics: &Kinematics,
    gcode: &GcodeConfiguration,
    driver_id: &str,
    before: &PositionReport,
    ([x, y], feed): ([f64; 2], f64),
) -> Result<PositionReport> {
    let (nozzle, target) = kinematics.checked_xy_at_safe_z(driver_id, before, x, y)?;
    let moves = gcode.preview_absolute_move(nozzle, &target, feed)?;
    let [movement] = moves.as_slice() else {
        anyhow::bail!("setup jog must address exactly one driver")
    };
    validate_live_move_axes(movement, &target)?;
    reservation.retain = true;
    controller.execute_move(movement)?;
    let after = controller.read_position()?;
    kinematics.checked_xy_at_safe_z(driver_id, &after, x, y)?;
    verify_setup_position(before, &after, &target)?;
    Ok(after)
}

/// Relabel rotary coordinates by whole turns while the machine stays at rest.
pub fn rebase_rotation_at_safe_z(
    machine: &Path,
    driver_id: &str,
    serial_port: Option<&str>,
) -> Result<PositionReport> {
    let kinematics = Kinematics::load(machine)?;
    let gcode = GcodeConfiguration::load(machine)?;
    let query = ControllerQuery::load(machine, driver_id)?;
    query.validate_live_start()?;
    let configuration = machine
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut reservation = Reservation::acquire(
        configuration,
        Path::new("controller rotary coordinate setup"),
    )?;
    let mut controller = query.connect(serial_port)?;
    let before = controller.begin_live()?;
    let target = kinematics.rotation_rebase_at_safe_z(driver_id, &before)?;
    if target.is_empty() {
        drop(controller);
        reservation.release()?;
        return Ok(before);
    }
    let command = gcode.preview_rotation_rebase(driver_id, &target)?;
    reservation.retain = true;
    controller.rebase_rotation(&command, &target)?;
    let after = controller.read_position()?;
    verify_setup_position(&before, &after, &target)?;
    drop(controller);
    reservation.release()?;
    Ok(after)
}

fn verify_setup_position(
    before: &PositionReport,
    after: &PositionReport,
    target: &[AxisCoordinate],
) -> Result<()> {
    for original in &before.axes {
        let current = after
            .axes
            .iter()
            .find(|axis| axis.axis_id == original.axis_id)
            .with_context(|| format!("controller omitted {} after setup", original.letter))?;
        let expected = target
            .iter()
            .find(|axis| axis.id == original.axis_id)
            .map_or(original.coordinate, |axis| axis.coordinate);
        ensure!(
            current.letter == original.letter
                && current.unit == original.unit
                && (current.coordinate - expected).abs() <= 0.02,
            "axis {} reported {}, expected {} after setup",
            original.letter,
            current.coordinate,
            expected
        );
    }
    Ok(())
}
