//! Offline pick-and-place sequence using saved part, feeder and nozzle declarations.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::feeder::{Cursor, FeedSlot};
use crate::geometry::Pose;
use crate::job::{JobPlan, PlacementTarget};
use crate::machine::MachineConfiguration;
use crate::model::{JobOrderHint, JobPlannerStrategy, ReferencePnpJobProcessor};

#[derive(Debug, Serialize)]
pub struct Simulation<'a> {
    pub placements: usize,
    pub tip_changes: usize,
    pub operations: Vec<Operation<'a>>,
}

pub type Operation<'a> = JobOperation<&'a str>;
pub type OwnedOperation = JobOperation<String>;

#[derive(Debug, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum JobOperation<Id> {
    UnloadTip {
        nozzle_id: Id,
        tip_id: Id,
    },
    LoadTip {
        nozzle_id: Id,
        tip_id: Id,
    },
    Feed {
        feeder_id: Id,
        part_id: Id,
        #[serde(skip_serializing_if = "Option::is_none")]
        pocket: Option<u64>,
    },
    Pick {
        nozzle_id: Id,
        feeder_id: Id,
        part_id: Id,
        #[serde(skip_serializing_if = "Option::is_none")]
        nominal_pose: Option<Pose>,
    },
    Place {
        nozzle_id: Id,
        board_id: Id,
        placement_id: Id,
        part_id: Id,
        nominal_pose: Pose,
    },
}

impl Operation<'_> {
    /// Detach the plan from the job and machine configuration for interactive execution.
    pub fn into_owned(self) -> OwnedOperation {
        match self {
            Self::UnloadTip { nozzle_id, tip_id } => OwnedOperation::UnloadTip {
                nozzle_id: nozzle_id.into(),
                tip_id: tip_id.into(),
            },
            Self::LoadTip { nozzle_id, tip_id } => OwnedOperation::LoadTip {
                nozzle_id: nozzle_id.into(),
                tip_id: tip_id.into(),
            },
            Self::Feed {
                feeder_id,
                part_id,
                pocket,
            } => OwnedOperation::Feed {
                feeder_id: feeder_id.into(),
                part_id: part_id.into(),
                pocket,
            },
            Self::Pick {
                nozzle_id,
                feeder_id,
                part_id,
                nominal_pose,
            } => OwnedOperation::Pick {
                nozzle_id: nozzle_id.into(),
                feeder_id: feeder_id.into(),
                part_id: part_id.into(),
                nominal_pose,
            },
            Self::Place {
                nozzle_id,
                board_id,
                placement_id,
                part_id,
                nominal_pose,
            } => OwnedOperation::Place {
                nozzle_id: nozzle_id.into(),
                board_id: board_id.into(),
                placement_id: placement_id.into(),
                part_id: part_id.into(),
                nominal_pose,
            },
        }
    }
}

/// Preflight and simulate a complete job. Operations are returned only if all
/// pending placements have an enabled feeder and a compatible, available tip.
///
/// This legacy offline entry point keeps the saved placement rank order.
/// [`simulate_ordered`] applies the saved job-processor `job-order` hint and is
/// used by the live runtime path.
pub fn simulate<'a>(job: &'a JobPlan, config: &'a MachineConfiguration) -> Result<Simulation<'a>> {
    let mut pending = job.pending().collect::<Vec<_>>();
    pending.sort_by_key(|target| target.rank);
    simulate_pending(pending, config)
}

/// Preflight and simulate a job in the saved job-processor order.
///
/// Tip-based hints keep the saved rank order until the Java multi-nozzle tip
/// planner is ported.
pub fn simulate_ordered<'a>(
    job: &'a JobPlan,
    config: &'a MachineConfiguration,
) -> Result<Simulation<'a>> {
    let processor = config.job_processor().cloned().unwrap_or_default();
    let pending = ordered_pending(job, config, &processor);
    simulate_pending(pending, config)
}

