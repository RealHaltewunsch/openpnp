//! Synchronous job execution. The caller supplies the operation executor.
//! Pausing or aborting between steps does not release held parts or stop hardware.

mod actuator;
mod auto_feed;
pub mod bottom_alignment;
#[cfg(feature = "controller")]
mod live;
#[cfg(feature = "controller")]
mod live_bottom_camera;
#[cfg(feature = "controller")]
mod live_plan;
#[cfg(feature = "controller")]
mod live_strip_camera;
#[cfg(feature = "controller")]
mod live_tray;
#[cfg(feature = "controller")]
mod live_vacuum;
#[cfg(feature = "controller")]
mod photon;
#[cfg(feature = "controller")]
mod setup;
#[cfg(feature = "controller")]
pub mod strip_vision;
mod tip_change;
mod vacuum;
#[cfg(feature = "controller")]
pub use live::{
    LiveJobOptions, LiveRegistrationOptions, configured_live_driver, execute_live_job,
    execute_live_job_with_progress, execute_live_job_with_registration, preflight_live_job,
    recover_confirmed_job,
};
#[cfg(feature = "controller")]
pub use setup::{
    FiducialSetupOptions, SafeXyOptions, VisualHomeOptions, VisualHomeReport, jog_xy_at_safe_z,
    measure_fiducial_at_safe_z, measure_fiducials_at_safe_z, rebase_rotation_at_safe_z,
    visual_home_at_safe_z,
};
#[cfg(feature = "controller")]
pub use tip_change::{
    PassiveTipChangeOptions, TipChangeConfirmation, execute_passive_tip_change,
    finalize_passive_tip_change, inspect_passive_tip_change,
};
pub use tip_change::{
    TipChangePoint, preview_tip_change, preview_tip_change_with_saved_vision,
    preview_tip_change_with_saved_vision_and_start, preview_tip_change_with_start,
};

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    configuration::Configuration,
    gcode::GcodeConfiguration,
    geometry::Pose,
    job::{JobPlan, PlacementStateChange},
    machine::MachineConfiguration,
    model::{ErrorHandling, ReferencePnpJobProcessor},
    motion::Kinematics,
    routes::{
        BooleanActuation, FeederActuation, RoutePoint, RoutePreview, preview_routes_with_mode,
    },
    simulation::{Operation, OwnedOperation, Simulation, simulate, simulate_ordered},
    spi::concrete::ConfigMachine,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RunState {
    Ready,
    Running,
    Paused,
    Aborted,
    Failed,
    Completed,
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct PreviewOptions {
    pub vacuum: bool,
    pub auto_feed: bool,
}

/// Error that must stop a job even when its placement is set to defer errors.
///
/// Mirror Java's interrupting `JobProcessorException`: the job processor does
/// not retry the placement and does not record a feeder fault.
#[derive(Debug)]
pub struct InterruptingJobError(pub String);

impl fmt::Display for InterruptingJobError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for InterruptingJobError {}

/// Build an interrupting job error for use with deferred error handling.
pub fn interrupting(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(InterruptingJobError(message.into()))
}

fn is_interrupting(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if cause.downcast_ref::<InterruptingJobError>().is_some() {
            return true;
        }
        // Live cancellation paths report that the job was cancelled. A cancel
        // must stop the job instead of recording a feeder fault or retrying.
        let message = cause.to_string().to_ascii_lowercase();
        message.contains("cancelled") || message.contains("canceled")
    })
}

