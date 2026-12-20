//! Fixed-position feeder actuation and post-pick commands.
use std::{collections::HashMap, path::Path};

use super::actuator::{boolean_actuator_node, numeric_actuator_node, unique};
use crate::{
    feeder::{
        AUTO_FEEDER, AutoFeeder, DRAG_FEEDER, LEVER_FEEDER, PUSH_PULL_FEEDER, PushPullFeeder,
        SLOT_AUTO_FEEDER, SLOT_SCHULTZ_FEEDER, SchultzFeeder, preview_drag_feed_for_node,
        preview_lever_feed_for_node, slot_assignment, slot_pick_pose,
    },
    gcode::GcodeConfiguration,
    geometry::Pose,
    motion::Kinematics,
    routes::{FeederActuation, NumericActuation, RoutePreview},
    simulation::{Operation, Simulation},
    xml::{self, Element},
};
use anyhow::{Context, Result, ensure};

pub(super) const SCHULTZ_FEEDER: &str = "org.openpnp.machine.reference.feeder.SchultzFeeder";

pub(super) enum Action {
    Feed {
        command: FeederActuation,
        approach_index: Option<usize>,
    },
    Skip,
    PostPick(FeederActuation),
}

struct Feeder {
    feed: Option<FeederActuation>,
    move_before_feed: Option<Pose>,
    post_pick: Option<FeederActuation>,
    skip_next: bool,
}

impl Feeder {
    fn parse(
        node: Element<'_, '_>,
        machine: Element<'_, '_>,
        head: Element<'_, '_>,
        gcode: &GcodeConfiguration,
    ) -> Result<Self> {
        let class = node.attribute("class");
        let schultz = matches!(class, Some(SCHULTZ_FEEDER | SLOT_SCHULTZ_FEEDER));
        let slot = matches!(class, Some(SLOT_AUTO_FEEDER | SLOT_SCHULTZ_FEEDER));
        if matches!(class, Some(AUTO_FEEDER | SLOT_AUTO_FEEDER)) {
            AutoFeeder::parse(node, node.attribute("id").unwrap_or("?"))
                .context("validating ReferenceAutoFeeder")?;
        }
        if schultz {
            SchultzFeeder::parse(node, node.attribute("id").unwrap_or("?"))
                .context("validating SchultzFeeder")?;
        }
        let mode = node.attribute("feed-options").unwrap_or("Normal");
        ensure!(
            mode == "Normal" || (!schultz && matches!(mode, "Disable" | "SkipNext")),
            "unsupported feed option {mode}"
        );
        // SchultzFeeder always approaches its saved pick location at Safe Z.
        let move_before_feed = if schultz || xml::bool_attr(node, "move-before-feed", false)? {
            let location =
                xml::child(node, "location").context("move-before-feed needs a location")?;
            for axis in ["x", "y", "z"] {
                xml::required(location, axis)?;
            }
            if slot {
                let assignment =
                    slot_assignment(machine, node)?.context("no feeder loaded in slot")?;
                Some(slot_pick_pose(node, assignment)?)
            } else {
                Some(xml::location(node, "location")?)
            }
        } else {
            None
        };
        let resolve = |name_key: &str,
                       value_key: &str,
                       type_key: &str|
         -> Result<FeederActuation> {
            let name = xml::required(node, name_key)?;
            // The optional Java double fields default to zero.
            let value = xml::number_attr(node, value_key, 0.0)?;
            let owner =
                if xml::elements(head, "actuators").any(|a| a.attribute("name") == Some(name)) {
                    // Feed-only previews must also honor the head's reserved outputs.
                    let assigned = |node: Element<'_, '_>, field| {
                        xml::child(node, field)
                            .and_then(|n| n.text())
                            .is_some_and(|text| text.trim() == name)
                    };
                    ensure!(
                        !assigned(head, "pump-actuator-name")
                            || head.attribute("vacuum-pump-control") == Some("None"),
                        "actuator {name} assigned to both feeder and pump"
                    );
                    for nozzle in xml::elements(head, "nozzles") {
                        ensure!(
                            !assigned(nozzle, "vacuum-actuator-name"),
                            "actuator {name} assigned to both feeder and vacuum valve"
                        );
                        ensure!(
                            !assigned(nozzle, "blow-off-actuator-name")
                                && !assigned(nozzle, "vacuum-sense-actuator-name"),
                            "actuator {name} assigned to both feeder and nozzle"
                        );
                    }
                    head
                } else {
                    machine
                };
            let actuator = unique(owner, "actuators", "name", name)?;
            let value_type = xml::required(actuator, "value-type")?;
            ensure!(
                !schultz || value_type == "Double",
                "SchultzFeeder requires a Double actuator, got {value_type} for {name}"
            );
            ensure!(
                node.attribute(type_key)
                    .is_none_or(|legacy| legacy == value_type),
                "unsupported legacy {type_key} would change the saved value type of actuator {name}"
            );
            match value_type {
                "Boolean" => {
                    let [off, on] = boolean_actuator_node(owner, actuator, gcode)?;
                    Ok(FeederActuation::Boolean(if value != 0.0 {
                        on
                    } else {
                        off
                    }))
                }
                "Double" => Ok(FeederActuation::Numeric(numeric_actuator_node(
                    owner, actuator, value, gcode,
                )?)),
                _ => anyhow::bail!("unsupported feeder actuator value type {value_type}"),
            }
        };
        let feed = (mode != "Disable")
            .then(|| resolve("actuator-name", "actuator-value", "actuator-type"))
            .transpose()?;
        let post_pick = if node
            .attribute("post-pick-actuator-name")
            .is_some_and(|s| !s.trim().is_empty())
        {
            Some(resolve(
                "post-pick-actuator-name",
                if schultz {
                    "actuator-value"
                } else {
                    "post-pick-actuator-value"
                },
                "post-pick-actuator-type",
            )?)
        } else {
            ensure!(
                schultz || xml::number_attr(node, "post-pick-actuator-value", 0.0)? == 0.0,
                "missing post-pick-actuator-name"
            );
            None
        };
        Ok(Self {
            feed,
            move_before_feed,
            post_pick,
            skip_next: mode == "SkipNext",
        })
    }
}

