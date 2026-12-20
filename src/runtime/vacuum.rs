//! Strict offline subset of ReferenceNozzle.pick/place for a preloaded tip.
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use super::actuator::{boolean_actuator, unique};
use crate::{
    configuration::Configuration,
    gcode::GcodeConfiguration,
    machine::MachineConfiguration,
    model::{
        NozzleTip, ReferenceHead, ReferenceNozzle, VacuumMeasurementMethod, VacuumPumpControl,
    },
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
    if routes.is_empty() {
        return Ok(());
    }

    let mut packages = HashSet::new();
    for op in &plan.operations {
        if let Operation::Pick { part_id, .. } = op {
            packages.insert(
                config
                    .part(part_id)
                    .with_context(|| format!("missing part {part_id}"))?
                    .package_id
                    .as_str(),
            );
        }
    }
    let configuration = Configuration::load(directory)?;
    for package_id in &packages {
        let package = configuration
            .package(package_id)
            .with_context(|| "missing package for vacuum preview")?;
        ensure!(
            package.pick_vacuum_level == 0.0 && package.place_blow_off_level == 0.0,
            "package {package_id} needs analog vacuum or blow-off"
        );
    }

    xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing head")?;
        let pump = shared_pump(head, gcode).context("shared pump configuration")?;
        let mut initial_tips = HashMap::new();
        for nozzle in xml::elements(head, "nozzles") {
            let nozzle = ReferenceNozzle::parse_for_head(nozzle, None)?;
            initial_tips.insert(nozzle.id, nozzle.current_nozzle_tip_id);
        }
        let mut loaded = initial_tips;
        let mut route_tips = HashMap::new();
        for (index, operation) in plan.operations.iter().enumerate() {
            match operation {
                Operation::LoadTip { nozzle_id, tip_id } => {
                    let current = loaded
                        .get_mut(*nozzle_id)
                        .with_context(|| format!("unknown nozzle {nozzle_id}"))?;
                    ensure!(
                        current.is_none(),
                        "vacuum preview requires a bare nozzle {nozzle_id} before loading {tip_id}"
                    );
                    *current = Some((*tip_id).to_owned());
                }
                Operation::UnloadTip { nozzle_id, tip_id } => {
                    ensure!(
                        loaded.get(*nozzle_id).and_then(Option::as_deref) == Some(*tip_id),
                        "vacuum preview unload tip does not match nozzle {nozzle_id}"
                    );
                    loaded.insert((*nozzle_id).to_owned(), None);
                }
                Operation::Pick { nozzle_id, .. } | Operation::Place { nozzle_id, .. } => {
                    let tip_id = loaded
                        .get(*nozzle_id)
                        .and_then(Option::as_deref)
                        .with_context(|| {
                            format!("vacuum preview requires a mounted tip on nozzle {nozzle_id}")
                        })?;
                    route_tips.insert(index, tip_id.to_owned());
                }
                Operation::Feed { .. } => {}
            }
        }
        let mut occupied = HashSet::new();
        let mut valves = HashMap::new();
        for route in routes {
            let nozzle = route.nozzle_id.as_str();
            let tip_id = route_tips
                .get(&route.operation_index)
                .with_context(|| format!("vacuum preview has no mounted tip for {nozzle}"))?;
            let pair = match valves.entry((nozzle, tip_id.as_str())) {
                std::collections::hash_map::Entry::Vacant(slot) => slot.insert(
                    valve(machine, head, nozzle, tip_id, gcode, sensed)
                        .with_context(|| format!("vacuum preview for {nozzle} tip {tip_id}"))?,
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
    let model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
    shared_pump_model(&model, |name| boolean_actuator(head, name, gcode))
}

pub(super) fn shared_pump_model(
    head: &ReferenceHead,
    resolve: impl FnOnce(&str) -> Result<[BooleanActuation; 2]>,
) -> Result<Option<[BooleanActuation; 2]>> {
    match head.vacuum_pump_control {
        VacuumPumpControl::None => return Ok(None),
        VacuumPumpControl::PartOn => (),
        mode => anyhow::bail!("unsupported vacuum-pump-control {:?}", mode.as_str()),
    }
    let Some(name) = head.pump_actuator_name.as_deref() else {
        return Ok(None);
    };
    let mut pump = resolve(name)?;
    pump[1].dwell_ms = u32::try_from(head.pump_on_wait_milliseconds)
        .context("invalid pump-on-wait-milliseconds")?;
    Ok(Some(pump))
}

fn method_name(method: VacuumMeasurementMethod) -> &'static str {
    match method {
        VacuumMeasurementMethod::None => "None",
        VacuumMeasurementMethod::Absolute => "Absolute",
        VacuumMeasurementMethod::Difference => "Difference",
    }
}

fn valve(
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    nozzle_id: &str,
    tip_id: &str,
    gcode: &GcodeConfiguration,
    sensed: bool,
) -> Result<[BooleanActuation; 2]> {
    let nozzle_node = unique(head, "nozzles", "id", nozzle_id)?;
    let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, None)?;
    ensure!(
        nozzle.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzle"),
        "unsupported nozzle class"
    );
    let tip_node = unique(machine, "nozzle-tips", "id", tip_id)?;
    let tip = NozzleTip::parse(tip_node)?;
    ensure!(
        tip.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzleTip"),
        "unsupported nozzle tip class"
    );
    ensure!(
        tip.place_blow_off_level == 0.0,
        "tip {tip_id} needs blow-off"
    );
    let expected = if sensed {
        VacuumMeasurementMethod::Absolute
    } else {
        VacuumMeasurementMethod::None
    };
    ensure!(
        tip.method_part_on == expected,
        "tip {tip_id} requires explicit method-part-on {}",
        method_name(expected)
    );
    let allowed_part_off = tip.method_part_off == expected
        || (sensed && tip.method_part_off == VacuumMeasurementMethod::None);
    ensure!(
        allowed_part_off,
        "tip {tip_id} requires explicit method-part-off {}{}",
        method_name(expected),
        if sensed { " or None" } else { "" }
    );

    ensure!(
        nozzle_node
            .children()
            .filter(|n| n.has_tag_name("vacuum-actuator-name"))
            .count()
            <= 1,
        "ambiguous vacuum-actuator-name"
    );
    let name = nozzle
        .vacuum_actuator_name
        .as_deref()
        .context("missing vacuum-actuator-name")?;
    let mut pair = boolean_actuator(head, name, gcode)?;
    let dwell = |milliseconds: i32| -> Result<u32> {
        u32::try_from(milliseconds).context("invalid dwell time")
    };
    for action in &mut pair {
        let nozzle_dwell = if action.on {
            nozzle.pick_dwell_milliseconds
        } else {
            nozzle.place_dwell_milliseconds
        };
        let tip_dwell = if action.on {
            tip.pick_dwell_milliseconds
        } else {
            tip.place_dwell_milliseconds
        };
        action.dwell_ms = dwell(nozzle_dwell)?
            .checked_add(dwell(tip_dwell)?)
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
