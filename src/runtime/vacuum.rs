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
        ensure!(
            text(head, "pump-actuator-name").is_none(),
            "shared pump control is unsupported"
        );
        let mut valves = HashMap::new();
        for route in routes {
            let nozzle = route.nozzle_id.as_str();
            let pair = match valves.entry(nozzle) {
                std::collections::hash_map::Entry::Vacant(slot) => slot.insert(
                    valve(machine, head, nozzle, gcode)
                        .with_context(|| format!("vacuum preview for {nozzle}"))?,
                ),
                std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            };
            let on = matches!(
                plan.operations[route.operation_index],
                Operation::Pick { .. }
            );
            route.vacuum = Some(pair[usize::from(on)].clone());
        }
        Ok(())
    })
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
    for method in ["method-part-on", "method-part-off"] {
        ensure!(
            text(tip, method) == Some("None"),
            "tip {tip_id} requires explicit {method} None for an unsensed valve"
        );
    }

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
