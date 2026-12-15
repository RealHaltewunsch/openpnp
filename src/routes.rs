//! Offline motion verification for the pick and place points in a simulated job.

use anyhow::{Context, Result};
use serde::Serialize;

use crate::{
    gcode::{DriverMove, GcodeConfiguration},
    geometry::Pose,
    machine::MachineConfiguration,
    motion::{AxisCoordinate, Kinematics},
    simulation::{Operation, Simulation},
};

#[derive(Debug, Serialize)]
pub struct RoutePreview {
    pub operation_index: usize,
    pub nozzle_id: String,
    pub approach: RoutePoint,
    pub contact: RoutePoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vacuum: Option<BooleanActuation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pump: Option<BooleanActuation>,
    pub retract: RoutePoint,
}

/// A mock-only actuator transition followed by an optional dwell.
#[derive(Clone, Debug, Serialize)]
pub struct BooleanActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub on: bool,
    pub commands: Vec<String>,
    pub dwell_ms: u32,
}

#[derive(Debug, Serialize)]
pub struct RoutePoint {
    pub nozzle_pose: Pose,
    pub axes: Vec<AxisCoordinate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub driver_commands: Vec<DriverMove>,
}

/// Preview each pick or place between its traverse and contact positions.
/// The logical simulation identifies feeder and tool-change operations separately.
pub fn preview_routes(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
) -> Result<Vec<RoutePreview>> {
    simulation
        .operations
        .iter()
        .enumerate()
        .filter_map(|(index, operation)| match operation {
            Operation::Pick {
                nozzle_id,
                feeder_id,
                part_id,
                nominal_pose,
            } => Some((
                index,
                *nozzle_id,
                *part_id,
                false,
                nominal_pose
                    .with_context(|| format!("feeder {feeder_id} has no modeled pick position")),
            )),
            Operation::Place {
                nozzle_id,
                part_id,
                nominal_pose,
                ..
            } => Some((index, *nozzle_id, *part_id, true, Ok(*nominal_pose))),
            _ => None,
        })
        .map(|(index, nozzle, part, placing, target)| {
            let preview = || -> Result<RoutePreview> {
                let height = machine
                    .parts
                    .get(part)
                    .and_then(|part| part.height_mm)
                    .with_context(|| format!("part {part:?} has no calibrated height"))?;
                let mut contact = target?;
                if placing {
                    contact.z_mm += height;
                }
                let approach_z =
                    kinematics.traverse_z(nozzle, if placing { height } else { 0.0 })?;
                let retract_z =
                    kinematics.traverse_z(nozzle, if placing { 0.0 } else { height })?;
                let point = |nozzle_pose| -> Result<_> {
                    let axes = kinematics.raw_from_nozzle(nozzle, nozzle_pose)?;
                    let driver_commands = gcode
                        .map(|(config, rate)| config.preview_absolute_move(nozzle, &axes, rate))
                        .transpose()?
                        .unwrap_or_default();
                    Ok(RoutePoint {
                        nozzle_pose,
                        axes,
                        driver_commands,
                    })
                };
                Ok(RoutePreview {
                    operation_index: index,
                    nozzle_id: nozzle.to_owned(),
                    approach: point(Pose {
                        z_mm: approach_z,
                        ..contact
                    })?,
                    contact: point(contact)?,
                    vacuum: None,
                    pump: None,
                    retract: point(Pose {
                        z_mm: retract_z,
                        ..contact
                    })?,
                })
            };
            preview().with_context(|| {
                format!(
                    "motion preview for {} operation {index} on nozzle {nozzle}",
                    if placing { "place" } else { "pick" }
                )
            })
        })
        .collect()
}
