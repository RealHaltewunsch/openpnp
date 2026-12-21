//! Offline motion verification for the pick and place points in a simulated job.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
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
    #[serde(skip)]
    pub(crate) rotation_offset_deg: f64,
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

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum FeederActuation {
    Boolean(BooleanActuation),
    Numeric(NumericActuation),
    String(StringActuation),
}

#[derive(Clone, Debug, Serialize)]
pub struct NumericActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub value: f64,
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StringActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub value: String,
    pub commands: Vec<String>,
}

/// Live Photon feeder bus feed. Unlike the pre-rendered output actuations, the
/// Photon state machine exchanges request/response packets while feeding.
#[derive(Clone, Debug, Serialize)]
pub struct PhotonActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub feeder_id: String,
    pub hardware_id: String,
    pub part_pitch: i32,
    pub move_while_feeding: bool,
}

#[derive(Debug, Serialize)]
pub struct RoutePoint {
    /// Nozzle pose in the rotation frame active at this point in the route.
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
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, false, None)
}

/// Preview routes with the known raw-axis coordinates at the start of the
/// first route. Contact and retract moves always use the preceding waypoint
/// as their previous position; the first approach uses `start` when supplied.
pub fn preview_routes_with_start(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<RoutePreview>> {
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, false, start)
}

pub(crate) fn preview_routes_with_mode(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    live: bool,
) -> Result<Vec<RoutePreview>> {
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, live, None)
}

