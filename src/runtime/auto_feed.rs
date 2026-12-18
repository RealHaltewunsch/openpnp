//! ReferenceAutoFeeder.feed and postPick for Boolean actuators.
use std::{collections::HashMap, path::Path};

use super::actuator::{boolean_actuator, unique};
use crate::{
    gcode::GcodeConfiguration,
    geometry::Pose,
    motion::Kinematics,
    routes::{BooleanActuation, RoutePreview},
    simulation::{Operation, Simulation},
    xml::{self, Element},
};
use anyhow::{Context, Result, ensure};

const CLASS: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";

pub(super) enum Action {
    Feed {
        command: BooleanActuation,
        approach_index: Option<usize>,
    },
    Skip,
    PostPick(BooleanActuation),
}

struct Feeder {
    feed: Option<BooleanActuation>,
    move_before_feed: Option<Pose>,
    post_pick: Option<BooleanActuation>,
    skip_next: bool,
}

impl Feeder {
    fn parse(
        node: Element<'_, '_>,
        machine: Element<'_, '_>,
        head: Element<'_, '_>,
        gcode: &GcodeConfiguration,
    ) -> Result<Self> {
        let mode = node.attribute("feed-options").unwrap_or("Normal");
        ensure!(
            matches!(mode, "Normal" | "Disable" | "SkipNext"),
            "unsupported feed option {mode}"
        );
        let move_before_feed = if xml::bool_attr(node, "move-before-feed", false)? {
            let location =
                xml::child(node, "location").context("move-before-feed needs a location")?;
            for axis in ["x", "y", "z"] {
                xml::required(location, axis)?;
            }
            Some(xml::location(node, "location")?)
        } else {
            None
        };
        // Old configurations can override the actuator type during Java migration.
        for key in ["actuator-type", "post-pick-actuator-type"] {
            ensure!(
                matches!(node.attribute(key), None | Some("Boolean")),
                "unsupported legacy {key} for Boolean preview"
            );
        }
        let resolve = |name_key: &str, value_key: &str| -> Result<BooleanActuation> {
            let name = xml::required(node, name_key)?;
            // The optional Java double fields default to zero.
            let on = xml::number_attr(node, value_key, 0.0)? != 0.0;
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
            let [off_action, on_action] = boolean_actuator(owner, name, gcode)?;
            Ok(if on { on_action } else { off_action })
        };
        let feed = (mode != "Disable")
            .then(|| resolve("actuator-name", "actuator-value"))
            .transpose()?;
        let post_pick = if node
            .attribute("post-pick-actuator-name")
            .is_some_and(|s| !s.trim().is_empty())
        {
            Some(resolve(
                "post-pick-actuator-name",
                "post-pick-actuator-value",
            )?)
        } else {
            ensure!(
                xml::number_attr(node, "post-pick-actuator-value", 0.0)? == 0.0,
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

// ReferenceAutoFeeder requests its saved X/Y/rotation with Z unspecified.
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
    allow_no_auto_feeders: bool,
) -> Result<HashMap<usize, Action>> {
    xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing head")?;
        let mut actions = HashMap::new();
        let mut feeders = HashMap::new();
        for (index, operation) in simulation.operations.iter().enumerate() {
            let Operation::Feed { feeder_id, .. } = operation else {
                continue;
            };
            let feeder = match feeders.entry(*feeder_id) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let node = unique(machine, "feeders", "id", feeder_id)?;
                    if node.attribute("class") != Some(CLASS) {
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
            allow_no_auto_feeders || !feeders.is_empty(),
            "no active ReferenceAutoFeeder in this plan"
        );
        Ok(actions)
    })
}