/// Structured state of a pending deferred retry for live reporting.
///
/// The snapshot is only available while [`JobRun::deferred_retry_pending`] is
/// true. It mirrors the existing accessors so callers can persist one complete
/// record without separately querying the feeder and placement counters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeferredRetrySnapshot {
    /// Zero-based index of the operation that failed and remains pending.
    pub operation_index: usize,
    pub feeder_id: String,
    pub board_id: String,
    pub placement_id: String,
    pub placement_processing_count: i32,
    pub max_placement_retries: i32,
    pub feeder_fault_limit: i32,
    pub feeder_fault_window_size: i32,
    /// Recent feeder outcomes, newest first (`true` is a fault).
    pub feeder_faults: Vec<bool>,
    pub feeder_disabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PreviewEvent<'a> {
    Feed(&'a FeederActuation),
    SkipFeed,
    Approach(&'a RoutePoint),
    Contact(&'a RoutePoint),
    Pump(&'a BooleanActuation),
    Vacuum(&'a BooleanActuation),
    Retract(&'a RoutePoint),
    PostPick(&'a FeederActuation),
}

/// One logical operation with optional preflighted actions in execution order.
pub struct StepPreview<'a> {
    pub operation: &'a OwnedOperation,
    /// Complete pick/place geometry. Use events() for the actual preview order:
    /// a configured feeder may already have performed the pick approach.
    pub route: Option<&'a RoutePreview>,
    approach: Option<&'a RoutePoint>,
    feeder: Option<&'a auto_feed::Action>,
}

impl<'a> StepPreview<'a> {
    pub fn events(&self) -> impl Iterator<Item = PreviewEvent<'a>> {
        use auto_feed::Action;
        let pump = self.route.and_then(|route| route.pump.as_ref());
        [
            self.approach.map(PreviewEvent::Approach),
            match self.feeder {
                Some(Action::Feed { command, .. }) => Some(PreviewEvent::Feed(command)),
                Some(Action::Skip) => Some(PreviewEvent::SkipFeed),
                _ => None,
            },
            self.route.map(|r| PreviewEvent::Contact(&r.contact)),
            pump.filter(|action| action.on).map(PreviewEvent::Pump),
            self.route
                .and_then(|r| r.vacuum.as_ref())
                .map(PreviewEvent::Vacuum),
            pump.filter(|action| !action.on).map(PreviewEvent::Pump),
            self.route.map(|r| PreviewEvent::Retract(&r.retract)),
            match self.feeder {
                Some(Action::PostPick(action)) => Some(PreviewEvent::PostPick(action)),
                _ => None,
            },
        ]
        .into_iter()
        .flatten()
    }

    /// Photon feeds exchange bus packets at execution time instead of
    /// pre-rendered output commands, so live planning reads them separately.
    pub(crate) fn photon_feed(&self) -> Option<&crate::routes::PhotonActuation> {
        match self.feeder {
            Some(auto_feed::Action::Photon { action, .. }) => Some(action),
            _ => None,
        }
    }

    /// Live drag/lever feeders expose validated move and actuation steps to
    /// the live planner. Offline previews keep the combined numeric action.
    pub(crate) fn feed_steps(&self) -> Option<&crate::feeder::DragFeedPreview> {
        match self.feeder {
            Some(auto_feed::Action::FeedSteps { preview }) => Some(preview),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct StepContext {
    effective_error_handling: ErrorHandling,
    feeder_id: Option<String>,
    placement: Option<(String, String)>,
}

pub struct JobRun {
    configured_machine: ConfigMachine,
    job_processor: ReferencePnpJobProcessor,
    steps: Vec<OwnedOperation>,
    step_contexts: Vec<StepContext>,
    feeders: HashMap<usize, auto_feed::Action>,
    routes: Vec<RoutePreview>,
    state: RunState,
    next: usize,
    changes: Vec<PlacementStateChange>,
    tip_changes: usize,
    placements: usize,
    placement_processing_count: HashMap<(String, String), i32>,
    feeder_faults: HashMap<String, VecDeque<bool>>,
    disabled_feeders: HashSet<String>,
    pause_pending: bool,
    retry_pending: bool,
    reconciliation_required: bool,
}

impl JobRun {
    /// Resolve every pending placement before dispatching any operations.
    pub fn new(job: &JobPlan, config: &MachineConfiguration) -> Result<Self> {
        let configured_machine = ConfigMachine::from_machine_configuration(config);
        let job_processor = config.job_processor().cloned().unwrap_or_default();
        Ok(Self::from_plan(
            job,
            configured_machine,
            job_processor,
            simulate_ordered(job, config)?,
            Vec::new(),
            HashMap::new(),
        ))
    }

    /// The configuration-backed SPI machine used for this run.
    pub fn configured_machine(&self) -> &ConfigMachine {
        &self.configured_machine
    }

    /// The saved job-processor settings that selected and validated this run.
    pub fn job_processor(&self) -> &ReferencePnpJobProcessor {
        &self.job_processor
    }

    /// Preflight pick and place routes and optional mock actuator transitions.
    /// No transport is opened and no readiness for physical execution is implied.
    pub fn preview(
        job: &JobPlan,
        directory: impl AsRef<Path>,
        feed_mm_per_min: f64,
        options: PreviewOptions,
    ) -> Result<Self> {
        Self::preview_with_sensing(
            job,
            directory.as_ref(),
            feed_mm_per_min,
            options,
            false,
            &HashMap::new(),
        )
    }

    #[cfg(feature = "controller")]
    fn preview_for_live(
        job: &JobPlan,
        directory: &Path,
        feed_mm_per_min: f64,
        options: PreviewOptions,
        photon_pick_poses: &HashMap<String, Pose>,
    ) -> Result<Self> {
        Self::preview_with_sensing(
            job,
            directory,
            feed_mm_per_min,
            options,
            true,
            photon_pick_poses,
        )
    }

    fn preview_with_sensing(
        job: &JobPlan,
        directory: &Path,
        feed_mm_per_min: f64,
        options: PreviewOptions,
        live: bool,
        photon_pick_poses: &HashMap<String, Pose>,
    ) -> Result<Self> {
        ensure!(
            feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
            "feed rate must be finite and positive"
        );
        let configuration = Configuration::load(directory)?;
        let configured_machine = ConfigMachine::from_configuration(&configuration);
        let machine = configuration.machine_configuration();
        let job_processor = machine.job_processor().cloned().unwrap_or_default();
        let mut plan = if live {
            simulate_ordered(job, machine)?
        } else {
            simulate(job, machine)?
        };
        if !photon_pick_poses.is_empty() {
            for operation in &mut plan.operations {
                if let Operation::Pick {
                    feeder_id,
                    nominal_pose,
                    ..
                } = operation
                {
                    if let Some(pose) = photon_pick_poses.get(*feeder_id) {
                        *nominal_pose = Some(*pose);
                    }
                }
            }
        }
        let path = configuration.machine_xml_path();
        let kinematics = Kinematics::load(&path)?;
        let gcode = GcodeConfiguration::load(&path)?;
        let mut routes = preview_routes_with_mode(
            &plan,
            machine,
            &kinematics,
            Some((&gcode, feed_mm_per_min)),
            live,
        )?;
        if options.vacuum {
            vacuum::attach(directory, &plan, machine, &gcode, &mut routes, live)?;
        }
        let feeders = if options.auto_feed {
            auto_feed::plan(
                directory,
                &plan,
                &gcode,
                &kinematics,
                &routes,
                auto_feed::PlanOptions {
                    feed_mm_per_min,
                    live,
                    photon_pick_poses,
                },
            )?
        } else {
            HashMap::new()
        };
        let run = Self::from_plan(
            job,
            configured_machine,
            job_processor,
            plan,
            routes,
            feeders,
        );
        if options.vacuum {
            actuator::check_roles(&run)?;
        }
        Ok(run)
    }

    fn from_plan(
        job: &JobPlan,
        configured_machine: ConfigMachine,
        job_processor: ReferencePnpJobProcessor,
        plan: Simulation<'_>,
        routes: Vec<RoutePreview>,
        feeders: HashMap<usize, auto_feed::Action>,
    ) -> Self {
        let placements = plan.placements;
        let tip_changes = plan.tip_changes;
        let steps: Vec<OwnedOperation> = plan
            .operations
            .into_iter()
            .map(Operation::into_owned)
            .collect();
        let step_contexts = analyze_steps(job, &steps);
        Self {
            configured_machine,
            job_processor,
            feeders,
            routes,
            state: if steps.is_empty() {
                RunState::Completed
            } else {
                RunState::Ready
            },
            next: 0,
            changes: Vec::with_capacity(placements),
            steps,
            step_contexts,
            placements,
            tip_changes,
            placement_processing_count: HashMap::new(),
            feeder_faults: HashMap::new(),
            disabled_feeders: HashSet::new(),
            pause_pending: false,
            retry_pending: false,
            reconciliation_required: false,
        }
    }

    pub fn total_placements(&self) -> usize {
        self.placements
    }

    pub fn tip_changes(&self) -> usize {
        self.tip_changes
    }

    pub fn operations(&self) -> &[OwnedOperation] {
        &self.steps
    }

    pub fn has_routes(&self) -> bool {
        !self.routes.is_empty()
    }

    /// Routes are emitted in operation order, skipping logical-only operations.
    pub fn route(&self, operation_index: usize) -> Option<&RoutePreview> {
        self.routes
            .binary_search_by_key(&operation_index, |route| route.operation_index)
            .ok()
            .map(|index| &self.routes[index])
    }

    pub fn step_preview(&self, index: usize) -> Option<StepPreview<'_>> {
        let operation = self.steps.get(index)?;
        let route = self.route(index);
        let feeder = self.feeders.get(&index);
        let moved = |action: Option<&auto_feed::Action>| match action {
            Some(
                auto_feed::Action::Feed { approach_index, .. }
                | auto_feed::Action::Photon { approach_index, .. },
            ) => *approach_index,
            _ => None,
        };
        let approach = if let Some(i) = moved(feeder) {
            Some(&self.routes[i].approach)
        } else if index > 0 && moved(self.feeders.get(&(index - 1))).is_some() {
            None
        } else {
            route.map(|point| &point.approach)
        };
        Some(StepPreview {
            operation,
            route,
            approach,
            feeder,
        })
    }

    pub fn state(&self) -> RunState {
        self.state
    }

    pub fn completed_operations(&self) -> usize {
        self.next
    }

    pub fn total_operations(&self) -> usize {
        self.steps.len()
    }

    /// Confirmed placements for write_edited_job. This excludes feeder and nozzle state.
    pub fn placement_changes(&self) -> &[PlacementStateChange] {
        &self.changes
    }

    pub fn start(&mut self) -> Result<()> {
        ensure!(
            matches!(self.state, RunState::Ready | RunState::Paused),
            "cannot start a {:?} job",
            self.state
        );
        ensure!(
            !self.reconciliation_required,
            "job requires machine reconciliation before restarting"
        );
        self.state = RunState::Running;
        self.pause_pending = false;
        self.retry_pending = false;
        Ok(())
    }

    /// Pause immediately at the current operation boundary.
    pub fn pause(&mut self) -> Result<()> {
        ensure!(self.state == RunState::Running, "job is not running");
        self.state = RunState::Paused;
        self.pause_pending = false;
        self.retry_pending = false;
        Ok(())
    }

    /// Request an interactive pause, mirroring Java's JobPanel pause loop.
    ///
    /// With `stepping-to-next-motion` enabled, pending logical operations that
    /// do not move the machine (such as a fixed feeder actuation) finish first
    /// and the run pauses before the next motion. With it disabled, the run
    /// pauses immediately at the current operation boundary. The live desktop
    /// runner has no pause control; it only cancels.
    pub fn request_pause(&mut self) -> Result<()> {
        ensure!(self.state == RunState::Running, "job is not running");
        if self.job_processor.stepping_to_next_motion && !self.step_has_motion(self.next) {
            self.pause_pending = true;
            Ok(())
        } else {
            self.pause()
        }
    }

    pub fn abort(&mut self) -> Result<()> {
        ensure!(
            matches!(
                self.state,
                RunState::Ready | RunState::Running | RunState::Paused
            ),
            "job has already ended"
        );
        self.state = RunState::Aborted;
        self.pause_pending = false;
        self.retry_pending = false;
        Ok(())
    }

    /// True after a deferred operation failure left the step pending for retry.
    /// The caller may call `step` again when it is safe to retry.
    pub fn deferred_retry_pending(&self) -> bool {
        self.retry_pending
    }

    /// Complete pending deferred-retry state for reporting and journaling.
    pub fn deferred_retry_snapshot(&self) -> Option<DeferredRetrySnapshot> {
        if !self.retry_pending {
            return None;
        }
        let index = self.next;
        let context = self.step_contexts.get(index)?;
        let feeder_id = context.feeder_id.clone()?;
        let (board_id, placement_id) = context.placement.clone()?;
        Some(DeferredRetrySnapshot {
            operation_index: index,
            placement_processing_count: self.placement_processing_count(&board_id, &placement_id),
            max_placement_retries: self.job_processor.max_placement_retries,
            feeder_fault_limit: self.job_processor.feeder_fault_limit,
            feeder_fault_window_size: self.job_processor.feeder_fault_window_size,
            feeder_faults: self.feeder_faults(&feeder_id).unwrap_or_default(),
            feeder_disabled: self.feeder_disabled(&feeder_id),
            feeder_id,
            board_id,
            placement_id,
        })
    }

    /// Mark that a failed operation may have changed physical state.
    ///
    /// Live execution uses this latch after any failure once an operation has
    /// been started. While set, [`Self::start`] and [`Self::step_with_preview`]
    /// refuse to continue until an operator calls
    /// [`Self::acknowledge_reconciliation`].
    pub fn require_reconciliation(&mut self) {
        self.reconciliation_required = true;
    }

    /// True until a caller explicitly acknowledges machine reconciliation.
    pub fn reconciliation_required(&self) -> bool {
        self.reconciliation_required
    }

    /// Clear the reconciliation latch after the machine has been checked.
    pub fn acknowledge_reconciliation(&mut self) {
        self.reconciliation_required = false;
    }

    /// True when a feeder reached `feeder-fault-limit` faults in the window.
    pub fn feeder_disabled(&self, feeder_id: &str) -> bool {
        self.disabled_feeders.contains(feeder_id)
    }

    /// Recent feeder outcomes, newest first (`true` is a fault).
    pub fn feeder_faults(&self, feeder_id: &str) -> Option<Vec<bool>> {
        self.feeder_faults
            .get(feeder_id)
            .map(|faults| faults.iter().copied().collect())
    }

    /// Failed processing attempts for a placement in this run.
    pub fn placement_processing_count(&self, board_id: &str, placement_id: &str) -> i32 {
        self.placement_processing_count
            .get(&(board_id.to_owned(), placement_id.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    /// Dispatch one operation. Return Ok only after its completion is confirmed.
    /// A failed operation may have had side effects, so it cannot be replayed.
    pub fn step(&mut self, execute: impl FnOnce(&OwnedOperation) -> Result<()>) -> Result<()> {
        self.step_with_preview(|step| execute(step.operation))
    }

    /// Supply the matching preview to an offline executor. Returning an error at
    /// any waypoint fails the operation before a placement can be recorded.
    ///
    /// With deferred error handling (`<error-handling>Defer</error-handling>`),
    /// a failure tied to a feeder records a rolling feeder fault and leaves the
    /// operation pending while processing count is below
    /// `max-placement-retries`; the run stays `Running` with
    /// [`Self::deferred_retry_pending`] set. The caller decides whether the
    /// failed action is safe to retry. Live execution stops and asks for
    /// reconciliation instead of replaying controller actions.
    pub fn step_with_preview(
        &mut self,
        execute: impl FnOnce(StepPreview<'_>) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.state == RunState::Running, "job is not running");
        ensure!(
            !self.reconciliation_required,
            "operation requires machine reconciliation before retry"
        );
        let index = self.next;
        ensure!(index < self.steps.len(), "missing operation");
        if self.pause_pending && self.step_has_motion(index) {
            self.state = RunState::Paused;
            self.pause_pending = false;
            self.retry_pending = false;
            bail!("job is paused before the next motion");
        }
        if let Some(feeder_id) = &self.step_contexts[index].feeder_id {
            if self.disabled_feeders.contains(feeder_id) {
                self.state = RunState::Failed;
                self.pause_pending = false;
                self.retry_pending = false;
                bail!(
                    "operation {}: feeder {feeder_id} is disabled after reaching the feeder fault limit: {:?}",
                    index + 1,
                    self.steps[index]
                );
            }
        }
        let operation_text = format!("{:?}", self.steps[index]);
        let placement_change = match &self.steps[index] {
            OwnedOperation::Place {
                board_id,
                placement_id,
                ..
            } => Some((board_id.clone(), placement_id.clone())),
            _ => None,
        };
        let result = {
            let preview = self.step_preview(index).context("missing operation")?;
            execute(preview)
        };
        match result {
            Ok(()) => {
                let feeder = self.step_contexts[index].feeder_id.clone();
                if let Some((board_id, placement_id)) = placement_change {
                    self.changes.push(PlacementStateChange {
                        board_id,
                        placement_id,
                        enabled: None,
                        placed: Some(true),
                    });
                    // Java records feeder success when a placement completes.
                    if let Some(feeder_id) = feeder {
                        self.record_feeder_outcome(&feeder_id, false);
                    }
                }
                self.next += 1;
                self.retry_pending = false;
                if self.next == self.total_operations() {
                    self.state = RunState::Completed;
                    self.pause_pending = false;
                } else if self.pause_pending && self.step_has_motion(self.next) {
                    self.state = RunState::Paused;
                    self.pause_pending = false;
                } else {
                    self.state = RunState::Running;
                }
                Ok(())
            }
            Err(error) => {
                let error = error.context(format!("operation {}: {operation_text}", index + 1));
                let retry = self.defer_failure(index, &error);
                self.retry_pending = retry;
                self.state = if retry {
                    RunState::Running
                } else {
                    RunState::Failed
                };
                Err(error)
            }
        }
    }

    fn step_has_motion(&self, index: usize) -> bool {
        match self.steps.get(index) {
            Some(
                OwnedOperation::Pick { .. }
                | OwnedOperation::Place { .. }
                | OwnedOperation::LoadTip { .. }
                | OwnedOperation::UnloadTip { .. },
            ) => true,
            Some(OwnedOperation::Feed { .. }) => self.step_preview(index).is_some_and(|step| {
                step.feed_steps().is_some_and(|preview| {
                    preview
                        .steps
                        .iter()
                        .any(|step| matches!(step, crate::feeder::DragFeedStep::Move { .. }))
                }) || step.events().any(|event| {
                    matches!(
                        event,
                        PreviewEvent::Approach(_)
                            | PreviewEvent::Contact(_)
                            | PreviewEvent::Retract(_)
                    )
                })
            }),
            None => false,
        }
    }

    fn defer_failure(&mut self, index: usize, error: &anyhow::Error) -> bool {
        let (handling, feeder_id, placement) = {
            let context = &self.step_contexts[index];
            (
                context.effective_error_handling,
                context.feeder_id.clone(),
                context.placement.clone(),
            )
        };
        if handling != ErrorHandling::Defer || is_interrupting(error) {
            return false;
        }
        let Some(feeder_id) = feeder_id else {
            return false;
        };
        let Some(placement) = placement else {
            return false;
        };
        self.record_feeder_outcome(&feeder_id, true);
        let count = self
            .placement_processing_count
            .entry(placement)
            .or_insert(0);
        *count += 1;
        *count < self.job_processor.max_placement_retries
    }

    fn record_feeder_outcome(&mut self, feeder_id: &str, fault: bool) {
        let window = self.job_processor.feeder_fault_window_size.max(1) as usize;
        let limit = self.job_processor.feeder_fault_limit;
        let faults = self.feeder_faults.entry(feeder_id.to_owned()).or_default();
        faults.push_front(fault);
        while faults.len() > window {
            faults.pop_back();
        }
        if fault && limit > 0 {
            let count = faults.iter().filter(|&&fault| fault).count() as i32;
            if count >= limit {
                self.disabled_feeders.insert(feeder_id.to_owned());
            }
        }
    }
}

/// Attach effective error handling and responsible feeder to each operation.
///
/// Feed and pick operations belong to the next place operation of the same
/// sequential cycle; place operations belong to their own placement. Tip
/// changes stay on Alert handling.
fn analyze_steps(job: &JobPlan, steps: &[OwnedOperation]) -> Vec<StepContext> {
    let mut next_place = vec![None; steps.len()];
    let mut upcoming = None;
    for (index, operation) in steps.iter().enumerate().rev() {
        if matches!(operation, OwnedOperation::Place { .. }) {
            upcoming = Some(index);
        }
        next_place[index] = upcoming;
    }
    let mut contexts = steps
        .iter()
        .enumerate()
        .map(|(index, operation)| {
            let placement = if matches!(
                operation,
                OwnedOperation::LoadTip { .. } | OwnedOperation::UnloadTip { .. }
            ) {
                None
            } else {
                next_place[index].and_then(|place| match &steps[place] {
                    OwnedOperation::Place {
                        board_id,
                        placement_id,
                        ..
                    } => Some((board_id.clone(), placement_id.clone())),
                    _ => None,
                })
            };
            let effective_error_handling = placement
                .as_ref()
                .map(|(board_id, placement_id)| {
                    job.effective_error_handling(board_id, placement_id)
                })
                .unwrap_or(ErrorHandling::Alert);
            StepContext {
                effective_error_handling,
                feeder_id: None,
                placement,
            }
        })
        .collect::<Vec<_>>();
    let mut held: HashMap<String, (String, String)> = HashMap::new();
    for (index, operation) in steps.iter().enumerate() {
        match operation {
            OwnedOperation::Feed { feeder_id, .. } => {
                contexts[index].feeder_id = Some(feeder_id.clone());
            }
            OwnedOperation::Pick {
                nozzle_id,
                feeder_id,
                part_id,
                ..
            } => {
                contexts[index].feeder_id = Some(feeder_id.clone());
                held.insert(nozzle_id.clone(), (part_id.clone(), feeder_id.clone()));
            }
            OwnedOperation::Place {
                nozzle_id, part_id, ..
            } => {
                if let Some((held_part, feeder_id)) = held.remove(nozzle_id) {
                    if held_part == *part_id {
                        contexts[index].feeder_id = Some(feeder_id);
                    }
                }
            }
            OwnedOperation::UnloadTip { nozzle_id, .. } => {
                held.remove(nozzle_id);
            }
            OwnedOperation::LoadTip { .. } => {}
        }
    }
    contexts
}
