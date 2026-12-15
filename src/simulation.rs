//! Offline pick-and-place sequence using saved part, feeder and nozzle declarations.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::feeder::{Cursor, FeedSlot};
use crate::geometry::Pose;
use crate::job::{JobPlan, PlacementTarget};
use crate::machine::MachineConfiguration;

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
pub fn simulate<'a>(job: &'a JobPlan, config: &'a MachineConfiguration) -> Result<Simulation<'a>> {
    let mut pending = job.pending().collect::<Vec<_>>();
    pending.sort_by_key(|target| target.rank);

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
            .packages
            .get(package_id)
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