fn preview_routes_with_mode_and_start(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    live: bool,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<RoutePreview>> {
    let offsets = pair_rotation_offsets(simulation, kinematics)?;
    let mut first_route = true;
    let mut raw_rotations = HashMap::new();
    let mut minimal_offsets = HashMap::new();
    let routes = simulation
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
                let rotation_offset_deg = if live && kinematics.uses_minimal_rotation(nozzle) {
                    // Preflight XY/Z and output bindings independently of the C
                    // that the live controller will report before each pick.
                    contact.rotation_deg - kinematics.minimal_placeholder_rotation(nozzle)?
                } else if kinematics.uses_minimal_rotation(nozzle) {
                    if placing {
                        let (picked_part, offset) =
                            minimal_offsets.remove(nozzle).with_context(|| {
                                format!("MinimalRotation nozzle {nozzle} placed without a pick")
                            })?;
                        ensure!(
                            part == picked_part,
                            "MinimalRotation nozzle {nozzle} part mismatch"
                        );
                        offset
                    } else {
                        // Modeled automatic feeders with move-before-feed use this
                        // same pick pose. Their approach installs the chosen C;
                        // the subsequent Java pick preparation yields the same offset.
                        let offset = kinematics.minimal_pick_offset(
                            nozzle,
                            contact.rotation_deg,
                            &raw_rotations,
                        )?;
                        ensure!(
                            minimal_offsets.insert(nozzle, (part, offset)).is_none(),
                            "MinimalRotation nozzle {nozzle} picked again before placing"
                        );
                        offset
                    }
                } else {
                    offsets.get(&index).copied().unwrap_or_default()
                };
                let mut retract = Pose {
                    z_mm: retract_z,
                    ..contact
                };
                let mut retract_offset = rotation_offset_deg;
                if placing {
                    // Release clears the offset. The Safe Z move starts at the
                    // current physical angle in the newly unloaded frame.
                    retract.rotation_deg -= rotation_offset_deg;
                    retract_offset = 0.0;
                }
                let point = |nozzle_pose: Pose,
                             offset,
                             previous: Option<&HashMap<String, f64>>|
                 -> Result<_> {
                    let physical_pose = Pose {
                        rotation_deg: nozzle_pose.rotation_deg - offset,
                        ..nozzle_pose
                    };
                    let axes = kinematics.raw_from_nozzle(nozzle, physical_pose)?;
                    let driver_commands = gcode
                        .map(|(config, rate)| match previous {
                            Some(previous) => config
                                .preview_absolute_move_with_previous(nozzle, &axes, rate, previous),
                            None => config.preview_absolute_move(nozzle, &axes, rate),
                        })
                        .transpose()?
                        .unwrap_or_default();
                    Ok(RoutePoint {
                        nozzle_pose,
                        axes,
                        driver_commands,
                    })
                };
                let approach_previous = if first_route { start } else { None };
                first_route = false;
                let approach = point(
                    Pose {
                        z_mm: approach_z,
                        ..contact
                    },
                    rotation_offset_deg,
                    approach_previous,
                )?;
                let contact_previous = previous_coordinates(&approach.axes);
                let contact = point(contact, rotation_offset_deg, Some(&contact_previous))?;
                let retract_previous = previous_coordinates(&contact.axes);
                let retract = point(retract, retract_offset, Some(&retract_previous))?;
                let route = RoutePreview {
                    operation_index: index,
                    nozzle_id: nozzle.to_owned(),
                    approach,
                    contact,
                    vacuum: None,
                    pump: None,
                    retract,
                    rotation_offset_deg,
                };
                for axis in &route.retract.axes {
                    if matches!(axis.axis_type, crate::motion::AxisType::Rotation) {
                        raw_rotations.insert(axis.id.clone(), axis.coordinate);
                    }
                }
                Ok(route)
            };
            preview().with_context(|| {
                format!(
                    "motion preview for {} operation {index} on nozzle {nozzle}",
                    if placing { "place" } else { "pick" }
                )
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(nozzle) = minimal_offsets.keys().next() {
        anyhow::bail!("MinimalRotation nozzle {nozzle} picked without a matching place");
    }
    Ok(routes)
}

fn previous_coordinates(axes: &[AxisCoordinate]) -> HashMap<String, f64> {
    axes.iter()
        .map(|axis| (axis.id.clone(), axis.coordinate))
        .collect()
}

fn pair_rotation_offsets(
    simulation: &Simulation<'_>,
    kinematics: &Kinematics,
) -> Result<HashMap<usize, f64>> {
    let mut pending = HashMap::new();
    let mut offsets = HashMap::new();
    for (index, operation) in simulation.operations.iter().enumerate() {
        match operation {
            Operation::Pick {
                nozzle_id,
                part_id,
                nominal_pose,
                feeder_id,
            } if kinematics.uses_rotation_offset(nozzle_id)? => {
                ensure!(
                    pending
                        .insert(
                            *nozzle_id,
                            (
                                index,
                                *part_id,
                                nominal_pose.with_context(|| format!(
                                    "feeder {feeder_id} has no modeled pick position"
                                ))?
                            )
                        )
                        .is_none(),
                    "rotation-offset nozzle {nozzle_id} picked again before placing"
                );
            }
            Operation::Place {
                nozzle_id,
                part_id,
                nominal_pose,
                ..
            } if kinematics.uses_rotation_offset(nozzle_id)? => {
                let (pick, picked_part, pick_pose) =
                    pending.remove(nozzle_id).with_context(|| {
                        format!("rotation-offset nozzle {nozzle_id} placed without a pick")
                    })?;
                ensure!(
                    picked_part == *part_id,
                    "rotation-offset part mismatch on {nozzle_id}: picked {picked_part}, placing {part_id}"
                );
                // The simulated placement already incorporates board alignment.
                let [pick_offset, place_offset] = kinematics.pair_rotation_offsets(
                    nozzle_id,
                    pick_pose.rotation_deg,
                    nominal_pose.rotation_deg,
                )?;
                offsets.insert(pick, pick_offset);
                offsets.insert(index, place_offset);
            }
            _ => {}
        }
    }
    if let Some(nozzle_id) = pending.keys().next() {
        anyhow::bail!("rotation-offset nozzle {nozzle_id} picked without a matching place");
    }
    Ok(offsets)
}