fn simulate_pending<'a>(
    pending: Vec<&'a PlacementTarget>,
    config: &'a MachineConfiguration,
) -> Result<Simulation<'a>> {
    let mut state = SimulationState {
        config,
        feeder_cursors: HashMap::new(),
        loaded: config
            .nozzles
            .iter()
            .map(|nozzle| nozzle.loaded_tip.as_deref())
            .collect(),
        result: Simulation {
            placements: 0,
            tip_changes: 0,
            operations: Vec::new(),
        },
    };

    for target in pending {
        state
            .place(target)
            .with_context(|| format!("placement {} on {}", target.placement_id, target.board_id))?;
    }
    Ok(state.result)
}

/// Order pending placements with the saved job-processor job order.
///
/// Java sorts the unfinished placements before planning
/// (`ReferencePnpJobProcessor.planJobPlacements`). The sort is stable; the
/// saved placement rank remains the tie-breaker for equal keys.
pub(crate) fn ordered_pending<'a>(
    job: &'a JobPlan,
    config: &'a MachineConfiguration,
    processor: &ReferencePnpJobProcessor,
) -> Vec<&'a PlacementTarget> {
    let mut pending = job.pending().collect::<Vec<_>>();
    pending.sort_by_key(|target| target.rank);
    let part_id = |target: &&PlacementTarget| target.part_id.clone().unwrap_or_default();
    let part_height = |target: &&PlacementTarget| {
        target
            .part_id
            .as_deref()
            .and_then(|id| config.part(id))
            .and_then(|part| part.height_mm)
            .unwrap_or(0.0)
    };
    let board_id = |target: &&PlacementTarget| target.board_id.clone();
    match processor.job_order {
        JobOrderHint::NozzleTips
        | JobOrderHint::NozzleTipsByFlexibility
        | JobOrderHint::Unsorted => {}
        JobOrderHint::Part => pending.sort_by_key(part_id),
        JobOrderHint::PartHeight => {
            pending.sort_by(|a, b| {
                part_height(a)
                    .total_cmp(&part_height(b))
                    .then_with(|| part_id(a).cmp(&part_id(b)))
            });
        }
        JobOrderHint::PartBoard => {
            pending.sort_by(|a, b| {
                part_id(a)
                    .cmp(&part_id(b))
                    .then_with(|| board_id(a).cmp(&board_id(b)))
            });
        }
        JobOrderHint::HeightPartBoard => {
            pending.sort_by(|a, b| {
                part_height(a)
                    .total_cmp(&part_height(b))
                    .then_with(|| part_id(a).cmp(&part_id(b)))
                    .then_with(|| board_id(a).cmp(&board_id(b)))
            });
        }
        JobOrderHint::BoardPart => {
            pending.sort_by(|a, b| {
                board_id(a)
                    .cmp(&board_id(b))
                    .then_with(|| part_id(a).cmp(&part_id(b)))
            });
        }
        JobOrderHint::PickLocation => {
            pending.sort_by(|a, b| {
                compare_pick_location(config, a, b)
                    .then_with(|| part_id(a).cmp(&part_id(b)))
                    .then_with(|| board_id(a).cmp(&board_id(b)))
            });
        }
        JobOrderHint::PickPlaceLocation => {
            pending.sort_by(|a, b| {
                compare_pick_location(config, a, b)
                    .then_with(|| part_id(a).cmp(&part_id(b)))
                    .then_with(|| a.pose.x_mm.total_cmp(&b.pose.x_mm))
                    .then_with(|| a.pose.y_mm.total_cmp(&b.pose.y_mm))
                    .then_with(|| board_id(a).cmp(&board_id(b)))
                    .then_with(|| a.placement_id.cmp(&b.placement_id))
            });
        }
    }
    apply_planner_strategy(config, pending, processor)
}

