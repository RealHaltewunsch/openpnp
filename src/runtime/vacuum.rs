//! Strict offline subset of ReferenceNozzle.pick/place for a preloaded tip.
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use super::actuator::{boolean_actuator, unique};
use crate::{
    gcode::GcodeConfiguration,
    machine::MachineConfiguration,
    routes::{BooleanActuation, RoutePreview},
    simulation::{Operation, Simulation},
    xml::{self, Element},
};
use anyhow::{Context, Result, ensure};

pub(super) fn attach(
    directory: &Path,
    plan: &Simulation<'_>,
    config: &MachineConfiguration,
    gcode: &GcodeConfiguration,
    routes: &mut [RoutePreview],
    sensed: bool,
) -> Result<()> {
    ensure!(
        plan.tip_changes == 0,
        "vacuum preview requires preloaded tips"
    );
    if routes.is_empty() {
        return Ok(());
    }

    let mut packages = HashSet::new();
    for op in &plan.operations {
        if let Operation::Pick { part_id, .. } = op {
            packages.insert(config.parts[*part_id].package_id.as_str());
        }
    }
    xml::read(
        &directory.join("packages.xml"),
        "openpnp-packages",
        |root| {
            for package in root.children().filter(|n| n.has_tag_name("package")) {
                let id = xml::required(package, "id")?;
                if packages.remove(id) {
                    ensure!(
                        xml::number_attr(package, "pick-vacuum-level", 0.0)? == 0.0
                            && xml::number_attr(package, "place-blow-off-level", 0.0)? == 0.0,
                        "package {id} needs analog vacuum or blow-off"
                    );
                }
            }
            ensure!(packages.is_empty(), "missing package for vacuum preview");
            Ok(())
        },
    )?;

    xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing head")?;
        let pump = shared_pump(head, gcode).context("shared pump configuration")?;
        let mut occupied = HashSet::new();
        let mut valves = HashMap::new();
        for route in routes {
            let nozzle = route.nozzle_id.as_str();
            let pair = match valves.entry(nozzle) {
                std::collections::hash_map::Entry::Vacant(slot) => slot.insert(
                    valve(machine, head, nozzle, gcode, sensed)
                        .with_context(|| format!("vacuum preview for {nozzle}"))?,
                ),
                std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            };
            let on = matches!(
                plan.operations[route.operation_index],
                Operation::Pick { .. }
            );
            let mut valve = pair[usize::from(on)].clone();
            if let Some(commands) = &pump {
                if pump_transition(&mut occupied, nozzle, on)? {
                    let mut action = commands[usize::from(on)].clone();
                    // ReferenceNozzle.place waits after both the valve and pump are off.
                    if !on {
                        action.dwell_ms = std::mem::take(&mut valve.dwell_ms);
                    }
                    route.pump = Some(action);
                }
            }
            route.vacuum = Some(valve);
        }
        ensure!(
            occupied.is_empty(),
            "pump preview ended with an occupied nozzle"
        );
        Ok(())
    })
}

// AbstractHead.PartOn switches only for the first pick and last release.
fn pump_transition<'a>(occupied: &mut HashSet<&'a str>, nozzle: &'a str, on: bool) -> Result<bool> {
    if on {
        ensure!(
            occupied.insert(nozzle),
            "nozzle {nozzle} already carries a part"
        );
        Ok(occupied.len() == 1)
    } else {
        ensure!(
            occupied.remove(nozzle),
            "nozzle {nozzle} has no part to release"
        );
        Ok(occupied.is_empty())
    }
}

pub(super) fn shared_pump(
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
) -> Result<Option<[BooleanActuation; 2]>> {
    ensure!(
        head.children()
            .filter(|n| n.has_tag_name("pump-actuator-name"))
            .count()
            <= 1,
        "ambiguous pump-actuator-name"
    );
    let Some(name) = text(head, "pump-actuator-name") else {
        return Ok(None);
    };
    match head.attribute("vacuum-pump-control").unwrap_or("PartOn") {
        "None" => return Ok(None),
        "PartOn" => (),
        mode => anyhow::bail!("unsupported vacuum-pump-control {mode:?}"),
    }
    let mut pump = boolean_actuator(head, name, gcode)?;
    pump[1].dwell_ms = head
        .attribute("pump-on-wait-milliseconds")
        .unwrap_or("0")
        .parse::<i32>()
        .ok()
        .and_then(|wait| u32::try_from(wait).ok())
        .context("invalid pump-on-wait-milliseconds")?;
    Ok(Some(pump))
}

fn text<'a>(node: Element<'a, '_>, field: &str) -> Option<&'a str> {
    xml::child(node, field)?
        .text()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn valve(
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    nozzle_id: &str,
    gcode: &GcodeConfiguration,
    sensed: bool,
) -> Result<[BooleanActuation; 2]> {
    let nozzle = unique(head, "nozzles", "id", nozzle_id)?;
    ensure!(
        nozzle.attribute("class") == Some("org.openpnp.machine.reference.ReferenceNozzle"),
        "unsupported nozzle class"
    );
    let tip_id = xml::required(nozzle, "current-nozzle-tip-id")?;
    let tip = unique(machine, "nozzle-tips", "id", tip_id)?;
    ensure!(
        tip.attribute("class") == Some("org.openpnp.machine.reference.ReferenceNozzleTip"),
        "unsupported nozzle tip class"
    );
    ensure!(
        xml::number_attr(tip, "place-blow-off-level", 0.0)? == 0.0,
        "tip {tip_id} needs blow-off"
    );
    let expected = if sensed { "Absolute" } else { "None" };
    ensure!(
        text(tip, "method-part-on") == Some(expected),
        "tip {tip_id} requires explicit method-part-on {expected}"
    );
    let part_off = text(tip, "method-part-off");
    ensure!(
        part_off == Some(expected) || (sensed && part_off == Some("None")),
        "tip {tip_id} requires explicit method-part-off {expected}{}",
        if sensed { " or None" } else { "" }
    );

    ensure!(
        nozzle
            .children()
            .filter(|n| n.has_tag_name("vacuum-actuator-name"))
            .count()
            <= 1,
        "ambiguous vacuum-actuator-name"
    );
    let name = text(nozzle, "vacuum-actuator-name").context("missing vacuum-actuator-name")?;
    let mut pair = boolean_actuator(head, name, gcode)?;
    for action in &mut pair {
        let key = if action.on {
            "pick-dwell-milliseconds"
        } else {
            "place-dwell-milliseconds"
        };
        let dwell = |node: Element<'_, '_>| {
            node.attribute(key)
                .unwrap_or("0")
                .parse::<u32>()
                .context("invalid dwell time")
        };
        action.dwell_ms = dwell(nozzle)?
            .checked_add(dwell(tip)?)
            .context("dwell time overflow")?;
    }
    Ok(pair)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_stays_on_while_either_nozzle_carries_a_part() {
        let mut occupied = HashSet::new();
        assert!(pump_transition(&mut occupied, "N1", true).unwrap());
        assert!(pump_transition(&mut occupied, "N1", true).is_err());
        assert!(!pump_transition(&mut occupied, "N2", true).unwrap());
        assert!(!pump_transition(&mut occupied, "N1", false).unwrap());
        assert!(pump_transition(&mut occupied, "N1", false).is_err());
        assert!(pump_transition(&mut occupied, "N2", false).unwrap());
    }
}