// Both supported actuator feeders request their saved X/Y/rotation with Z unspecified.
// Only reuse the pick approach if the unloaded traverse pose and its controller
// coordinates actually represent that request.
fn checked_approach(
    routes: &[RoutePreview],
    pick_index: usize,
    nozzle_id: &str,
    location: Pose,
    head: Element<'_, '_>,
    kinematics: &Kinematics,
) -> Result<usize> {
    let nozzle = unique(head, "nozzles", "id", nozzle_id)?;
    ensure!(
        nozzle.attribute("class") == Some("org.openpnp.machine.reference.ReferenceNozzle"),
        "move-before-feed requires a ReferenceNozzle"
    );
    let index = routes
        .binary_search_by_key(&pick_index, |route| route.operation_index)
        .ok()
        .context("move-before-feed has no matching pick route")?;
    let route = &routes[index];
    let expected = Pose {
        z_mm: kinematics.traverse_z(nozzle_id, 0.0)?,
        ..location
    };
    ensure!(
        route.nozzle_id == nozzle_id
            && route.contact.nozzle_pose == location
            && route.approach.nozzle_pose == expected,
        "move-before-feed route differs from feeder location"
    );
    ensure!(
        expected.z_mm > location.z_mm,
        "move-before-feed requires Safe Z above the pick location"
    );
    let axes = &route.approach.axes;
    for axis in ["X", "Y", "Z"] {
        ensure!(
            axes.iter()
                .any(|a| a.driver_id.is_some() && a.axis_type.variable() == axis),
            "move-before-feed requires a controller {axis} axis"
        );
    }
    let actual = kinematics.nozzle_pose_from_raw(nozzle_id, axes)?;
    // The job processor prepares the rotation mode before calling feed.
    let expected_rotation = expected.rotation_deg - route.rotation_offset_deg;
    ensure!(
        (actual.x_mm - expected.x_mm).abs() < 1e-6
            && (actual.y_mm - expected.y_mm).abs() < 1e-6
            && (actual.z_mm - expected.z_mm).abs() < 1e-6
            && (actual.rotation_deg - expected_rotation).abs() < 1e-6,
        "move-before-feed controller axes do not reproduce the requested pose"
    );
    Ok(index)
}