/// Apply the saved planner strategy and multi-nozzle optimization flag.
///
/// Java's `SimplePnpJobPlanner` optimizes travel when the strategy is
/// `Minimize` or `StartAsPlanned` on the first plan, and keeps the planned
/// order for `FullyAsPlanned`. `optimize-multiple-nozzles=false` disables that
/// optimization. The Rust planner is single-nozzle and sequential, so it uses
/// a deterministic nearest-neighbour travel tour over each placement's pick
/// and place coordinates. Fixtures without a saved `<planner>` element keep
/// the job-order result for backward compatibility, and the optimized tour is
/// used only when it strictly reduces travel.
fn apply_planner_strategy<'a>(
    config: &MachineConfiguration,
    pending: Vec<&'a PlacementTarget>,
    processor: &ReferencePnpJobProcessor,
) -> Vec<&'a PlacementTarget> {
    let Some(planner) = &processor.planner else {
        return pending;
    };
    // Tip-based and unsorted orders rely on the saved placement sequence in
    // the single-nozzle sequential planner; Java's multi-nozzle tip planner is
    // not ported, so keep their order unchanged.
    if matches!(
        processor.job_order,
        JobOrderHint::NozzleTips | JobOrderHint::NozzleTipsByFlexibility | JobOrderHint::Unsorted
    ) {
        return pending;
    }
    if !processor.optimize_multiple_nozzles
        || planner.strategy == JobPlannerStrategy::FullyAsPlanned
        || pending.len() < 2
    {
        return pending;
    }
    optimize_travel(config, pending)
}

fn optimize_travel<'a>(
    config: &MachineConfiguration,
    pending: Vec<&'a PlacementTarget>,
) -> Vec<&'a PlacementTarget> {
    let Some(points) = pending
        .iter()
        .map(|target| placement_travel_points(config, target))
        .collect::<Option<Vec<_>>>()
    else {
        return pending;
    };
    let original_cost = tour_cost(&points, &(0..pending.len()).collect::<Vec<_>>());
    let mut remaining = (0..pending.len()).collect::<Vec<_>>();
    let mut order = Vec::with_capacity(pending.len());
    let mut current = (0.0, 0.0);
    while !remaining.is_empty() {
        let best = remaining
            .iter()
            .copied()
            .min_by(|&a, &b| {
                let cost_a = distance(current, points[a].0) + distance(points[a].0, points[a].1);
                let cost_b = distance(current, points[b].0) + distance(points[b].0, points[b].1);
                cost_a
                    .total_cmp(&cost_b)
                    .then_with(|| pending[a].rank.cmp(&pending[b].rank))
                    .then_with(|| pending[a].placement_id.cmp(&pending[b].placement_id))
            })
            .expect("non-empty remaining placements");
        remaining.retain(|&index| index != best);
        order.push(best);
        current = points[best].1;
    }
    let optimized_cost = tour_cost(&points, &order);
    if optimized_cost + 1e-9 < original_cost {
        order.into_iter().map(|index| pending[index]).collect()
    } else {
        pending
    }
}

type TravelPoints = ((f64, f64), (f64, f64));

/// Pick coordinate (saved feeder location) and place coordinate of a target.
fn placement_travel_points(
    config: &MachineConfiguration,
    target: &PlacementTarget,
) -> Option<TravelPoints> {
    let pick = part_pick_location(config, target.part_id.as_deref())?;
    let place = (target.pose.x_mm, target.pose.y_mm);
    [pick.0, pick.1, place.0, place.1]
        .iter()
        .all(|value| value.is_finite())
        .then_some((pick, place))
}

