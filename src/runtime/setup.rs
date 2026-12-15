//! Setup-only motion in the controller frame, with all nozzle heights held fixed.

use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::live::Reservation;
use crate::{
    controller::{ControllerQuery, PositionReport, validate_live_move_axes},
    gcode::GcodeConfiguration,
    motion::Kinematics,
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
    let (nozzle, target) =
        kinematics.checked_xy_at_safe_z(options.driver_id, &before, options.x_mm, options.y_mm)?;
    let moves = gcode.preview_absolute_move(nozzle, &target, options.feed_mm_per_min)?;
    let [movement] = moves.as_slice() else {
        anyhow::bail!("setup jog must address exactly one driver")
    };
    validate_live_move_axes(movement, &target)?;
    reservation.retain = true;
    controller.execute_move(movement)?;
    let after = controller.read_position()?;
    kinematics.checked_xy_at_safe_z(options.driver_id, &after, options.x_mm, options.y_mm)?;
    for original in &before.axes {
        let current = after
            .axes
            .iter()
            .find(|axis| axis.axis_id == original.axis_id)
            .with_context(|| {
                format!(
                    "controller omitted {} after XY setup motion",
                    original.letter
                )
            })?;
        let expected = target
            .iter()
            .find(|axis| axis.id == original.axis_id)
            .map_or(original.coordinate, |axis| axis.coordinate);
        ensure!(
            current.letter == original.letter
                && current.unit == original.unit
                && (current.coordinate - expected).abs() <= 0.02,
            "axis {} reported {}, expected {} after XY setup motion",
            original.letter,
            current.coordinate,
            expected
        );
    }
    drop(controller);
    reservation.release()?;
    Ok(after)
}