pub(super) fn plan(
    directory: &Path,
    simulation: &Simulation<'_>,
    gcode: &GcodeConfiguration,
    kinematics: &Kinematics,
    routes: &[RoutePreview],
    feed_mm_per_min: f64,
    allow_no_auto_feeders: bool,
) -> Result<HashMap<usize, Action>> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "feed rate must be finite and positive"
    );
    xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing head")?;
        let mut actions = HashMap::new();
        let mut feeders = HashMap::new();
        let mut actuator_counts: HashMap<&str, u64> = HashMap::new();
        let mut previewed_push_pull = 0usize;
        for (index, operation) in simulation.operations.iter().enumerate() {
            let Operation::Feed { feeder_id, .. } = operation else {
                continue;
            };
            let node = unique(machine, "feeders", "id", feeder_id)?;
            let feeder_class = node.attribute("class");
            if feeder_class == Some(PUSH_PULL_FEEDER) {
                if allow_no_auto_feeders {
                    anyhow::bail!(
                        "live ReferencePushPullFeeder {feeder_id} feed is unsupported; use the offline preview"
                    );
                }
                PushPullFeeder::parse(node, feeder_id)
                    .with_context(|| format!("push-pull feeder {feeder_id}"))?;
                ensure_matching_pick(simulation, index, feeder_id)?;
                previewed_push_pull += 1;
                continue;
            }
            if matches!(feeder_class, Some(DRAG_FEEDER | LEVER_FEEDER)) {
                let lever = feeder_class == Some(LEVER_FEEDER);
                let kind = if lever { "lever" } else { "drag" };
                let class_name = if lever {
                    "ReferenceLeverFeeder"
                } else {
                    "ReferenceDragFeeder"
                };
                if allow_no_auto_feeders {
                    anyhow::bail!(
                        "live {class_name} {feeder_id} feed is unsupported; use the offline preview"
                    );
                }
                ensure_matching_pick(simulation, index, feeder_id)?;
                let feed_number = actuator_counts.entry(feeder_id).or_insert(0);
                *feed_number += 1;
                let preview = if lever {
                    preview_lever_feed_for_node(
                        feeder_id,
                        node,
                        machine,
                        head,
                        gcode,
                        feed_mm_per_min,
                        *feed_number,
                    )
                } else {
                    preview_drag_feed_for_node(
                        feeder_id,
                        node,
                        machine,
                        head,
                        gcode,
                        feed_mm_per_min,
                        *feed_number,
                    )
                }
                .with_context(|| format!("{kind} feeder {feeder_id}"))?;
                let action = if preview.skipped {
                    Action::Skip
                } else {
                    let mut driver_id: Option<String> = None;
                    let mut commands = Vec::new();
                    for step in &preview.steps {
                        let (step_driver, step_commands) = match step {
                            crate::feeder::DragFeedStep::Move {
                                driver_id,
                                commands,
                                ..
                            }
                            | crate::feeder::DragFeedStep::Actuate {
                                driver_id,
                                commands,
                                ..
                            } => (driver_id, commands),
                        };
                        match &driver_id {
                            Some(existing) => ensure!(
                                existing == step_driver,
                                "{kind} feeder {feeder_id} actuators must share one driver for offline preview"
                            ),
                            None => driver_id = Some(step_driver.clone()),
                        }
                        commands.extend(step_commands.iter().cloned());
                    }
                    let driver_id = driver_id
                        .with_context(|| format!("{kind} feeder preview has no commands"))?;
                    ensure!(
                        !commands.is_empty(),
                        "{kind} feeder {feeder_id} preview has no commands"
                    );
                    Action::Feed {
                        command: FeederActuation::Numeric(NumericActuation {
                            driver_id,
                            actuator_id: preview.actuator_id,
                            value: 0.0,
                            commands,
                        }),
                        approach_index: None,
                    }
                };
                actions.insert(index, action);
                continue;
            }
            let feeder = match feeders.entry(*feeder_id) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    if !matches!(
                        node.attribute("class"),
                        Some(AUTO_FEEDER | SCHULTZ_FEEDER | SLOT_AUTO_FEEDER | SLOT_SCHULTZ_FEEDER)
                    ) {
                        continue;
                    }
                    slot.insert(
                        Feeder::parse(node, machine, head, gcode)
                            .with_context(|| format!("auto-feeder {feeder_id}"))?,
                    )
                }
                std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            };
            let Some(Operation::Pick {
                feeder_id: id,
                nozzle_id,
                ..
            }) = simulation.operations.get(index + 1)
            else {
                anyhow::bail!("auto-feeder {feeder_id} missing matching pick");
            };
            ensure!(
                id == feeder_id,
                "auto-feeder {feeder_id} followed by pick from {id}"
            );
            let action = if let Some(command) = feeder
                .feed
                .as_ref()
                .filter(|_| !std::mem::take(&mut feeder.skip_next))
            {
                let approach_index = feeder
                    .move_before_feed
                    .map(|location| {
                        checked_approach(routes, index + 1, nozzle_id, location, head, kinematics)
                    })
                    .transpose()
                    .with_context(|| format!("auto-feeder {feeder_id}"))?;
                Action::Feed {
                    command: command.clone(),
                    approach_index,
                }
            } else {
                Action::Skip
            };
            actions.insert(index, action);
            // ReferencePnpJobProcessor calls postPick after retract even when feed was skipped.
            if let Some(post) = &feeder.post_pick {
                actions.insert(index + 1, Action::PostPick(post.clone()));
            }
        }
        ensure!(
            allow_no_auto_feeders
                || !feeders.is_empty()
                || !actuator_counts.is_empty()
                || previewed_push_pull > 0,
            "no active ReferenceAutoFeeder in this plan"
        );
        Ok(actions)
    })
}

fn ensure_matching_pick(simulation: &Simulation<'_>, index: usize, feeder_id: &str) -> Result<()> {
    let Some(Operation::Pick { feeder_id: id, .. }) = simulation.operations.get(index + 1) else {
        anyhow::bail!("auto-feeder {feeder_id} missing matching pick");
    };
    ensure!(
        *id == feeder_id,
        "auto-feeder {feeder_id} followed by pick from {id}"
    );
    Ok(())
}
