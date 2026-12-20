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

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::{
    configuration::Configuration,
    gcode::GcodeConfiguration,
    job::{JobPlan, PlacementStateChange},
    machine::MachineConfiguration,
    model::ReferencePnpJobProcessor,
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
}

pub struct JobRun {
    configured_machine: ConfigMachine,
    job_processor: ReferencePnpJobProcessor,
    steps: Vec<OwnedOperation>,
    feeders: HashMap<usize, auto_feed::Action>,
    routes: Vec<RoutePreview>,
    state: RunState,
    next: usize,
    changes: Vec<PlacementStateChange>,
    tip_changes: usize,
    placements: usize,
}

impl JobRun {
    /// Resolve every pending placement before dispatching any operations.
    pub fn new(job: &JobPlan, config: &MachineConfiguration) -> Result<Self> {
        let configured_machine = ConfigMachine::from_machine_configuration(config);
        let job_processor = config.job_processor().cloned().unwrap_or_default();
        Ok(Self::from_plan(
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
        Self::preview_with_sensing(job, directory.as_ref(), feed_mm_per_min, options, false)
    }

    #[cfg(feature = "controller")]
    fn preview_for_live(
        job: &JobPlan,
        directory: &Path,
        feed_mm_per_min: f64,
        options: PreviewOptions,
    ) -> Result<Self> {
        Self::preview_with_sensing(job, directory, feed_mm_per_min, options, true)
    }

    fn preview_with_sensing(
        job: &JobPlan,
        directory: &Path,
        feed_mm_per_min: f64,
        options: PreviewOptions,
        live: bool,
    ) -> Result<Self> {
        ensure!(
            feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
            "feed rate must be finite and positive"
        );
        let configuration = Configuration::load(directory)?;
        let configured_machine = ConfigMachine::from_configuration(&configuration);
        let machine = configuration.machine_configuration();
        let job_processor = machine.job_processor().cloned().unwrap_or_default();
        let plan = if live {
            simulate_ordered(job, machine)?
        } else {
            simulate(job, machine)?
        };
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
                feed_mm_per_min,
                live,
            )?
        } else {
            HashMap::new()
        };
        let run = Self::from_plan(configured_machine, job_processor, plan, routes, feeders);
        if options.vacuum {
            actuator::check_roles(&run)?;
        }
        Ok(run)
    }

    fn from_plan(
        configured_machine: ConfigMachine,
        job_processor: ReferencePnpJobProcessor,
        plan: Simulation<'_>,
        routes: Vec<RoutePreview>,
        feeders: HashMap<usize, auto_feed::Action>,
    ) -> Self {
        Self {
            configured_machine,
            job_processor,
            feeders,
            routes,
            state: if plan.operations.is_empty() {
                RunState::Completed
            } else {
                RunState::Ready
            },
            next: 0,
            changes: Vec::with_capacity(plan.placements),
            steps: plan
                .operations
                .into_iter()
                .map(Operation::into_owned)
                .collect(),
            placements: plan.placements,
            tip_changes: plan.tip_changes,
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
            Some(auto_feed::Action::Feed { approach_index, .. }) => *approach_index,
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
        self.state = RunState::Running;
        Ok(())
    }

    pub fn pause(&mut self) -> Result<()> {
        ensure!(self.state == RunState::Running, "job is not running");
        self.state = RunState::Paused;
        Ok(())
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
        Ok(())
    }

    /// Dispatch one operation. Return Ok only after its completion is confirmed.
    /// A failed operation may have had side effects, so it cannot be replayed.
    pub fn step(&mut self, execute: impl FnOnce(&OwnedOperation) -> Result<()>) -> Result<()> {
        self.step_with_preview(|step| execute(step.operation))
    }

    /// Supply the matching preview to an offline executor. Returning an error at
    /// any waypoint fails the operation before a placement can be recorded.
    pub fn step_with_preview(
        &mut self,
        execute: impl FnOnce(StepPreview<'_>) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.state == RunState::Running, "job is not running");
        self.state = RunState::Failed;
        let operation = &self.steps[self.next];
        execute(self.step_preview(self.next).context("missing operation")?)
            .with_context(|| format!("operation {}: {operation:?}", self.next + 1))?;
        if let OwnedOperation::Place {
            board_id,
            placement_id,
            ..
        } = operation
        {
            self.changes.push(PlacementStateChange {
                board_id: board_id.clone(),
                placement_id: placement_id.clone(),
                enabled: None,
                placed: Some(true),
            });
        }
        self.next += 1;
        self.state = if self.next == self.total_operations() {
            RunState::Completed
        } else {
            RunState::Running
        };
        Ok(())
    }
}
