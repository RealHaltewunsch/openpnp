//! ReferenceAutoFeeder.feed and postPick for Boolean actuators.
use std::{collections::HashMap, path::Path};

use super::actuator::{boolean_actuator, unique};
use crate::{
    gcode::GcodeConfiguration,
    routes::BooleanActuation,
    simulation::{Operation, Simulation},
    xml::{self, Element},
};
use anyhow::{Context, Result, ensure};

const CLASS: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";

pub(super) enum Action {
    Feed(BooleanActuation),
    Skip,
    PostPick(BooleanActuation),
}

struct Feeder {
    feed: BooleanActuation,
    post_pick: Option<BooleanActuation>,
    skip_next: bool,
    disabled: bool,
}

impl Feeder {
    fn parse(
        node: Element<'_, '_>,
        machine: Element<'_, '_>,
        head: Element<'_, '_>,
        gcode: &GcodeConfiguration,
    ) -> Result<Self> {
        ensure!(
            !xml::bool_attr(node, "move-before-feed", false)?,
            "move-before-feed is unsupported"
        );
        // Old configurations can override the actuator type during Java migration.
        for key in ["actuator-type", "post-pick-actuator-type"] {
            ensure!(
                matches!(node.attribute(key), None | Some("Boolean")),
                "unsupported legacy {key} for Boolean preview"
            );
        }
        let resolve = |name_key: &str, value_key: &str| -> Result<BooleanActuation> {
            let name = xml::required(node, name_key)?;
            xml::required(node, value_key)?;
            let on = xml::number_attr(node, value_key, 0.0)? != 0.0;
            let owner =
                if xml::elements(head, "actuators").any(|a| a.attribute("name") == Some(name)) {
                    head
                } else {
                    machine
                };
            let [off_action, on_action] = boolean_actuator(owner, name, gcode)?;
            Ok(if on { on_action } else { off_action })
        };
        let feed = resolve("actuator-name", "actuator-value")?;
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
        let mode = node.attribute("feed-options").unwrap_or("Normal");
        ensure!(
            matches!(mode, "Normal" | "Disable" | "SkipNext"),
            "unsupported feed option {mode}"
        );
        Ok(Self {
            feed,
            post_pick,
            skip_next: mode == "SkipNext",
            disabled: mode == "Disable",
        })
    }
}

pub(super) fn plan(
    directory: &Path,
    simulation: &Simulation<'_>,
    gcode: &GcodeConfiguration,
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
            ensure!(
                matches!(simulation.operations.get(index + 1), Some(Operation::Pick { feeder_id: id, .. }) if id == feeder_id),
                "auto-feeder {feeder_id} missing matching pick"
            );
            let action = if feeder.disabled || std::mem::take(&mut feeder.skip_next) {
                Action::Skip
            } else {
                Action::Feed(feeder.feed.clone())
            };
            actions.insert(index, action);
            // ReferencePnpJobProcessor calls postPick after retract even when feed was skipped.
            if let Some(post) = &feeder.post_pick {
                actions.insert(index + 1, Action::PostPick(post.clone()));
            }
        }
        ensure!(
            !feeders.is_empty(),
            "no active ReferenceAutoFeeder in this plan"
        );
        Ok(actions)
    })
}
