//! Fixed-position feeder actuation and post-pick commands.
use std::{collections::HashMap, path::Path};

use super::actuator::{
    boolean_actuation, checked_actuator, numeric_actuation, string_actuation, unique,
};
use crate::{
    feeder::{
        AUTO_FEEDER, AutoFeeder, DRAG_FEEDER, FeedOptions, LEVER_FEEDER, PHOTON_FEEDER,
        PUSH_PULL_FEEDER, PhotonFeeder, PushPullFeeder, RAPID_FEEDER, RapidFeeder,
        SLOT_AUTO_FEEDER, SLOT_SCHULTZ_FEEDER, SchultzFeeder, preview_drag_feed_for_node,
        preview_lever_feed_for_node, preview_push_pull_feed_for_node, slot_assignment,
        slot_pick_pose,
    },
    gcode::GcodeConfiguration,
    geometry::Pose,
    model::{ReferenceActuator, ReferenceHead, ReferenceNozzle, VacuumPumpControl},
    motion::Kinematics,
    routes::{FeederActuation, NumericActuation, PhotonActuation, RoutePreview},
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
    /// Live drag/lever feeder motion and actuator steps. Offline previews keep
    /// the combined numeric `Feed` representation instead.
    FeedSteps {
        preview: crate::feeder::DragFeedPreview,
    },
    Photon {
        action: PhotonActuation,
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
        let auto = if matches!(class, Some(AUTO_FEEDER | SLOT_AUTO_FEEDER)) {
            Some(
                AutoFeeder::parse(node, node.attribute("id").unwrap_or("?"))
                    .context("validating ReferenceAutoFeeder")?,
            )
        } else {
            None
        };
        let schultz_model = if schultz {
            Some(
                SchultzFeeder::parse(node, node.attribute("id").unwrap_or("?"))
                    .context("validating SchultzFeeder")?,
            )
        } else {
            None
        };
        let rapid_model = if matches!(class, Some(RAPID_FEEDER)) {
            Some(
                RapidFeeder::parse(node, node.attribute("id").unwrap_or("?"))
                    .context("validating RapidFeeder")?,
            )
        } else {
            None
        };
        let mode = if rapid_model.is_some() {
            FeedOptions::Normal
        } else {
            match (&auto, &schultz_model) {
                (Some(auto), _) => auto.feed_options,
                (_, Some(schultz)) => schultz.feed_options,
                _ => anyhow::bail!("unsupported auto-feeder class {class:?}"),
            }
        };
        ensure!(
            mode == FeedOptions::Normal
                || (!schultz && matches!(mode, FeedOptions::Disable | FeedOptions::SkipNext)),
            "unsupported feed option {}",
            mode.as_str()
        );
        let move_before_feed_configured = auto.as_ref().is_some_and(|auto| auto.move_before_feed);
        // SchultzFeeder always approaches its saved pick location at Safe Z.
        let move_before_feed = if schultz || move_before_feed_configured {
            crate::feeder::require_location_axes(node, "move-before-feed needs a location")?;
            let location = auto
                .as_ref()
                .and_then(|auto| auto.location)
                .or_else(|| schultz_model.as_ref().and_then(|schultz| schultz.location))
                .context("move-before-feed needs a location")?;
            if slot {
                let assignment =
                    slot_assignment(machine, node)?.context("no feeder loaded in slot")?;
                Some(slot_pick_pose(node, assignment)?)
            } else {
                Some(location)
            }
        } else {
            None
        };
        let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
        let head_actuators = xml::elements(head, "actuators")
            .map(|node| ReferenceActuator::parse_with_head(node, Some(head_model.id.clone())))
            .collect::<Result<Vec<_>>>()?;
        let nozzle_models = xml::elements(head, "nozzles")
            .map(|node| ReferenceNozzle::parse_for_head(node, Some(head_model.id.clone())))
            .collect::<Result<Vec<_>>>()?;
        if let Some(rapid) = &rapid_model {
            let name = "RAPIDFEEDER";
            let owner = if head_actuators
                .iter()
                .any(|actuator| actuator.name.as_deref() == Some(name))
            {
                ensure!(
                    head_model.pump_actuator_name.as_deref() != Some(name)
                        || head_model.vacuum_pump_control == VacuumPumpControl::None,
                    "actuator {name} assigned to both feeder and pump"
                );
                for nozzle in &nozzle_models {
                    ensure!(
                        nozzle.vacuum_actuator_name.as_deref() != Some(name),
                        "actuator {name} assigned to both feeder and vacuum valve"
                    );
                    ensure!(
                        nozzle.blow_off_actuator_name.as_deref() != Some(name)
                            && nozzle.vacuum_sense_actuator_name.as_deref() != Some(name),
                        "actuator {name} assigned to both feeder and nozzle"
                    );
                }
                head
            } else {
                machine
            };
            let mut matches = xml::elements(owner, "actuators")
                .filter(|actuator| actuator.attribute("name") == Some(name));
            let actuator_node = match matches.next() {
                Some(node) => {
                    ensure!(
                        matches.next().is_none(),
                        "ambiguous actuators entry with name {name:?}"
                    );
                    node
                }
                None => anyhow::bail!("Feed failed. Unable to find an actuator named {name}"),
            };
            let actuator = checked_actuator(owner, actuator_node)
                .with_context(|| format!("rapid feeder {}", node.attribute("id").unwrap_or("?")))?;
            let feed = string_actuation(&actuator, &rapid.actuator_value(), gcode)
                .with_context(|| format!("rapid feeder actuator {name:?}"))?;
            return Ok(Self {
                feed: Some(FeederActuation::String(feed)),
                move_before_feed: None,
                post_pick: None,
                skip_next: false,
            });
        }
        let resolve = |name: &str,
                       value: f64,
                       legacy: Option<(&str, &str)>|
         -> Result<FeederActuation> {
            let owner = if head_actuators
                .iter()
                .any(|actuator| actuator.name.as_deref() == Some(name))
            {
                // Feed-only previews must also honor the head's reserved outputs.
                ensure!(
                    head_model.pump_actuator_name.as_deref() != Some(name)
                        || head_model.vacuum_pump_control == VacuumPumpControl::None,
                    "actuator {name} assigned to both feeder and pump"
                );
                for nozzle in &nozzle_models {
                    ensure!(
                        nozzle.vacuum_actuator_name.as_deref() != Some(name),
                        "actuator {name} assigned to both feeder and vacuum valve"
                    );
                    ensure!(
                        nozzle.blow_off_actuator_name.as_deref() != Some(name)
                            && nozzle.vacuum_sense_actuator_name.as_deref() != Some(name),
                        "actuator {name} assigned to both feeder and nozzle"
                    );
                }
                head
            } else {
                machine
            };
            let actuator_node = unique(owner, "actuators", "name", name)?;
            let actuator = checked_actuator(owner, actuator_node)?;
            let value_type = actuator.value_type.as_str();
            ensure!(
                !schultz || value_type == "Double",
                "SchultzFeeder requires a Double actuator, got {value_type} for {name}"
            );
            if let Some((legacy_type, legacy_key)) = legacy {
                ensure!(
                    legacy_type == value_type,
                    "unsupported legacy {legacy_key} would change the saved value type of actuator {name}"
                );
            }
            match value_type {
                "Boolean" => {
                    let [off, on] = boolean_actuation(&actuator, gcode)?;
                    Ok(FeederActuation::Boolean(if value != 0.0 {
                        on
                    } else {
                        off
                    }))
                }
                "Double" => Ok(FeederActuation::Numeric(numeric_actuation(
                    &actuator, value, gcode,
                )?)),
                "Profile" => {
                    let [off, on] = boolean_actuation(&actuator, gcode)?;
                    Ok(FeederActuation::Boolean(if value != 0.0 {
                        on
                    } else {
                        off
                    }))
                }
                _ => anyhow::bail!("unsupported feeder actuator value type {value_type}"),
            }
        };
        let (feed_name, feed_value, feed_legacy) = if let Some(auto) = &auto {
            (
                auto.actuator_name.as_deref(),
                auto.actuator_value,
                auto.legacy_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "actuator-type")),
            )
        } else if let Some(schultz) = &schultz_model {
            (
                schultz.actuator_name.as_deref(),
                schultz.actuator_value,
                schultz
                    .legacy_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "actuator-type")),
            )
        } else {
            (None, 0.0, None)
        };
        let feed = if mode != FeedOptions::Disable {
            let name = feed_name
                .with_context(|| format!("<{}> requires actuator-name", node.tag_name().name()))?;
            Some(resolve(name, feed_value, feed_legacy)?)
        } else {
            None
        };
        let (post_name, post_value, post_legacy) = if let Some(auto) = &auto {
            (
                auto.post_pick_actuator_name.as_deref(),
                auto.post_pick_actuator_value,
                auto.legacy_post_pick_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "post-pick-actuator-type")),
            )
        } else if let Some(schultz) = &schultz_model {
            (
                schultz.post_pick_actuator_name.as_deref(),
                schultz.actuator_value,
                schultz
                    .legacy_post_pick_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "post-pick-actuator-type")),
            )
        } else {
            (None, 0.0, None)
        };
        let post_pick = if let Some(name) = post_name {
            Some(resolve(name, post_value, post_legacy)?)
        } else {
            ensure!(
                schultz || post_value == 0.0,
                "missing post-pick-actuator-name"
            );
            None
        };
        Ok(Self {
            feed,
            move_before_feed,
            post_pick,
            skip_next: mode == FeedOptions::SkipNext,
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
    let nozzle_node = unique(head, "nozzles", "id", nozzle_id)?;
    let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, None)?;
    ensure!(
        nozzle.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzle"),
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

pub(super) struct PlanOptions<'a> {
    pub feed_mm_per_min: f64,
    pub live: bool,
    pub photon_pick_poses: &'a HashMap<String, Pose>,
}

pub(super) fn plan(
    directory: &Path,
    simulation: &Simulation<'_>,
    gcode: &GcodeConfiguration,
    kinematics: &Kinematics,
    routes: &[RoutePreview],
    options: PlanOptions<'_>,
) -> Result<HashMap<usize, Action>> {
    let PlanOptions {
        feed_mm_per_min,
        live: allow_no_auto_feeders,
        photon_pick_poses,
    } = options;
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
        let mut push_pull_modes: HashMap<&str, FeedOptions> = HashMap::new();
        let mut previewed_push_pull = 0usize;
        let mut photon_modes: HashMap<&str, FeedOptions> = HashMap::new();
        for (index, operation) in simulation.operations.iter().enumerate() {
            let Operation::Feed { feeder_id, .. } = operation else {
                continue;
            };
            let node = unique(machine, "feeders", "id", feeder_id)?;
            let feeder_class = node.attribute("class");
            if feeder_class == Some(PHOTON_FEEDER) {
                if !allow_no_auto_feeders {
                    // Offline previews keep their existing Photon pick-only
                    // representation; live jobs execute the bus feed below.
                    continue;
                }
                let saved = PhotonFeeder::parse(node, feeder_id)
                    .with_context(|| format!("photon feeder {feeder_id}"))?;
                ensure_matching_pick(simulation, index, feeder_id)?;
                let mode = photon_modes.entry(*feeder_id).or_insert(saved.feed_options);
                let action = match *mode {
                    FeedOptions::Normal => {
                        let hardware_id = saved
                            .hardware_id
                            .clone()
                            .filter(|id| !id.trim().is_empty())
                            .with_context(|| {
                                format!("Photon feeder {feeder_id} requires a hardware ID")
                            })?;
                        ensure!(
                            saved.offset.is_some(),
                            "Photon feeder {feeder_id} has no configured offset"
                        );
                        let nozzle_id = match simulation.operations.get(index + 1) {
                            Some(Operation::Pick { nozzle_id, .. }) => *nozzle_id,
                            _ => anyhow::bail!("auto-feeder {feeder_id} missing matching pick"),
                        };
                        let approach_index = if saved.move_while_feeding {
                            match photon_pick_poses.get(*feeder_id).copied() {
                                Some(location) => Some(
                                    checked_approach(
                                        routes,
                                        index + 1,
                                        nozzle_id,
                                        location,
                                        head,
                                        kinematics,
                                    )
                                    .with_context(|| format!("photon feeder {feeder_id}"))?,
                                ),
                                // The slot address and pick pose are resolved
                                // after the live controller connects.
                                None => None,
                            }
                        } else {
                            None
                        };
                        let (actuator_id, driver_id) = photon_actuator(machine)?;
                        Action::Photon {
                            action: PhotonActuation {
                                driver_id,
                                actuator_id,
                                feeder_id: (*feeder_id).to_owned(),
                                hardware_id,
                                part_pitch: saved.part_pitch,
                                move_while_feeding: saved.move_while_feeding,
                            },
                            approach_index,
                        }
                    }
                    FeedOptions::SkipNext => {
                        *mode = FeedOptions::Normal;
                        Action::Skip
                    }
                    FeedOptions::Disable => Action::Skip,
                };
                actions.insert(index, action);
                continue;
            }
            if feeder_class == Some(PUSH_PULL_FEEDER) {
                if allow_no_auto_feeders {
                    let model = PushPullFeeder::parse(node, feeder_id)
                        .with_context(|| format!("push-pull feeder {feeder_id}"))?;
                    ensure_matching_pick(simulation, index, feeder_id)?;
                    let mode = push_pull_modes
                        .entry(*feeder_id)
                        .or_insert(model.feed_options);
                    let pocket = match operation {
                        Operation::Feed { pocket, .. } => *pocket,
                        _ => None,
                    };
                    let parts = model.parts_per_feed_cycle()?;
                    let (physical_feed, skipped) = match *mode {
                        FeedOptions::Normal => {
                            let before = pocket
                                .and_then(|after| after.checked_sub(1))
                                .unwrap_or(model.feed_count);
                            (before % parts == 0, false)
                        }
                        FeedOptions::SkipNext => {
                            *mode = FeedOptions::Normal;
                            (false, true)
                        }
                        FeedOptions::Disable => (false, true),
                    };
                    let preview = preview_push_pull_feed_for_node(
                        feeder_id,
                        node,
                        machine,
                        head,
                        gcode,
                        feed_mm_per_min,
                        physical_feed,
                        skipped,
                    )
                    .with_context(|| format!("push-pull feeder {feeder_id}"))?;
                    actions.insert(index, Action::FeedSteps { preview });
                    continue;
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
                let skipped = preview.skipped;
                let action = if allow_no_auto_feeders {
                    Action::FeedSteps { preview }
                } else if skipped {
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
                            crate::feeder::DragFeedStep::Dwell { .. } => continue,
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
                        Some(
                            AUTO_FEEDER
                                | SCHULTZ_FEEDER
                                | SLOT_AUTO_FEEDER
                                | SLOT_SCHULTZ_FEEDER
                                | RAPID_FEEDER
                        )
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

/// Resolve the data actuator and controller driver used by Photon feeds.
/// Java creates `PhotonFeederData` with `M485 {Value}` on the first G-code
/// driver when no saved actuator exists; live execution validates the query
/// against the same actuator name.
fn photon_actuator(machine: Element<'_, '_>) -> Result<(String, String)> {
    let mut drivers = xml::elements(machine, "drivers").filter(|driver| {
        matches!(
            driver
                .attribute("class")
                .and_then(|class| class.rsplit('.').next()),
            Some("GcodeDriver" | "GcodeAsyncDriver")
        )
    });
    let driver = drivers
        .next()
        .context("Photon feeder requires a G-code driver")?;
    let driver_id = xml::required(driver, "id")?.trim().to_owned();
    ensure!(
        drivers.next().is_none(),
        "Photon feeder requires one G-code driver"
    );
    let name = crate::photon::feeder::ACTUATOR_DATA_NAME;
    let mut actuators = Vec::new();
    for actuator in xml::elements(machine, "actuators") {
        if actuator.attribute("name") == Some(name) {
            actuators.push(actuator);
        }
    }
    for head in xml::elements(machine, "heads") {
        for actuator in xml::elements(head, "actuators") {
            if actuator.attribute("name") == Some(name) {
                actuators.push(actuator);
            }
        }
    }
    ensure!(actuators.len() <= 1, "duplicate actuator named {name:?}");
    if let Some(actuator) = actuators.pop() {
        let actuator_id = xml::required(actuator, "id")?.trim().to_owned();
        if let Some(actuator_driver) = actuator.attribute("driver-id") {
            ensure!(
                actuator_driver == driver_id,
                "Photon data actuator {actuator_id} belongs to driver {actuator_driver}, not {driver_id}"
            );
        }
        Ok((actuator_id, driver_id))
    } else {
        Ok((name.to_owned(), driver_id))
    }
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