fn tour_cost(points: &[TravelPoints], order: &[usize]) -> f64 {
    let mut current = (0.0, 0.0);
    let mut cost = 0.0;
    for &index in order {
        let (pick, place) = points[index];
        cost += distance(current, pick) + distance(pick, place);
        current = place;
    }
    cost
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Saved feeder pick location of a placement's part, if one is available.
///
/// The feeder cursor is cloned so ordering never advances the saved state.
fn part_pick_location(config: &MachineConfiguration, part_id: Option<&str>) -> Option<(f64, f64)> {
    let feeders = config.feeders.get(part_id?)?;
    feeders.iter().find_map(|feeder| {
        let mut cursor = feeder.cursor();
        feeder
            .feed(&mut cursor)
            .ok()
            .flatten()
            .and_then(|slot| slot.pick_pose)
            .map(|pose| (pose.x_mm, pose.y_mm))
    })
}

fn compare_pick_location(
    config: &MachineConfiguration,
    a: &&PlacementTarget,
    b: &&PlacementTarget,
) -> std::cmp::Ordering {
    let pick = |target: &&PlacementTarget| part_pick_location(config, target.part_id.as_deref());
    match (pick(a), pick(b)) {
        (Some(left), Some(right)) => left
            .0
            .total_cmp(&right.0)
            .then_with(|| left.1.total_cmp(&right.1)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

struct SimulationState<'a> {
    config: &'a MachineConfiguration,
    feeder_cursors: HashMap<&'a str, Cursor>,
    loaded: Vec<Option<&'a str>>,
    result: Simulation<'a>,
}

impl<'a> SimulationState<'a> {
    fn place(&mut self, target: &'a PlacementTarget) -> Result<()> {
        let part_id = target.part_id.as_deref().context("missing part ID")?;
        let part = self
            .config
            .parts
            .get(part_id)
            .with_context(|| format!("unknown part {part_id:?}"))?;
        let package_id = &part.package_id;
        let package_tips = self
            .config
            .package_tips(package_id)
            .with_context(|| format!("unknown package {package_id:?} for {part_id:?}"))?;
        let (feeder_id, slot) = self.feed(part_id)?;

        let loaded = self
            .loaded
            .iter()
            .zip(&self.config.nozzles)
            .position(|(tip, nozzle)| {
                tip.is_some_and(|id| {
                    package_tips.contains(id) && nozzle.compatible_tips.iter().any(|tip| tip == id)
                })
            });
        let index = if let Some(index) = loaded {
            index
        } else {
            let candidate = self
                .config
                .nozzles
                .iter()
                .enumerate()
                .filter(|(_, nozzle)| nozzle.changer_enabled)
                .filter_map(|(index, nozzle)| {
                    nozzle
                        .compatible_tips
                        .iter()
                        .map(String::as_str)
                        .find(|tip| {
                            package_tips.contains(*tip) && !self.loaded.contains(&Some(*tip))
                        })
                        .map(|tip| (index, tip))
                })
                .min_by_key(|(index, _)| self.loaded[*index].is_some());
            let (index, tip_id) = candidate.with_context(|| {
                format!("no available compatible nozzle tip for package {package_id:?}")
            })?;
            let nozzle_id = &self.config.nozzles[index].id;
            if let Some(previous) = self.loaded[index].replace(tip_id) {
                self.result.operations.push(Operation::UnloadTip {
                    nozzle_id,
                    tip_id: previous,
                });
            }
            self.result
                .operations
                .push(Operation::LoadTip { nozzle_id, tip_id });
            self.result.tip_changes += 1;
            index
        };

        let nozzle_id = &self.config.nozzles[index].id;
        self.result.operations.extend([
            Operation::Feed {
                feeder_id,
                part_id,
                pocket: slot.pocket,
            },
            Operation::Pick {
                nozzle_id,
                feeder_id,
                part_id,
                nominal_pose: slot.pick_pose,
            },
            Operation::Place {
                nozzle_id,
                board_id: &target.board_id,
                placement_id: &target.placement_id,
                part_id,
                nominal_pose: target.pose,
            },
        ]);
        self.result.placements += 1;
        Ok(())
    }

    fn feed(&mut self, part: &str) -> Result<(&'a str, FeedSlot)> {
        let feeders = self
            .config
            .feeders
            .get(part)
            .with_context(|| format!("no enabled feeder for {part:?}"))?;
        for feeder in feeders {
            let cursor = self
                .feeder_cursors
                .entry(&feeder.id)
                .or_insert_with(|| feeder.cursor());
            if let Some(slot) = feeder
                .feed(cursor)
                .with_context(|| format!("feeding {}", feeder.id))?
            {
                return Ok((&feeder.id, slot));
            }
        }
        bail!("all enabled feeders for {part:?} are empty")
    }
}
