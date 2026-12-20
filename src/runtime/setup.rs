//! Setup-only motion in the controller frame, with all nozzle heights held fixed.

use std::{collections::HashMap, path::Path, time::Duration};

use anyhow::{Context, Result, ensure};

use super::{actuator::CameraLight, live::Reservation};
use crate::{
    camera::{
        CameraCalibration, fiducial_circle, fiducials,
        homing::{HomeMeasurement, VisualHome},
    },
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::{ConnectedController, ControllerQuery, PositionReport, validate_live_move_axes},
    gcode::GcodeConfiguration,
    model::{AxisKind, CameraLooking, Length, LengthUnit, ReferenceAxis, ReferenceCamera},
    motion::{AxisCoordinate, AxisUnit, Kinematics},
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
    let camera = fixed_down_camera_mount(machine, home.camera_id(), driver_id, &gcode)?;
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
    let frame = camera.capture(&mut controller, &mut reservation, device, &transform)?;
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

struct FixedDownCameraMount {
    xy_ids: [String; 2],
    offset: crate::geometry::Pose,
    settle: Duration,
    light: CameraLight,
}

impl FixedDownCameraMount {
    fn capture(
        &self,
        controller: &mut ConnectedController,
        reservation: &mut Reservation,
        device: &str,
        transform: &CameraImageTransform,
    ) -> Result<image::RgbImage> {
        if let Some(on) = &self.light.on {
            reservation.retain = true;
            controller.execute_camera_light(on)?;
            reservation.retain = false;
        }
        std::thread::sleep(self.settle);
        let frame = capture_rgb(device, transform);
        if let Some(off) = &self.light.off {
            reservation.retain = true;
            controller
                .execute_camera_light(off)
                .context("switching off the setup camera light")?;
            reservation.retain = false;
        }
        frame
    }
}

pub struct FiducialSetupOptions<'a> {
    pub machine: &'a Path,
    pub driver_id: &'a str,
    pub serial_port: Option<&'a str>,
    pub device: &'a str,
    pub camera_id: &'a str,
    pub mark: &'a crate::job::FiducialTarget,
    pub feed_mm_per_min: f64,
    pub diameter_mm: f64,
    pub search_radius_mm: f64,
}

/// Approach a nominal board mark at Safe Z and measure from the confirmed exposure position.
pub fn measure_fiducial_at_safe_z(
    options: FiducialSetupOptions<'_>,
) -> Result<crate::alignment::FiducialMeasurement> {
    let mut measurements = capture_fiducials_at_safe_z(&options, &[options.mark])?;
    measurements.pop().context("missing fiducial measurement")
}

/// Measure all active marks on the selected boards or panels and validate their alignment.
pub fn measure_fiducials_at_safe_z(
    options: FiducialSetupOptions<'_>,
    job: &crate::job::JobPlan,
    holders: &[String],
) -> Result<Vec<crate::alignment::FiducialMeasurement>> {
    let marks = selected_fiducials(job, holders)?;
    let measured = capture_fiducials_at_safe_z(&options, &marks)?;
    crate::alignment::Alignment::fit(job, &measured)
        .context("validating measured fiducial alignment")?;
    Ok(measured)
}

pub(super) fn selected_fiducials<'a>(
    job: &'a crate::job::JobPlan,
    holders: &[String],
) -> Result<Vec<&'a crate::job::FiducialTarget>> {
    ensure!(!holders.is_empty(), "select at least one fiducial holder");
    let mut selected = std::collections::HashSet::new();
    for holder in holders {
        ensure!(
            selected.insert(holder.as_str()),
            "duplicate fiducial holder {holder}"
        );
        ensure!(
            job.fiducials.iter().any(|mark| mark.holder_id == *holder),
            "unknown or inactive fiducial holder {holder}"
        );
    }
    let marks = job
        .fiducials
        .iter()
        .filter(|mark| selected.contains(mark.holder_id.as_str()))
        .collect::<Vec<_>>();
    let nominal = marks
        .iter()
        .map(|mark| crate::alignment::FiducialMeasurement {
            holder_id: mark.holder_id.clone(),
            fiducial_id: mark.fiducial_id.clone(),
            x_mm: mark.pose.x_mm,
            y_mm: mark.pose.y_mm,
        })
        .collect::<Vec<_>>();
    crate::alignment::Alignment::fit(job, &nominal)
        .context("validating nominal fiducial geometry")?;
    Ok(marks)
}

