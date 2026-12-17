//! Offline preview of a passive, uncalibrated reference nozzle-tip changer.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::actuator::unique;
use crate::{
    gcode::{DriverMove, GcodeConfiguration},
    geometry::Pose,
    motion::{AxisCoordinate, AxisType, Kinematics},
    xml,
};

#[derive(Debug, Serialize)]
pub struct TipChangePoint {
    pub waypoint: &'static str,
    pub nozzle_pose: Pose,
    pub requested_feed_mm_per_min: f64,
    pub axes: Vec<AxisCoordinate>,
    pub driver_commands: Vec<DriverMove>,
}

/// Preview the rack path from a nozzle already at Safe Z. This passive subset
/// requires saved start and end waypoints and no rack actuators, vision offsets,
/// automatic Z calibration or tip runout calibration.
pub fn preview_tip_change(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
) -> Result<Vec<TipChangePoint>> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "tip change feed must be finite and positive"
    );
    let (waypoints, factors) = xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let nozzle = unique(head, "nozzles", "id", nozzle_id)?;
        ensure!(
            nozzle.attribute("class") == Some("org.openpnp.machine.reference.ReferenceNozzle")
                && xml::bool_attr(nozzle, "changer-enabled", false)?,
            "tip change preview requires a ReferenceNozzle with its changer enabled"
        );
        ensure!(
            xml::elements(nozzle, "compatible-nozzle-tip-ids")
                .any(|tip| tip.text().is_some_and(|id| id.trim() == tip_id)),
            "nozzle {nozzle_id} does not list tip {tip_id} as compatible"
        );
        let tip = unique(machine, "nozzle-tips", "id", tip_id)?;
        ensure!(
            tip.attribute("class") == Some("org.openpnp.machine.reference.ReferenceNozzleTip")
                && !tip
                    .attribute("name")
                    .unwrap_or(tip_id)
                    .starts_with("unloaded"),
            "tip change preview requires a physical ReferenceNozzleTip"
        );
        ensure!(
            matches!(tip.attribute("vision-calibration"), None | Some("None"))
                && xml::child(tip, "vision-calibration-offset").is_none()
                && matches!(
                    tip.attribute("z-calibration-trigger"),
                    None | Some("Manual")
                )
                && !xml::child(tip, "calibration")
                    .map(|node| xml::bool_attr(node, "enabled", false))
                    .transpose()?
                    .unwrap_or(false),
            "calibrated nozzle-tip changer paths are unsupported"
        );
        for name in [
            "changer-actuator-post-step-one",
            "changer-actuator-post-step-two",
            "changer-actuator-post-step-three",
        ] {
            ensure!(
                xml::child(tip, name)
                    .and_then(|node| node.text())
                    .is_none_or(|value| value.trim().is_empty()),
                "tip-change actuator {name} is unsupported"
            );
        }
        let mut waypoints = Vec::new();
        for key in [
            "changer-start-location",
            "changer-mid-location",
            "changer-mid-location-2",
            "changer-end-location",
        ] {
            let pose = xml::location(tip, key)?;
            let initialized = (pose != Pose::default()).then_some(pose);
            if matches!(key, "changer-start-location" | "changer-end-location") {
                ensure!(
                    initialized.is_some(),
                    "missing or uninitialized {key} for tip {tip_id}"
                );
            }
            waypoints.push((key, initialized));
        }
        let mut factors = Vec::new();
        for key in [
            "changer-start-to-mid-speed",
            "changer-mid-to-mid-2-speed",
            "changer-mid-2-to-end-speed",
        ] {
            let factor = if let Some(node) = xml::child(tip, key) {
                node.text()
                    .with_context(|| format!("empty {key}"))?
                    .trim()
                    .parse::<f64>()?
            } else {
                1.0
            };
            ensure!(
                factor.is_finite() && factor > 0.0 && factor <= 1.0,
                "invalid {key}"
            );
            factors.push(factor);
        }
        Ok((waypoints, factors))
    })?;

    let kinematics = Kinematics::load(machine_xml)?;
    let gcode = GcodeConfiguration::load(machine_xml)?;
    let clearance = kinematics.traverse_z(nozzle_id, 0.0)?;
    let mut waypoints = waypoints;
    let mut factors = factors;
    if unload {
        waypoints.reverse();
        factors.reverse();
    }
    let first = waypoints[0].1.context("missing first rack waypoint")?;
    let last = waypoints[3].1.context("missing last rack waypoint")?;
    ensure!(
        first.z_mm < clearance && last.z_mm < clearance,
        "tip changer entry and exit must be below configured Safe Z"
    );

    let mut points = Vec::new();
    let mut append = |waypoint, nozzle_pose, factor, vertical_start| -> Result<()> {
        let mut axes = kinematics.raw_from_nozzle(nozzle_id, nozzle_pose)?;
        ensure!(
            axes.iter().all(|axis| axis.driver_id.is_some()),
            "tip changer needs controller-backed axes"
        );
        if let Some(other_pose) = vertical_start {
            let from = kinematics.raw_from_nozzle(nozzle_id, other_pose)?;
            ensure!(
                axes.len() == from.len()
                    && axes.iter().zip(from).all(|(end, begin)| {
                        end.id == begin.id
                            && (matches!(end.axis_type, AxisType::Z)
                                || (end.coordinate - begin.coordinate).abs() <= 1e-8)
                    }),
                "tip changer vertical motion would change an unrelated axis"
            );
            axes.retain(|axis| matches!(axis.axis_type, AxisType::Z));
            ensure!(
                axes.len() == 1,
                "tip changer requires an independent controller Z axis"
            );
        }
        let requested_feed_mm_per_min = feed_mm_per_min * factor;
        let driver_commands =
            gcode.preview_absolute_move(nozzle_id, &axes, requested_feed_mm_per_min)?;
        ensure!(
            driver_commands.len() == 1,
            "passive tip change preview requires one controller"
        );
        points.push(TipChangePoint {
            waypoint,
            nozzle_pose,
            requested_feed_mm_per_min,
            axes,
            driver_commands,
        });
        Ok(())
    };
    let approach = Pose {
        z_mm: clearance,
        ..first
    };
    let retract = Pose {
        z_mm: clearance,
        ..last
    };
    append("approach-at-safe-z", approach, 1.0, None)?;
    for (index, (name, pose)) in waypoints.into_iter().enumerate() {
        if let Some(pose) = pose {
            // Java selects the rate by the destination even when it skips an
            // optional intermediate waypoint. Preserve the original index.
            append(
                name,
                pose,
                index.checked_sub(1).map_or(1.0, |edge| factors[edge]),
                (index == 0).then_some(approach),
            )?;
        }
    }
    append("retract-to-safe-z", retract, 1.0, Some(last))?;
    Ok(points)
}