fn capture_fiducials_at_safe_z(
    options: &FiducialSetupOptions<'_>,
    marks: &[&crate::job::FiducialTarget],
) -> Result<Vec<crate::alignment::FiducialMeasurement>> {
    let machine = options.machine;
    let driver_id = options.driver_id;
    let serial_port = options.serial_port;
    let prepared = prepare_fiducials(options, marks)?;
    let query = ControllerQuery::load(machine, driver_id)?;
    query.validate_live_start()?;
    let configuration = machine
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut reservation = Reservation::acquire(
        configuration,
        Path::new("controller board fiducial measurement"),
    )?;
    let mut controller = query.connect(serial_port)?;
    let before = controller.begin_live()?;
    let (measurements, _) = capture_fiducials_on_controller(
        options,
        marks,
        prepared,
        &mut controller,
        &mut reservation,
        before,
        || false,
    )?;
    drop(controller);
    reservation.release()?;
    Ok(measurements)
}

pub(super) struct FiducialPreparation {
    transform: CameraImageTransform,
    kinematics: Kinematics,
    gcode: GcodeConfiguration,
    camera: FixedDownCameraMount,
    scales: Vec<[f64; 2]>,
}

pub(super) fn prepare_fiducials(
    options: &FiducialSetupOptions<'_>,
    marks: &[&crate::job::FiducialTarget],
) -> Result<FiducialPreparation> {
    let FiducialSetupOptions {
        machine,
        driver_id,
        serial_port: _,
        device,
        camera_id,
        mark: _,
        feed_mm_per_min,
        diameter_mm,
        search_radius_mm,
    } = *options;
    ensure!(
        !device.trim().is_empty() && feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "select a camera device and a positive finite approach feed"
    );
    ensure!(
        diameter_mm.is_finite()
            && diameter_mm > 0.0
            && search_radius_mm.is_finite()
            && search_radius_mm > diameter_mm / 2.0,
        "invalid board fiducial search dimensions"
    );
    let transform = CameraImageTransform::load(machine, camera_id)?;
    let calibration = CameraCalibration::load(machine, camera_id)?;
    let kinematics = Kinematics::load(machine)?;
    let gcode = GcodeConfiguration::load(machine)?;
    let camera = fixed_down_camera_mount(machine, camera_id, driver_id, &gcode)?;
    let scales = marks
        .iter()
        .map(|mark| {
            let scale =
                calibration.scale_mm_per_px(Some(mark.pose.z_mm), Some(camera.offset.z_mm))?;
            ensure!(
                diameter_mm / scale[0].max(scale[1]) >= 6.0,
                "fiducial diameter must span at least six pixels"
            );
            Ok(scale)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(FiducialPreparation {
        transform,
        kinematics,
        gcode,
        camera,
        scales,
    })
}

pub(super) fn capture_fiducials_on_controller(
    options: &FiducialSetupOptions<'_>,
    marks: &[&crate::job::FiducialTarget],
    prepared: FiducialPreparation,
    controller: &mut ConnectedController,
    reservation: &mut Reservation,
    mut before: PositionReport,
    cancelled: impl Fn() -> bool,
) -> Result<(Vec<crate::alignment::FiducialMeasurement>, PositionReport)> {
    let FiducialPreparation {
        transform,
        kinematics,
        gcode,
        camera,
        scales,
    } = prepared;
    let FiducialSetupOptions {
        device,
        driver_id,
        feed_mm_per_min,
        diameter_mm,
        search_radius_mm,
        ..
    } = *options;
    // Check geometry and rendered XY-only commands for all marks before the first move.
    let mut targets = Vec::with_capacity(marks.len());
    let mut previous = position_coordinates(&before);
    for mark in marks {
        let target = [
            mark.pose.x_mm - camera.offset.x_mm,
            mark.pose.y_mm - camera.offset.y_mm,
        ];
        let (nozzle, axes) =
            kinematics.checked_xy_at_safe_z(driver_id, &before, target[0], target[1])?;
        ensure!(
            axes.iter()
                .map(|axis| axis.id.as_str())
                .eq(camera.xy_ids.iter().map(String::as_str)),
            "camera must use the nozzles' direct X/Y controller axes"
        );
        let moves =
            gcode.preview_absolute_move_with_previous(nozzle, &axes, feed_mm_per_min, &previous)?;
        let [movement] = moves.as_slice() else {
            anyhow::bail!("setup jog must address exactly one driver")
        };
        validate_live_move_axes(movement, &axes)?;
        for axis in &axes {
            previous.insert(axis.id.clone(), axis.coordinate);
        }
        targets.push(target);
    }

    let mut measurements = Vec::with_capacity(marks.len());
    for ((mark, scale), target) in marks.iter().zip(scales).zip(targets) {
        ensure!(!cancelled(), "cancelled before fiducial approach");
        let position = move_xy_at_safe_z(
            controller,
            reservation,
            &kinematics,
            &gcode,
            driver_id,
            &before,
            (target, feed_mm_per_min),
        )?;
        reservation.retain = false;
        let [x, y] = reported_xy(&position)?;
        let xy = [x + camera.offset.x_mm, y + camera.offset.y_mm];
        ensure!(!cancelled(), "cancelled before fiducial capture");
        let image = camera.capture(controller, reservation, device, &transform)?;
        ensure!(!cancelled(), "cancelled after fiducial capture");
        let frame = crate::camera::CameraFrame::new([image.width(), image.height()], scale)?;
        let expected = frame.pixel_at_offset([mark.pose.x_mm - xy[0], mark.pose.y_mm - xy[1]]);
        let center =
            fiducial_circle::detect(&image, frame, expected, diameter_mm, search_radius_mm)
                .with_context(|| {
                    format!(
                        "measuring fiducial {} on {}",
                        mark.fiducial_id, mark.holder_id
                    )
                })?;
        measurements.push(fiducials::measure(mark, frame, xy, center)?);
        before = position;
    }
    Ok((measurements, before))
}

fn fixed_down_camera_mount(
    machine: &Path,
    camera_id: &str,
    driver_id: &str,
    gcode: &GcodeConfiguration,
) -> Result<FixedDownCameraMount> {
    xml::read(machine, "openpnp-machine", |root| {
        let machine_element = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine_element, "heads")
            .next()
            .context("missing default head")?;
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let camera_node = super::actuator::unique(head, "cameras", "id", camera_id)?;
        let camera = ReferenceCamera::parse(camera_node, head_id)?;
        ensure!(
            camera.looking == CameraLooking::Down,
            "setup needs a downward-looking head camera"
        );
        let xy_ids = [
            camera
                .axis_x_id
                .as_deref()
                .context("<camera> requires axis-X-id")?,
            camera
                .axis_y_id
                .as_deref()
                .context("<camera> requires axis-Y-id")?,
        ]
        .map(str::to_owned);
        let mut offset = crate::camera::saved_camera_offsets(camera_node)?;
        if let Some(id) = camera.axis_z_id.as_deref().filter(|id| !id.is_empty()) {
            let axis_node = super::actuator::unique(machine_element, "axes", "id", id)?;
            let axis = ReferenceAxis::parse(axis_node)?;
            ensure!(
                axis.kind == AxisKind::Virtual,
                "visual homing requires fixed camera Z"
            );
            offset.z_mm += length_mm(axis.home_coordinate)?;
        }
        ensure!(offset.z_mm.is_finite(), "invalid homing camera Z");
        let settle = camera.settle_wait_ms();
        let settle = u64::try_from(settle).context("invalid homing camera settle time")?;
        Ok(FixedDownCameraMount {
            xy_ids,
            offset,
            settle: Duration::from_millis(settle),
            light: CameraLight::load(machine_element, camera_node, driver_id, gcode)?,
        })
    })
}

fn length_mm(length: Length) -> Result<f64> {
    match length.units() {
        Some(_) => Ok(length.convert_to_units(LengthUnit::Millimeters)?.value()),
        None => Ok(length.value()),
    }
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

fn position_coordinates(report: &PositionReport) -> HashMap<String, f64> {
    report
        .axes
        .iter()
        .map(|axis| (axis.axis_id.clone(), axis.coordinate))
        .collect()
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
    let previous = position_coordinates(before);
    let moves = gcode.preview_absolute_move_with_previous(nozzle, &target, feed, &previous)?;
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
