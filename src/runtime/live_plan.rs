//! Compile the supported live pick/place operations before dispatching any movement.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};

use super::{
    JobRun, PreviewEvent, PreviewOptions, TipChangePoint, actuator::unique,
    tip_change::preview_tip_change,
};
use crate::{
    controller::{
        PositionReport, rendered_live_axis_values, validate_live_move_axes, validate_live_sneak_up,
    },
    feeder::{DragFeedPreview, DragFeedStep, parse_live_feeder},
    gcode::{DriverMove, GcodeConfiguration},
    geometry::Pose,
    job::JobPlan,
    machine::MachineConfiguration,
    model::{
        AxisKind, AxisType as ModelAxisType, BacklashCompensationMethod, Length, LengthUnit,
        ReferenceAxis, ReferenceMachine, ReferenceNozzle,
    },
    motion::{AxisCoordinate, AxisType, Kinematics},
    routes::{
        BooleanActuation, FeederActuation, NumericActuation, PhotonActuation, StringActuation,
    },
    simulation::OwnedOperation,
    xml,
};

#[derive(Debug)]
pub enum LiveAction {
    Move {
        movement: DriverMove,
        axes: Vec<AxisCoordinate>,
        nominal_speed: f64,
    },
    Actuate(BooleanActuation),
    OpenPickVacuum {
        nozzle_id: String,
        action: BooleanActuation,
    },
    ActuateNumeric(NumericActuation),
    ActuateString(StringActuation),
    PhotonFeed(PhotonActuation),
    Dwell {
        milliseconds: u64,
    },
    CheckVacuumBeforePlace {
        nozzle_id: String,
    },
    CheckVacuum {
        nozzle_id: String,
        holding: bool,
    },
    ConfirmTipChangePosition {
        waypoint: &'static str,
        axes: Vec<AxisCoordinate>,
        clearance_z: f64,
    },
}

pub struct LivePlan {
    run: JobRun,
    nozzle_ids: Vec<String>,
    shared_z: Option<SharedZ>,
    driver_id: String,
    kinematics: Kinematics,
    gcode: GcodeConfiguration,
    position_confirmation: Option<PositionConfirmation>,
    feed_mm_per_min: f64,
    machine_speed: f64,
    driver_feed_limit: f64,
    backlash: HashMap<String, DirectionalSneakUp>,
    /// Saved starting pocket and capacity of every feeder that advances pockets.
    pockets: HashMap<String, (u64, u64)>,
    vision_feeders: Vec<String>,
    /// Cover actuation motion for each BlindsFeeder feed operation.
    blinds_cover: HashMap<usize, BlindsCoverMotion>,
    /// True when the saved job processor enables nozzle pre-rotation.
    pre_rotate_all_nozzles: bool,
    initial_tips: HashMap<String, Option<String>>,
    required_tips: BTreeMap<String, BTreeSet<String>>,
    tip_changes: HashMap<usize, Vec<TipChangePoint>>,
}

#[derive(Clone, Copy)]
pub(super) struct PositionConfirmation {
    pub z_safe_low: Option<f64>,
    pub z_safe_high: Option<f64>,
}

pub(super) struct LiveMotion {
    current: Vec<AxisCoordinate>,
    backlash: HashMap<String, BacklashPosition>,
    fed: HashMap<String, u64>,
    holding: Option<String>,
    minimal_offsets: HashMap<String, f64>,
    loaded_tips: HashMap<String, Option<String>>,
}

pub(super) struct BottomMotion {
    pub approach: Vec<LiveAction>,
    pub retract: Vec<LiveAction>,
    pub inspection_axes: Vec<AxisCoordinate>,
    pub desired: crate::geometry::Pose,
}

struct BlindsCoverMotion {
    waypoints: Vec<crate::geometry::Pose>,
    feed_mm_per_min: f64,
}

const HORIZONTAL_ROUNDING: f64 = 0.000050001;

#[derive(Clone, Copy)]
struct DirectionalSneakUp {
    offset: f64,
    distance: f64,
    speed_factor: f64,
    axis_feed_limit: f64,
    resolution: f64,
    home: f64,
}

#[derive(Clone, Copy)]
struct BacklashPosition {
    nominal: f64,
    applied_offset: f64,
}

impl LivePlan {
    #[cfg(test)]
    fn prepare(
        job: &JobPlan,
        directory: &Path,
        driver_id: &str,
        feed_mm_per_min: f64,
    ) -> Result<Self> {
        Self::prepare_with_camera(job, directory, driver_id, feed_mm_per_min, false)
    }

    pub(super) fn prepare_with_camera(
        job: &JobPlan,
        directory: &Path,
        driver_id: &str,
        feed_mm_per_min: f64,
        camera_available: bool,
    ) -> Result<Self> {
        Self::prepare_with_camera_and_photon(
            job,
            directory,
            driver_id,
            feed_mm_per_min,
            camera_available,
            &HashMap::new(),
        )
    }

    pub(super) fn prepare_with_camera_and_photon(
        job: &JobPlan,
        directory: &Path,
        driver_id: &str,
        feed_mm_per_min: f64,
        camera_available: bool,
        photon_pick_poses: &HashMap<String, Pose>,
    ) -> Result<Self> {
        ensure!(!job.simulated, "cannot execute a job saved from simulation");
        let path = directory.join("machine.xml");
        let run = JobRun::preview_for_live(
            job,
            directory,
            feed_mm_per_min,
            PreviewOptions {
                vacuum: true,
                auto_feed: true,
            },
            photon_pick_poses,
        )?;
        let machine_config = MachineConfiguration::load(directory)?;
        let machine_class = machine_config.structure().class_name.clone();
        let machine_speed = xml::read(&path, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            ReferenceMachine::parse(machine)
        })?
        .speed;
        // Legacy fixtures have no job processor element and keep the blended
        // rotation moves. A saved pre-rotation setting adds a separate
        // rotation-only move before the pick or place traverse.
        let pre_rotate_all_nozzles = machine_config
            .job_processor()
            .is_some_and(|processor| processor.pre_rotate_all_nozzles);
        let active_feeders = run
            .operations()
            .iter()
            .filter_map(|operation| match operation {
                OwnedOperation::Feed { feeder_id, .. } => Some(feeder_id.as_str()),
                _ => None,
            })
            .collect::<HashSet<_>>();

        ensure!(
            machine_class.as_deref() == Some("org.openpnp.machine.reference.ReferenceMachine"),
            "live jobs require org.openpnp.machine.reference.ReferenceMachine"
        );
        let mut heads = machine_config.reference_heads().values();
        let head = heads.next().context("live jobs require one heads entry")?;
        ensure!(heads.next().is_none(), "live jobs require one heads entry");
        ensure!(
            head.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceHead"),
            "live jobs require org.openpnp.machine.reference.ReferenceHead"
        );
        let axes = machine_config
            .structure()
            .axes
            .iter()
            .map(|info| {
                let id = info.id.as_deref().context("live job axis requires id")?;
                machine_config
                    .reference_axis(id)
                    .cloned()
                    .with_context(|| format!("missing axes entry with id {id:?}"))
            })
            .collect::<Result<Vec<ReferenceAxis>>>()?;
        let nozzles = machine_config
            .nozzles()
            .iter()
            .map(|nozzle| {
                machine_config
                    .reference_nozzle(&nozzle.id)
                    .cloned()
                    .with_context(|| format!("missing nozzle {}", nozzle.id))
            })
            .collect::<Result<Vec<ReferenceNozzle>>>()?;
        let mut drivers = machine_config.reference_drivers().values();
        let driver = drivers
            .next()
            .context("live jobs require one drivers entry")?;
        ensure!(
            drivers.next().is_none(),
            "live jobs require one drivers entry"
        );
        ensure!(
            driver.id == driver_id,
            "live job driver does not match the configured driver"
        );
        let position_confirmation = match driver.class_name.as_deref() {
            Some("org.openpnp.machine.reference.driver.GcodeDriver")
            | Some("org.openpnp.machine.reference.driver.NullDriver") => None,
            Some("org.openpnp.machine.reference.driver.GcodeAsyncDriver") => {
                if driver.reported_location_confirmation {
                    let z = axes
                        .iter()
                        .find(|axis| {
                            axis.driver_id.as_deref() == Some(driver_id)
                                && axis.axis_type == Some(ModelAxisType::Z)
                        })
                        .context("missing live controller Z axis")?;
                    let bound = |enabled: bool, value: Length| -> Result<Option<f64>> {
                        if enabled {
                            Ok(Some(length_mm(value)?))
                        } else {
                            Ok(None)
                        }
                    };
                    Some(PositionConfirmation {
                        z_safe_low: bound(z.safe_zone_low_enabled, z.safe_zone_low)?,
                        z_safe_high: bound(z.safe_zone_high_enabled, z.safe_zone_high)?,
                    })
                } else {
                    ensure!(
                        driver.confirmation_flow_control,
                        "live GcodeAsyncDriver requires reported-location-confirmation or confirmation-flow-control"
                    );
                    None
                }
            }
            class => bail!("unsupported live controller driver {class:?}"),
        };
        ensure!(
            driver.units == LengthUnit::Millimeters,
            "live job driver must use millimeters"
        );
        ensure!(
            !(driver.supporting_pre_move && driver.using_letter_variables),
            "driver {driver_id} configuration error: cannot enable both using-letter-variables and supporting-pre-move"
        );
        let (nozzle_ids, shared_z) = checked_nozzles(&nozzles, &axes, driver_id)?;
        // Keep the legacy G-code behavior: an omitted max-feed-rate is unlimited.
        let configured_driver_feed = if driver.max_feed_rate_specified {
            driver.max_feed_rate
        } else {
            0.0
        };
        ensure!(
            configured_driver_feed >= 0.0,
            "negative driver max-feed-rate"
        );
        let driver_feed_limit = if configured_driver_feed == 0.0 {
            f64::INFINITY
        } else {
            configured_driver_feed
        };
        let backlash = read_backlash(&axes, driver_id)?;

        // Raw XML is still needed only to locate the active feeder entries
        // passed to the feeder model's live validation.
        let (pockets, vision_feeders, has_photon, unresolved_photon) = if active_feeders.is_empty()
        {
            (HashMap::new(), Vec::new(), false, false)
        } else {
            xml::read(&path, "openpnp-machine", |root| {
                let machine = xml::child(root, "machine").context("missing machine")?;
                let mut pockets = HashMap::new();
                let mut vision_feeders = Vec::new();
                let mut has_photon = false;
                let mut unresolved_photon = false;
                for feeder_id in &active_feeders {
                    let feeder = unique(machine, "feeders", "id", feeder_id)?;
                    let live = parse_live_feeder(feeder, feeder_id, camera_available)?;
                    if let Some(range) = live.pockets {
                        pockets.insert((*feeder_id).to_owned(), range);
                    }
                    if live.requires_vision {
                        vision_feeders.push((*feeder_id).to_owned());
                    }
                    if live.photon {
                        has_photon = true;
                        if !photon_pick_poses.contains_key(*feeder_id) {
                            unresolved_photon = true;
                        }
                    }
                }
                Ok((pockets, vision_feeders, has_photon, unresolved_photon))
            })?
        };
        if has_photon {
            let query = crate::controller::ActuatorValueQuery::load_photon_data(&path, driver_id)?;
            query.validate_live(driver_id)?;
        }
        let blinds_cover = prepare_blinds_cover(&path, &run, &machine_config, feed_mm_per_min)?;
        let mut initial_tips = HashMap::new();
        for nozzle in &nozzles {
            initial_tips.insert(
                nozzle.id.clone(),
                nozzle
                    .current_nozzle_tip_id
                    .clone()
                    .filter(|tip| !tip.is_empty()),
            );
        }
        let tip_change_job = run.operations().iter().any(|operation| {
            matches!(
                operation,
                OwnedOperation::LoadTip { .. } | OwnedOperation::UnloadTip { .. }
            )
        });
        if tip_change_job {
            ensure!(
                nozzle_ids.len() == 1,
                "live automatic tip changes require one nozzle"
            );
            ensure!(
                backlash.is_empty(),
                "live automatic tip changes are unsupported with directional backlash compensation"
            );
        }
        let mut tip_changes = HashMap::new();
        let mut loaded_tips = initial_tips.clone();
        let mut required_tips: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (nozzle_id, tip) in &initial_tips {
            if let Some(tip) = tip {
                required_tips
                    .entry(nozzle_id.clone())
                    .or_default()
                    .insert(tip.clone());
            }
        }
        for (index, operation) in run.operations().iter().enumerate() {
            match operation {
                OwnedOperation::LoadTip { nozzle_id, tip_id }
                | OwnedOperation::UnloadTip { nozzle_id, tip_id } => {
                    let unload = matches!(operation, OwnedOperation::UnloadTip { .. });
                    ensure!(
                        nozzle_ids.len() == 1 && nozzle_ids[0] == *nozzle_id,
                        "live automatic tip change uses unsupported nozzle {nozzle_id}"
                    );
                    let current = loaded_tips
                        .get_mut(nozzle_id)
                        .with_context(|| format!("unknown live nozzle {nozzle_id}"))?;
                    if unload {
                        ensure!(
                            current.as_deref() == Some(tip_id.as_str()),
                            "live tip unload does not match the mounted tip on nozzle {nozzle_id}"
                        );
                        *current = None;
                    } else {
                        ensure!(
                            current.is_none(),
                            "live tip load requires bare nozzle {nozzle_id}"
                        );
                        *current = Some(tip_id.clone());
                    }
                    let points = preview_tip_change(
                        &path,
                        nozzle_id,
                        tip_id,
                        unload,
                        feed_mm_per_min,
                    )
                    .with_context(|| {
                        format!(
                            "preflighting live tip {} of {tip_id} on nozzle {nozzle_id} at operation {}",
                            if unload { "unload" } else { "load" },
                            index + 1
                        )
                    })?;
                    for point in &points {
                        let [movement] = point.driver_commands.as_slice() else {
                            bail!("live tip change requires one controller movement per waypoint");
                        };
                        ensure!(
                            movement.driver_id == driver_id,
                            "live tip change waypoint {} uses another controller",
                            point.waypoint
                        );
                        validate_live_move_axes(movement, &point.axes).with_context(|| {
                            format!("live tip change waypoint {}", point.waypoint)
                        })?;
                    }
                    tip_changes.insert(index, points);
                }
                OwnedOperation::Pick { nozzle_id, .. }
                | OwnedOperation::Place { nozzle_id, .. } => {
                    let tip = loaded_tips
                        .get(nozzle_id)
                        .and_then(Option::as_deref)
                        .with_context(|| {
                            format!(
                                "live operation {} uses nozzle {nozzle_id} without a mounted tip",
                                index + 1
                            )
                        })?;
                    required_tips
                        .entry(nozzle_id.clone())
                        .or_default()
                        .insert(tip.to_owned());
                }
                _ => {}
            }
        }
        super::actuator::load_interlocks(&path, driver_id)?;
        let plan = Self {
            run,
            nozzle_ids,
            shared_z,
            driver_id: driver_id.to_owned(),
            kinematics: Kinematics::load(&path)?,
            gcode: GcodeConfiguration::load(&path)?,
            feed_mm_per_min,
            machine_speed,
            driver_feed_limit,
            backlash,
            pockets,
            vision_feeders,
            blinds_cover,
            pre_rotate_all_nozzles,
            position_confirmation,
            initial_tips,
            required_tips,
            tip_changes,
        };
        // Prove all saved geometry, templates and operation projections without a transport.
        // Photon pick poses are unresolved until slot discovery connects to the
        // controller; live.rs rebuilds and compiles the plan after discovery.
        if !plan.is_empty() && !unresolved_photon {
            let mut axes = BTreeMap::new();
            for point in plan.run.routes.iter().map(|route| &route.contact) {
                for axis in &point.axes {
                    axes.entry(axis.id.clone()).or_insert_with(|| axis.clone());
                }
            }
            for (id, compensation) in &plan.backlash {
                axes.insert(
                    id.clone(),
                    plan.kinematics
                        .checked_raw_coordinate(id, compensation.home)?,
                );
            }
            if !plan
                .run
                .routes
                .iter()
                .any(|route| plan.kinematics.uses_minimal_rotation(&route.nozzle_id))
            {
                plan.compile(axes.into_values().collect())?;
            }
        }
        Ok(plan)
    }

    pub(super) fn position_confirmation(&self) -> Option<PositionConfirmation> {
        self.position_confirmation
    }

    #[cfg(test)]
    pub fn nozzle_ids(&self) -> &[String] {
        &self.nozzle_ids
    }

    pub fn is_empty(&self) -> bool {
        self.run.operations().is_empty()
    }

    pub(super) fn vision_feeders(&self) -> &[String] {
        &self.vision_feeders
    }
    pub(super) fn initial_tips(&self) -> &HashMap<String, Option<String>> {
        &self.initial_tips
    }
    pub(super) fn required_tips(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.required_tips
    }
    pub(super) fn run(&self) -> &JobRun {
        &self.run
    }
    pub(super) fn run_mut(&mut self) -> &mut JobRun {
        &mut self.run
    }

    pub fn commands(&self, position: &PositionReport) -> Result<Vec<Vec<LiveAction>>> {
        if self.is_empty() {
            return Ok(Vec::new());
        }
        self.compile_from_state(self.start(position)?)
    }

    pub(super) fn start(&self, position: &PositionReport) -> Result<LiveMotion> {
        let mut axes = BTreeMap::new();
        for nozzle in &self.nozzle_ids {
            let (reported, _) =
                self.kinematics
                    .checked_nozzle_position(nozzle, &self.driver_id, position)?;
            axes.extend(reported.into_iter().map(|axis| (axis.id.clone(), axis)));
        }
        ensure!(
            position.axes.len() == axes.len(),
            "live job controller reported unexpected axes"
        );
        for (id, compensation) in &self.backlash {
            let axis = &axes[id];
            ensure!(
                compensation.matches(axis.coordinate, compensation.home),
                "backlash axis {} must start at its configured home to reset directional compensation",
                axis.name
            );
        }
        Ok(self.motion_state(axes.into_values().collect()))
    }

    fn motion_state(&self, current: Vec<AxisCoordinate>) -> LiveMotion {
        let backlash: HashMap<_, _> = current
            .iter()
            .filter(|axis| self.backlash.contains_key(&axis.id))
            .map(|axis| {
                (
                    axis.id.clone(),
                    BacklashPosition {
                        nominal: axis.coordinate,
                        applied_offset: 0.0,
                    },
                )
            })
            .collect();
        LiveMotion {
            current,
            backlash,
            fed: HashMap::new(),
            holding: None,
            minimal_offsets: HashMap::new(),
            loaded_tips: self.initial_tips.clone(),
        }
    }

    fn compile(&self, current: Vec<AxisCoordinate>) -> Result<Vec<Vec<LiveAction>>> {
        self.compile_from_state(self.motion_state(current))
    }

    fn compile_from_state(&self, mut motion: LiveMotion) -> Result<Vec<Vec<LiveAction>>> {
        let steps = (0..self.run.total_operations())
            .map(|index| self.compile_step(index, &mut motion, None))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            motion.holding.is_none(),
            "live job ends while a nozzle holds a part"
        );
        Ok(steps)
    }

    pub(super) fn compile_step(
        &self,
        index: usize,
        motion: &mut LiveMotion,
        correction: Option<crate::geometry::Pose>,
    ) -> Result<Vec<LiveAction>> {
        let LiveMotion {
            current,
            backlash,
            fed,
            holding,
            minimal_offsets,
            loaded_tips,
        } = motion;
        let mut actions = Vec::new();
        if index == 0 {
            let first = self
                .run
                .routes
                .first()
                .context("missing live motion routes")?;
            let initial_nozzle = first.nozzle_id.as_str();
            let initial_z = if let Some((low, high)) = self.shared_z {
                current[z_index(current)?].coordinate.clamp(low, high)
            } else {
                let start = self
                    .kinematics
                    .nozzle_pose_from_raw(initial_nozzle, current)?;
                let clearance = self.kinematics.raw_from_nozzle(
                    initial_nozzle,
                    crate::geometry::Pose {
                        z_mm: self.kinematics.traverse_z(initial_nozzle, 0.0)?,
                        ..start
                    },
                )?;
                clearance[z_index(&clearance)?].coordinate
            };

            self.move_to_clearance(initial_nozzle, current, initial_z, true, &mut actions)?;
            actions.extend(
                self.nozzle_ids
                    .iter()
                    .filter(|nozzle| loaded_tips.get(*nozzle).is_some_and(|tip| tip.is_some()))
                    .map(|nozzle| vacuum_check(nozzle, false)),
            );
        }
        let step = self
            .run
            .step_preview(index)
            .context("missing live operation")?;
        let nozzle = match step.operation {
            OwnedOperation::Pick { nozzle_id, .. } | OwnedOperation::Place { nozzle_id, .. } => {
                nozzle_id.as_str()
            }
            OwnedOperation::Feed {
                feeder_id, part_id, ..
            } => {
                let Some(OwnedOperation::Pick {
                    nozzle_id,
                    feeder_id: next_feeder,
                    part_id: next_part,
                    ..
                }) = self.run.operations().get(index + 1)
                else {
                    bail!("live feed requires a matching pick");
                };
                ensure!(
                    feeder_id == next_feeder && part_id == next_part,
                    "live feed does not match the next pick"
                );
                nozzle_id.as_str()
            }
            OwnedOperation::LoadTip { nozzle_id, .. }
            | OwnedOperation::UnloadTip { nozzle_id, .. } => nozzle_id.as_str(),
        };
        ensure!(
            self.nozzle_ids.iter().any(|id| id == nozzle),
            "unqualified live nozzle {nozzle}"
        );
        if let OwnedOperation::LoadTip { nozzle_id, tip_id }
        | OwnedOperation::UnloadTip { nozzle_id, tip_id } = step.operation
        {
            let unload = matches!(step.operation, OwnedOperation::UnloadTip { .. });
            ensure!(
                self.nozzle_ids.len() == 1 && self.nozzle_ids[0] == *nozzle_id,
                "live automatic tip changes require one nozzle"
            );
            ensure!(
                backlash.is_empty(),
                "live automatic tip changes are unsupported with directional backlash compensation"
            );
            ensure!(
                holding.is_none(),
                "live job cannot change a nozzle tip while a nozzle holds a part"
            );
            let mounted = loaded_tips
                .get(nozzle_id)
                .with_context(|| format!("unknown live nozzle {nozzle_id}"))?;
            if unload {
                ensure!(
                    mounted.as_deref() == Some(tip_id.as_str()),
                    "live tip unload does not match the mounted tip on nozzle {nozzle_id}"
                );
            } else {
                ensure!(
                    mounted.is_none(),
                    "live tip load requires bare nozzle {nozzle_id}"
                );
            }
            let points = self
                .tip_changes
                .get(&index)
                .context("missing preflighted live tip change")?;
            let clearance_z = points
                .first()
                .and_then(|point| {
                    point
                        .axes
                        .iter()
                        .find(|axis| matches!(axis.axis_type, AxisType::Z))
                })
                .context("live tip change path omitted Safe Z")?
                .coordinate;
            self.move_to_clearance(nozzle_id, current, clearance_z, false, &mut actions)?;
            for point in points {
                let [movement] = point.driver_commands.as_slice() else {
                    bail!("live tip change requires one controller movement per waypoint");
                };
                ensure!(
                    movement.driver_id == self.driver_id,
                    "live tip change waypoint {} uses another controller",
                    point.waypoint
                );
                validate_live_move_axes(movement, &point.axes)
                    .with_context(|| format!("live tip change waypoint {}", point.waypoint))?;
                let changer_factor = point.requested_feed_mm_per_min / self.feed_mm_per_min;
                self.emit_move(
                    nozzle_id,
                    current,
                    point.axes.clone(),
                    point.requested_feed_mm_per_min,
                    self.machine_speed * changer_factor,
                    1e-8,
                    &mut actions,
                )
                .with_context(|| format!("live tip change waypoint {}", point.waypoint))?;
                actions.push(LiveAction::ConfirmTipChangePosition {
                    waypoint: point.waypoint,
                    axes: current.clone(),
                    clearance_z,
                });
            }
            loaded_tips.insert(nozzle_id.clone(), (!unload).then(|| tip_id.clone()));
            return Ok(actions);
        }
        let minimal_offset = if self.kinematics.uses_minimal_rotation(nozzle) {
            match step.operation {
                OwnedOperation::Pick { nominal_pose, .. } => {
                    let pick = correction
                        .or(*nominal_pose)
                        .context("missing MinimalRotation pick pose")?;
                    let offset = self.live_minimal_offset(nozzle, current, pick.rotation_deg)?;
                    ensure!(
                        minimal_offsets.insert(nozzle.to_owned(), offset).is_none(),
                        "MinimalRotation nozzle {nozzle} picked again before placing"
                    );
                    Some(offset)
                }
                OwnedOperation::Place { .. } => Some(
                    minimal_offsets
                        .remove(nozzle)
                        .context("MinimalRotation place is missing its pick offset")?,
                ),
                _ => None,
            }
        } else {
            None
        };
        match step.operation {
            OwnedOperation::Pick { .. } | OwnedOperation::Place { .. } => {
                let route = step.route.context("live operation has no motion route")?;
                ensure!(
                    route.approach.nozzle_pose.z_mm > route.contact.nozzle_pose.z_mm
                        && route.retract.nozzle_pose.z_mm > route.contact.nozzle_pose.z_mm,
                    "live contact must be below approach and retract clearance"
                );
                let picking = matches!(step.operation, OwnedOperation::Pick { .. });
                ensure!(
                    route
                        .vacuum
                        .as_ref()
                        .is_some_and(|action| action.on == picking),
                    "live operation is missing a vacuum transition"
                );
                if picking {
                    ensure!(holding.is_none(), "live job cannot interleave nozzle picks");
                    *holding = Some(nozzle.to_owned());
                } else {
                    ensure!(
                        holding.as_deref() == Some(nozzle),
                        "live place nozzle does not hold a part"
                    );
                    actions.push(LiveAction::CheckVacuumBeforePlace {
                        nozzle_id: nozzle.to_owned(),
                    });
                    *holding = None;
                }
            }
            OwnedOperation::Feed {
                feeder_id, pocket, ..
            } => {
                ensure!(
                    holding.is_none(),
                    "live job cannot feed while a nozzle holds a part"
                );
                if let Some(pocket) = pocket {
                    let (initial, capacity) =
                        self.pockets.get(feeder_id.as_str()).with_context(|| {
                            format!("feeder {feeder_id} advances pockets the live job cannot track")
                        })?;
                    let advanced = fed.get(feeder_id.as_str()).copied().unwrap_or(0);
                    let skipped = step.feed_steps().is_some_and(|preview| preview.skipped);
                    let expected = if skipped {
                        initial + advanced
                    } else {
                        initial + advanced + 1
                    };
                    ensure!(
                        *pocket == expected && *pocket <= *capacity,
                        "feeder {feeder_id} cannot feed pocket {pocket} of {capacity}"
                    );
                    if !skipped {
                        fed.insert(feeder_id.to_owned(), advanced + 1);
                    }
                }
                if let Some(cover) = self.blinds_cover.get(&index) {
                    self.compile_blinds_cover(nozzle, current, &mut actions, cover)?;
                }
            }
            _ => bail!("live jobs cannot change nozzle tips"),
        }

        let current_at_step = if matches!(step.operation, OwnedOperation::Feed { .. })
            && self.kinematics.uses_minimal_rotation(nozzle)
        {
            current.clone()
        } else {
            Vec::new()
        };
        let point_axes = |point: &crate::routes::RoutePoint| -> Result<Vec<AxisCoordinate>> {
            let mut pose = correction.unwrap_or(point.nozzle_pose);
            if let Some(corrected) = correction {
                let route = step.route.context("missing corrected motion route")?;
                ensure!(
                    matches!(
                        step.operation,
                        OwnedOperation::Pick { .. } | OwnedOperation::Place { .. }
                    ) && (corrected.z_mm - route.contact.nozzle_pose.z_mm).abs() <= 1e-8,
                    "vision correction must preserve contact depth"
                );
                pose.z_mm = point.nozzle_pose.z_mm;
            }

            if let Some(offset) = minimal_offset {
                if matches!(step.operation, OwnedOperation::Place { .. }) {
                    let route = step.route.context("missing MinimalRotation place route")?;
                    let physical = route.contact.nozzle_pose.rotation_deg - offset;
                    pose.rotation_deg = if let Some(corrected) = correction {
                        nearest_equivalent_angle(corrected.rotation_deg, physical)
                    } else {
                        physical
                    };
                } else {
                    pose.rotation_deg -= offset;
                }
            } else if matches!(step.operation, OwnedOperation::Feed { .. })
                && self.kinematics.uses_minimal_rotation(nozzle)
            {
                pose.rotation_deg -=
                    self.live_minimal_offset(nozzle, &current_at_step, pose.rotation_deg)?;
            } else if correction.is_some() {
                if matches!(step.operation, OwnedOperation::Pick { .. }) {
                    pose.rotation_deg -= step
                        .route
                        .context("missing corrected pick route")?
                        .rotation_offset_deg;
                }
            } else {
                return Ok(point.axes.clone());
            }
            self.kinematics.raw_from_nozzle(nozzle, pose)
        };
        for event in step.events() {
            match event {
                PreviewEvent::Approach(point) => {
                    let z = point.axes[z_index(&point.axes)?].coordinate;
                    self.move_to_clearance(nozzle, current, z, false, &mut actions)?;
                    let target = point_axes(point)?;
                    if matches!(
                        step.operation,
                        OwnedOperation::Pick { .. } | OwnedOperation::Place { .. }
                    ) {
                        self.pre_rotate(nozzle, current, &target, &mut actions)?;
                    }
                    self.plan_move(nozzle, current, &target, &mut actions, false, backlash)?;
                }
                PreviewEvent::Contact(point) => {
                    if matches!(step.operation, OwnedOperation::Pick { .. }) {
                        actions.push(vacuum_check(nozzle, false));
                    }
                    self.plan_move(
                        nozzle,
                        current,
                        &point_axes(point)?,
                        &mut actions,
                        true,
                        backlash,
                    )?;
                }
                PreviewEvent::Retract(point) => {
                    self.plan_move(
                        nozzle,
                        current,
                        &point_axes(point)?,
                        &mut actions,
                        true,
                        backlash,
                    )?;
                    self.check_clearance(current[z_index(current)?].coordinate)?;
                    actions.push(vacuum_check(
                        nozzle,
                        matches!(step.operation, OwnedOperation::Pick { .. }),
                    ));
                }
                PreviewEvent::Feed(FeederActuation::Numeric(action))
                | PreviewEvent::PostPick(FeederActuation::Numeric(action)) => {
                    ensure_live_controller(&action.driver_id, &self.driver_id, &action.commands)?;
                    actions.push(LiveAction::ActuateNumeric(action.clone()));
                }
                PreviewEvent::Feed(FeederActuation::String(action))
                | PreviewEvent::PostPick(FeederActuation::String(action)) => {
                    ensure_live_controller(&action.driver_id, &self.driver_id, &action.commands)?;
                    actions.push(LiveAction::ActuateString(action.clone()));
                }
                PreviewEvent::Vacuum(action) if action.on => {
                    ensure_live_controller(&action.driver_id, &self.driver_id, &action.commands)?;
                    actions.push(LiveAction::OpenPickVacuum {
                        nozzle_id: nozzle.to_owned(),
                        action: action.clone(),
                    });
                }
                PreviewEvent::Feed(FeederActuation::Boolean(action))
                | PreviewEvent::PostPick(FeederActuation::Boolean(action))
                | PreviewEvent::Pump(action)
                | PreviewEvent::Vacuum(action) => {
                    ensure_live_controller(&action.driver_id, &self.driver_id, &action.commands)?;
                    actions.push(LiveAction::Actuate(action.clone()));
                }
                // Only fixed auto-feeders may skip. The executor consumes a
                // one-shot SkipNext after it confirms the corresponding pick.
                PreviewEvent::SkipFeed => {}
            }
        }
        // Photon feeds exchange bus packets at execution time after any
        // move-while-feeding approach move above.
        if let Some(action) = step.photon_feed() {
            ensure!(
                action.driver_id == self.driver_id,
                "live Photon feed uses another controller"
            );
            actions.push(LiveAction::PhotonFeed(action.clone()));
        }
        if let Some(preview) = step.feed_steps() {
            ensure!(
                matches!(step.operation, OwnedOperation::Feed { .. }),
                "live feeder steps require a feed operation"
            );
            let clearance_z = self.safe_z_for_nozzle(nozzle, current)?;
            self.move_to_clearance(nozzle, current, clearance_z, false, &mut actions)
                .with_context(|| {
                    format!("lifting nozzle before feeder {} feed", preview.feeder_id)
                })?;
            self.compile_feeder_steps(preview, current, &mut actions)?;
            let clearance_z = self.safe_z_for_nozzle(nozzle, current)?;
            self.move_to_clearance(nozzle, current, clearance_z, false, &mut actions)
                .with_context(|| {
                    format!("lifting nozzle after feeder {} feed", preview.feeder_id)
                })?;
        }
        Ok(actions)
    }

    fn compile_blinds_cover(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        actions: &mut Vec<LiveAction>,
        cover: &BlindsCoverMotion,
    ) -> Result<()> {
        let safe_z = self.safe_z_for_nozzle(nozzle, current)?;
        self.move_to_clearance(nozzle, current, safe_z, false, actions)?;
        for (i, pose) in cover.waypoints.iter().enumerate() {
            let mut raw = self.kinematics.raw_from_nozzle(nozzle, *pose)?;
            if i == 0 {
                let z = z_index(&raw)?;
                let current_z = current[z_index(current)?].coordinate;
                raw[z].coordinate = current_z;
                self.emit_move(
                    nozzle,
                    current,
                    raw.clone(),
                    cover.feed_mm_per_min,
                    self.machine_speed,
                    1e-8,
                    actions,
                )?;
                raw = self.kinematics.raw_from_nozzle(nozzle, *pose)?;
            }
            self.emit_move(
                nozzle,
                current,
                raw,
                cover.feed_mm_per_min,
                self.machine_speed,
                1e-8,
                actions,
            )?;
        }
        self.move_to_clearance(nozzle, current, safe_z, false, actions)
    }

    fn safe_z_for_nozzle(&self, nozzle: &str, current: &[AxisCoordinate]) -> Result<f64> {
        if let Some((low, high)) = self.shared_z {
            return Ok(current[z_index(current)?].coordinate.clamp(low, high));
        }
        let start = self.kinematics.nozzle_pose_from_raw(nozzle, current)?;
        let clearance = self.kinematics.raw_from_nozzle(
            nozzle,
            crate::geometry::Pose {
                z_mm: self.kinematics.traverse_z(nozzle, 0.0)?,
                ..start
            },
        )?;
        Ok(clearance[z_index(&clearance)?].coordinate)
    }

    /// Turn one preflighted drag/lever feed sequence into checked live moves
    /// and outputs. Actuator moves run on the actuator's bound controller axes,
    /// so the tracked raw axis position is updated before the following pick
    /// route is planned.
    fn compile_feeder_steps(
        &self,
        preview: &DragFeedPreview,
        current: &mut [AxisCoordinate],
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        let feeder = &preview.feeder_id;
        for (index, entry) in preview.steps.iter().enumerate() {
            match entry {
                DragFeedStep::Move {
                    target,
                    actuator_id,
                    driver_id,
                    feed_mm_per_min,
                    axes,
                    commands,
                } => {
                    ensure!(
                        driver_id == &self.driver_id,
                        "feeder {feeder} step {} ({target}) uses another controller",
                        index + 1
                    );
                    ensure!(
                        feed_mm_per_min.is_finite() && *feed_mm_per_min > 0.0,
                        "feeder {feeder} step {} ({target}) needs a positive feed rate",
                        index + 1
                    );
                    ensure!(
                        !axes.is_empty(),
                        "feeder {feeder} step {} ({target}) has no axes",
                        index + 1
                    );
                    ensure!(
                        !commands.is_empty(),
                        "feeder {feeder} step {} ({target}) has no command",
                        index + 1
                    );
                    let mut requested = Vec::with_capacity(axes.len());
                    let mut seen = HashSet::new();
                    for axis in axes {
                        ensure!(
                            seen.insert(axis.id.as_str()),
                            "feeder {feeder} step {} ({target}) repeats axis {}",
                            index + 1,
                            axis.id
                        );
                        let checked = self
                            .kinematics
                            .checked_raw_coordinate(&axis.id, axis.coordinate)
                            .with_context(|| {
                                format!(
                                    "feeder {feeder} actuator {actuator_id} step {} ({target}) axis {}",
                                    index + 1,
                                    axis.id
                                )
                            })?;
                        ensure!(
                            checked.driver_id.as_deref() == Some(self.driver_id.as_str()),
                            "feeder {feeder} actuator {actuator_id} axis {} uses another controller",
                            checked.id
                        );
                        ensure!(
                            checked.letter.as_deref() == Some(axis.letter.as_str()),
                            "feeder {feeder} actuator {actuator_id} axis {} letter changed",
                            checked.id
                        );
                        let unit = match checked.axis_type {
                            AxisType::Rotation => "degrees",
                            _ => "mm",
                        };
                        ensure!(
                            axis.unit == unit,
                            "feeder {feeder} actuator {actuator_id} axis {} unit changed",
                            checked.id
                        );
                        ensure!(
                            current.iter().any(|existing| existing.id == checked.id),
                            "feeder {feeder} actuator axis {} is not mapped by the live nozzles",
                            checked.id
                        );
                        ensure!(
                            !self.backlash.contains_key(&checked.id),
                            "feeder {feeder} feed is unsupported with directional backlash compensation on axis {}",
                            checked.id
                        );
                        requested.push(checked);
                    }
                    let movement = DriverMove {
                        driver_id: self.driver_id.clone(),
                        commands: commands.clone(),
                        pre_move_commands: Vec::new(),
                    };
                    validate_live_move_axes(&movement, &requested).with_context(|| {
                        format!(
                            "feeder {feeder} actuator {actuator_id} step {} ({target})",
                            index + 1
                        )
                    })?;
                    for target in &requested {
                        let existing = current
                            .iter_mut()
                            .find(|axis| axis.id == target.id)
                            .context("feeder move changed axis mappings")?;
                        existing.coordinate = target.coordinate;
                    }
                    actions.push(LiveAction::Move {
                        movement,
                        axes: requested,
                        nominal_speed: self.machine_speed,
                    });
                }
                DragFeedStep::Dwell { milliseconds } => {
                    actions.push(LiveAction::Dwell {
                        milliseconds: *milliseconds,
                    });
                }
                DragFeedStep::Actuate {
                    role,
                    actuator_id,
                    driver_id,
                    on,
                    value,
                    commands,
                } => {
                    ensure!(
                        driver_id == &self.driver_id || driver_id.is_empty(),
                        "feeder {feeder} {role} actuator uses another controller"
                    );
                    ensure!(
                        !driver_id.is_empty() || commands.is_empty(),
                        "feeder {feeder} {role} driverless actuator has controller commands"
                    );
                    ensure!(
                        driver_id.is_empty() || !commands.is_empty(),
                        "feeder {feeder} {role} actuator has no command"
                    );
                    if let Some(value) = value {
                        actions.push(LiveAction::ActuateNumeric(NumericActuation {
                            driver_id: driver_id.clone(),
                            actuator_id: actuator_id.clone(),
                            value: *value,
                            commands: commands.clone(),
                        }));
                    } else {
                        actions.push(LiveAction::Actuate(BooleanActuation {
                            driver_id: driver_id.clone(),
                            actuator_id: actuator_id.clone(),
                            on: *on,
                            commands: commands.clone(),
                            dwell_ms: 0,
                        }));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn pick_needs_rotation_report(&self, index: usize) -> bool {
        matches!(self.run.operations().get(index), Some(OwnedOperation::Pick { nozzle_id, .. })
            if self.kinematics.uses_minimal_rotation(nozzle_id))
    }

    pub(super) fn refresh_pick_rotation(
        &self,
        index: usize,
        motion: &mut LiveMotion,
        report: &PositionReport,
    ) -> Result<()> {
        let Some(OwnedOperation::Pick { nozzle_id, .. }) = self.run.operations().get(index) else {
            bail!("rotation position report requires a pick operation");
        };
        let (measured, _) =
            self.kinematics
                .checked_nozzle_position(nozzle_id, &self.driver_id, report)?;
        let rotation = measured
            .iter()
            .find(|axis| matches!(axis.axis_type, AxisType::Rotation))
            .context("controller omitted MinimalRotation pick axis")?;
        ensure!(
            report.axes.len() == motion.current.len(),
            "unexpected controller axes in pre-pick report"
        );
        for expected in &mut motion.current {
            let actual = report
                .axes
                .iter()
                .find(|axis| axis.axis_id == expected.id)
                .context("missing controller axis in pre-pick report")?;
            ensure!(
                expected.letter.as_deref() == Some(actual.letter.as_str())
                    && expected.unit == actual.unit,
                "unexpected controller axis metadata in pre-pick report"
            );
            self.kinematics
                .checked_raw_coordinate(&expected.id, actual.coordinate)?;
            if expected.id == rotation.id {
                expected.coordinate = rotation.coordinate;
            } else {
                ensure!(
                    (expected.coordinate - actual.coordinate).abs() <= 0.02,
                    "axis {} moved unexpectedly before MinimalRotation pick",
                    expected.id
                );
            }
        }
        Ok(())
    }

    fn live_minimal_offset(
        &self,
        nozzle: &str,
        current: &[AxisCoordinate],
        pick: f64,
    ) -> Result<f64> {
        let physical = self
            .kinematics
            .nozzle_pose_from_raw(nozzle, current)?
            .rotation_deg;
        let offset = pick - physical;
        // The Java offset is equivalent modulo one turn. Keep the unwrapped
        // physical controller state so the absolute pick cannot add full turns.
        ensure!(offset.is_finite(), "invalid live MinimalRotation offset");
        Ok(offset)
    }

    pub(super) fn bottom_inspection(
        &self,
        index: usize,
        motion: &mut LiveMotion,
        mut pose: crate::geometry::Pose,
    ) -> Result<BottomMotion> {
        let route = self
            .run
            .route(index)
            .context("missing bottom vision place route")?;
        let nozzle = route.nozzle_id.as_str();
        ensure!(
            motion.holding.as_deref() == Some(nozzle),
            "bottom inspection requires the active nozzle to hold the part"
        );
        let current_pose = self
            .kinematics
            .nozzle_pose_from_raw(nozzle, &motion.current)?;
        ensure!(
            pose.z_mm < route.approach.nozzle_pose.z_mm,
            "bottom inspection must be below traverse clearance"
        );
        pose.rotation_deg = current_pose.rotation_deg;
        let focus = self.kinematics.raw_from_nozzle(nozzle, pose)?;
        let clearance = self.kinematics.raw_from_nozzle(
            nozzle,
            crate::geometry::Pose {
                z_mm: route.approach.nozzle_pose.z_mm,
                ..pose
            },
        )?;
        let clearance_z = clearance[z_index(&clearance)?].coordinate;
        let mut approach = Vec::new();
        self.move_to_clearance(
            nozzle,
            &mut motion.current,
            clearance_z,
            false,
            &mut approach,
        )?;
        self.plan_move(
            nozzle,
            &mut motion.current,
            &clearance,
            &mut approach,
            false,
            &mut motion.backlash,
        )?;
        self.plan_move(
            nozzle,
            &mut motion.current,
            &focus,
            &mut approach,
            true,
            &mut motion.backlash,
        )?;
        let inspection_axes = motion.current.clone();
        let mut retract = Vec::new();
        self.move_to_clearance(nozzle, &mut motion.current, clearance_z, true, &mut retract)?;
        Ok(BottomMotion {
            approach,
            retract,
            inspection_axes,
            desired: route.contact.nozzle_pose,
        })
    }

    pub(super) fn checked_bottom_pose(
        &self,
        motion: &LiveMotion,
        nozzle: &str,
        expected: &[AxisCoordinate],
        reported: &PositionReport,
    ) -> Result<crate::geometry::Pose> {
        let (mut measured, _) =
            self.kinematics
                .checked_nozzle_position(nozzle, &self.driver_id, reported)?;
        for axis in &mut measured {
            let expected = expected
                .iter()
                .find(|value| axis.id == value.id)
                .context("missing planned inspection coordinate")?;
            ensure!(
                (axis.coordinate - expected.coordinate).abs() <= 0.02,
                "axis {} reported {}, expected {} at bottom camera",
                axis.id,
                axis.coordinate,
                expected.coordinate
            );
            if let Some(compensation) = motion.backlash.get(&axis.id) {
                axis.coordinate -= compensation.applied_offset;
            }
        }
        self.kinematics.nozzle_pose_from_raw(nozzle, &measured)
    }

    pub(super) fn camera_xy(
        &self,
        motion: &mut LiveMotion,
        nozzle: &str,
        target: [f64; 2],
    ) -> Result<(Vec<LiveAction>, [f64; 2])> {
        ensure!(
            motion.holding.is_none(),
            "strip observation requires both nozzles empty"
        );
        let mut actions = Vec::new();
        let z = motion.current[z_index(&motion.current)?].coordinate;
        self.check_clearance(z)?;
        let axis = |axis_type: AxisType, value| {
            let axis = motion
                .current
                .iter()
                .find(|axis| axis.axis_type.variable() == axis_type.variable())
                .context("missing camera translation axis")?;
            self.kinematics.checked_raw_coordinate(&axis.id, value)
        };
        let targets = [axis(AxisType::X, target[0])?, axis(AxisType::Y, target[1])?];
        self.plan_move(
            nozzle,
            &mut motion.current,
            &targets,
            &mut actions,
            false,
            &mut motion.backlash,
        )?;
        let rendered = |target: &AxisCoordinate| {
            motion
                .current
                .iter()
                .find(|axis| axis.id == target.id)
                .map(|axis| axis.coordinate)
                .context("missing camera translation axis")
        };
        Ok((actions, [rendered(&targets[0])?, rendered(&targets[1])?]))
    }

    fn check_clearance(&self, raw_z: f64) -> Result<()> {
        if let Some((low, high)) = self.shared_z {
            ensure!(
                (low..=high).contains(&raw_z),
                "shared controller Z {raw_z} is outside Safe Z [{low}, {high}]"
            );
        }
        Ok(())
    }

    fn move_to_clearance(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        raw_z: f64,
        always: bool,
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        self.check_clearance(raw_z)?;
        let index = z_index(current)?;
        if always || current[index].coordinate != raw_z {
            let mut clearance = current[index].clone();
            clearance.coordinate = raw_z;
            self.emit_move(
                nozzle,
                current,
                vec![clearance],
                self.feed_mm_per_min,
                self.machine_speed,
                1e-8,
                actions,
            )?;
        }
        self.check_clearance(current[index].coordinate)
    }

    /// Turn the nozzle to its pick/place angle before the horizontal traverse.
    ///
    /// Java's `PrerotateAllNozzlesStep` uses a subordinate rotation movement so
    /// the nozzle rotation axis can finish while XY still holds the previous
    /// position. Only axes that actually change get a separate move.
    fn pre_rotate(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        if !self.pre_rotate_all_nozzles {
            return Ok(());
        }
        let rotation = target
            .iter()
            .filter(|axis| matches!(axis.axis_type, AxisType::Rotation))
            .cloned()
            .collect::<Vec<_>>();
        if rotation.is_empty() {
            return Ok(());
        }
        let changed = rotation.iter().any(|end| {
            current
                .iter()
                .find(|start| start.id == end.id)
                .is_some_and(|start| (start.coordinate - end.coordinate).abs() > 1e-8)
        });
        if !changed {
            return Ok(());
        }
        self.emit_move(
            nozzle,
            current,
            rotation,
            self.feed_mm_per_min,
            self.machine_speed,
            1e-8,
            actions,
        )
    }

    fn plan_move(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
        vertical: bool,
        backlash: &mut HashMap<String, BacklashPosition>,
    ) -> Result<()> {
        let mut requested = Vec::new();
        for end in target {
            let start = current
                .iter()
                .find(|axis| axis.id == end.id)
                .context("live move changed axis mappings")?;
            let selected = matches!(end.axis_type, AxisType::Z) == vertical;
            if selected {
                requested.push(end.clone());
            } else {
                let tolerance = if vertical { HORIZONTAL_ROUNDING } else { 1e-8 };
                let offset = backlash
                    .get(&end.id)
                    .map_or(0.0, |state| state.applied_offset);
                ensure!(
                    (start.coordinate - end.coordinate - offset).abs() <= tolerance,
                    "live move would change an unrelated axis {}",
                    end.id
                );
            }
        }
        let tolerance = if vertical { 1e-8 } else { HORIZONTAL_ROUNDING };
        if !vertical && !backlash.is_empty() {
            return self.move_with_backlash(nozzle, current, requested, actions, backlash);
        }
        self.emit_move(
            nozzle,
            current,
            requested,
            self.feed_mm_per_min,
            self.machine_speed,
            tolerance,
            actions,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_move(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        mut requested: Vec<AxisCoordinate>,
        feed_mm_per_min: f64,
        nominal_speed: f64,
        tolerance: f64,
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        for axis in &requested {
            self.kinematics
                .checked_raw_coordinate(&axis.id, axis.coordinate)?;
        }
        let previous = requested
            .iter()
            .map(|axis| {
                let coordinate = current
                    .iter()
                    .find(|value| value.id == axis.id)
                    .context("live move changed axis mappings")?
                    .coordinate;
                Ok((axis.id.clone(), coordinate))
            })
            .collect::<Result<HashMap<_, _>>>()?;
        let mut movements = self.gcode.preview_absolute_move_with_previous(
            nozzle,
            &requested,
            feed_mm_per_min,
            &previous,
        )?;
        ensure!(
            movements.len() == 1,
            "live move must address exactly one driver"
        );
        let movement = movements.pop().context("missing live movement")?;
        ensure!(
            movement.driver_id == self.driver_id,
            "live move addresses another driver"
        );
        let coordinates = rendered_live_axis_values(&movement, &requested, tolerance)?;
        for (axis, coordinate) in requested.iter_mut().zip(coordinates) {
            *axis = self
                .kinematics
                .checked_raw_coordinate(&axis.id, coordinate)?;
        }
        // Preserve the actual last commanded coordinate for unaddressed axes.
        for end in &requested {
            current
                .iter_mut()
                .find(|axis| axis.id == end.id)
                .context("live move changed axis mappings")?
                .coordinate = end.coordinate;
        }
        actions.push(LiveAction::Move {
            movement,
            axes: requested,
            nominal_speed,
        });
        Ok(())
    }
    fn move_with_backlash(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        mut preposition: Vec<AxisCoordinate>,
        actions: &mut Vec<LiveAction>,
        backlash: &mut HashMap<String, BacklashPosition>,
    ) -> Result<()> {
        let mut final_axes = Vec::new();
        let mut speed_factor = 1.0_f64;
        for axis in &mut preposition {
            let Some(compensation) = self.backlash.get(&axis.id) else {
                continue;
            };
            let state = backlash
                .get_mut(&axis.id)
                .context("missing backlash axis state")?;
            let actual = current
                .iter()
                .find(|value| value.id == axis.id)
                .context("missing backlash axis position")?
                .coordinate;
            let nominal = axis.coordinate;
            if compensation.matches(nominal, state.nominal) {
                axis.coordinate = actual;
                state.nominal = nominal;
                continue;
            }

            let travel = direction(nominal - state.nominal);
            let applied_offset = if travel == direction(compensation.offset) {
                compensation.offset
            } else {
                0.0
            };
            let corrected = nominal + applied_offset;
            let before = corrected - travel * compensation.distance;
            axis.coordinate = if direction(state.applied_offset) == direction(applied_offset)
                && (compensation.matches(before, actual) || direction(before - actual) != travel)
            {
                actual
            } else {
                before
            };
            final_axes.push((
                AxisCoordinate {
                    coordinate: corrected,
                    ..axis.clone()
                },
                travel,
            ));
            speed_factor = speed_factor.min(compensation.speed_factor);
            *state = BacklashPosition {
                nominal,
                applied_offset,
            };
        }

        // Java shortens a same-direction approach to the current position when
        // the remaining travel is shorter than the configured sneak distance.
        if preposition.iter().any(|axis| {
            current
                .iter()
                .any(|value| value.id == axis.id && value.coordinate != axis.coordinate)
        }) {
            self.emit_move(
                nozzle,
                current,
                preposition,
                self.feed_mm_per_min,
                self.machine_speed,
                HORIZONTAL_ROUNDING,
                actions,
            )
            .context("backlash preposition")?;
        }
        if final_axes.is_empty() {
            return Ok(());
        }
        let (corrected_axes, travel_directions): (Vec<_>, Vec<_>) = final_axes.into_iter().unzip();
        let previous = corrected_axes
            .iter()
            .map(|axis| {
                let coordinate = current
                    .iter()
                    .find(|value| value.id == axis.id)
                    .context("missing backlash preposition")?
                    .coordinate;
                Ok((axis.id.clone(), coordinate))
            })
            .collect::<Result<HashMap<_, _>>>()?;
        let preview = self.gcode.preview_absolute_move_with_previous(
            nozzle,
            &corrected_axes,
            self.feed_mm_per_min,
            &previous,
        )?;
        let [preview] = preview.as_slice() else {
            bail!("backlash corrected target must address one driver");
        };
        let rendered = rendered_live_axis_values(preview, &corrected_axes, HORIZONTAL_ROUNDING)?;
        let mut segment_length = 0.0_f64;
        let mut proportional_limit = f64::INFINITY;
        let mut directions = Vec::with_capacity(corrected_axes.len());
        for ((axis, target), travel) in corrected_axes.iter().zip(rendered).zip(travel_directions) {
            let start = current
                .iter()
                .find(|value| value.id == axis.id)
                .context("missing backlash preposition")?
                .coordinate;
            let movement = target - start;
            ensure!(
                direction(movement) == travel,
                "axis {} cannot sneak up in the nominal travel direction",
                axis.name
            );
            segment_length = segment_length.hypot(movement);
            proportional_limit =
                proportional_limit.min(self.backlash[&axis.id].axis_feed_limit / movement.abs());
            directions.push((start, travel));
        }
        let feed = (segment_length * proportional_limit).min(self.driver_feed_limit) * speed_factor;
        let feed = (feed.min(self.feed_mm_per_min) * 100.0).floor() / 100.0;
        let nominal_speed = self.machine_speed.min(speed_factor);
        self.emit_move(
            nozzle,
            current,
            corrected_axes,
            feed,
            nominal_speed,
            HORIZONTAL_ROUNDING,
            actions,
        )
        .context("backlash corrected target")?;
        let Some(LiveAction::Move { movement, axes, .. }) = actions.last() else {
            bail!("missing rendered backlash move");
        };
        validate_live_sneak_up(movement, feed)?;
        for (axis, (start, travel)) in axes.iter().zip(directions) {
            ensure!(
                direction(axis.coordinate - start) == travel,
                "rendered axis {} loses sneak-up direction",
                axis.name
            );
        }
        Ok(())
    }
}

impl DirectionalSneakUp {
    fn matches(self, first: f64, second: f64) -> bool {
        // Java Math.round compares controller coordinates at the configured axis resolution.
        (first / self.resolution + 0.5).floor() == (second / self.resolution + 0.5).floor()
    }
}

fn ensure_live_controller(driver_id: &str, expected: &str, commands: &[String]) -> Result<()> {
    ensure!(
        driver_id == expected || driver_id.is_empty(),
        "live actuation uses another controller"
    );
    ensure!(
        !driver_id.is_empty() || commands.is_empty(),
        "driverless live actuation must not carry controller commands"
    );
    Ok(())
}

fn nearest_equivalent_angle(angle: f64, anchor: f64) -> f64 {
    let delta = (angle - anchor) % 360.0;
    anchor
        + if delta > 180.0 {
            delta - 360.0
        } else if delta < -180.0 {
            delta + 360.0
        } else {
            delta
        }
}

fn direction(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value.signum() }
}

fn read_backlash(
    axes: &[ReferenceAxis],
    driver_id: &str,
) -> Result<HashMap<String, DirectionalSneakUp>> {
    axes.iter()
        .filter(|axis| {
            axis.driver_id.as_deref() == Some(driver_id)
                && axis.backlash_compensation_method
                    == BacklashCompensationMethod::DirectionalSneakUp
        })
        .map(|axis| {
            let id = axis.id.as_str();
            let offset = length_mm(axis.backlash_offset)?;
            let distance = length_mm(axis.sneak_up_offset)?;
            let speed_factor = axis.backlash_speed_factor;
            let axis_feed_limit = length_mm(axis.feedrate_per_second)? * 60.0;
            let home = length_mm(axis.home_coordinate)?;
            let resolution = axis.resolution;
            ensure!(
                offset != 0.0
                    && distance >= offset.abs()
                    && distance > 0.0
                    && speed_factor > 0.0
                    && speed_factor <= 1.0
                    && axis_feed_limit.is_finite()
                    && axis_feed_limit > 0.0
                    && resolution.is_finite()
                    && resolution >= 1e-9,
                "axis {id} has invalid DirectionalSneakUp geometry or speed"
            );
            ensure!(
                axis.soft_limit_low_enabled && axis.soft_limit_high_enabled,
                "backlash axis {id} requires both controller soft limits"
            );
            length_mm(axis.soft_limit_low)?;
            length_mm(axis.soft_limit_high)?;
            Ok((
                id.to_owned(),
                DirectionalSneakUp {
                    offset,
                    distance,
                    speed_factor,
                    axis_feed_limit,
                    resolution,
                    home,
                },
            ))
        })
        .collect()
}

fn length_mm(length: Length) -> Result<f64> {
    length
        .convert_to_units(LengthUnit::Millimeters)
        .map(Length::value)
        .context("converting axis length to millimeters")
}

fn unique_axis<'a>(axes: &'a [ReferenceAxis], id: &str) -> Result<&'a ReferenceAxis> {
    let mut matches = axes.iter().filter(|axis| axis.id == id);
    let axis = matches
        .next()
        .with_context(|| format!("missing axes entry with id {id:?}"))?;
    ensure!(
        matches.next().is_none(),
        "ambiguous axes entry with id {id:?}"
    );
    Ok(axis)
}

fn vacuum_check(nozzle_id: &str, holding: bool) -> LiveAction {
    LiveAction::CheckVacuum {
        nozzle_id: nozzle_id.to_owned(),
        holding,
    }
}

type SharedZ = (f64, f64);

fn checked_nozzles(
    nozzles: &[ReferenceNozzle],
    axes: &[ReferenceAxis],
    driver_id: &str,
) -> Result<(Vec<String>, Option<SharedZ>)> {
    ensure!(
        (1..=2).contains(&nozzles.len()),
        "live job supports one or two nozzles"
    );
    let paired = nozzles.len() == 2;
    let mut ids = Vec::new();
    let mut shared_axes = None;
    let mut rotations = HashSet::new();
    let mut inverted_nozzles = 0;
    for nozzle in nozzles {
        ensure!(
            nozzle.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzle"),
            "live jobs require org.openpnp.machine.reference.ReferenceNozzle"
        );
        ids.push(nozzle.id.clone());
        ensure!(
            !nozzle.nozzle_tip_changed_on_manual_feed,
            "manual-feed nozzle tip changes are unsupported for live jobs"
        );
        let x = nozzle
            .axis_x_id
            .as_deref()
            .with_context(|| format!("nozzle {} needs axis-X-id", nozzle.id))?;
        let y = nozzle
            .axis_y_id
            .as_deref()
            .with_context(|| format!("nozzle {} needs axis-Y-id", nozzle.id))?;
        let rotation = nozzle
            .axis_rotation_id
            .as_deref()
            .with_context(|| format!("nozzle {} needs axis-rotation-id", nozzle.id))?;
        let z = unique_axis(
            axes,
            nozzle
                .axis_z_id
                .as_deref()
                .with_context(|| format!("nozzle {} needs axis-Z-id", nozzle.id))?,
        )?;
        let z_id = if z.kind == AxisKind::Mapped {
            ensure!(
                paired && z.axis_type == Some(ModelAxisType::Z),
                "live jobs need a direct Z axis or a paired inverted Z mapping"
            );
            let input = length_mm(z.map_input_1)? - length_mm(z.map_input_0)?;
            let output = length_mm(z.map_output_1)? - length_mm(z.map_output_0)?;
            ensure!(
                input.is_finite() && output.is_finite() && input != 0.0 && output == -input,
                "paired nozzle Z mapping must be a linear inversion"
            );
            inverted_nozzles += 1;
            z.input_axis_id
                .as_deref()
                .context("mapped axis requires input-axis-id")?
        } else {
            z.id.as_str()
        };
        for (id, axis_type, label) in [
            (x, ModelAxisType::X, "X"),
            (y, ModelAxisType::Y, "Y"),
            (z_id, ModelAxisType::Z, "Z"),
            (rotation, ModelAxisType::Rotation, "Rotation"),
        ] {
            let axis = unique_axis(axes, id)?;
            ensure!(
                axis.class_name.as_deref()
                    == Some("org.openpnp.machine.reference.axis.ReferenceControllerAxis"),
                "live jobs require org.openpnp.machine.reference.axis.ReferenceControllerAxis"
            );
            let letter = axis
                .letter
                .as_deref()
                .with_context(|| format!("axis {id} requires letter"))?;
            ensure!(
                axis.axis_type == Some(axis_type)
                    && axis.driver_id.as_deref() == Some(driver_id)
                    && (letter == label
                        || (axis_type == ModelAxisType::Rotation
                            && matches!(letter, "A" | "B" | "C"))),
                "live job requires a dedicated {label} controller axis for nozzle {}",
                nozzle.id
            );
            let method = axis.backlash_compensation_method;
            let no_directional_correction = method
                == BacklashCompensationMethod::DirectionalCompensation
                && length_mm(axis.backlash_offset)? == 0.0;
            ensure!(
                matches!(method, BacklashCompensationMethod::None)
                    || no_directional_correction
                    || (matches!(axis_type, ModelAxisType::X | ModelAxisType::Y)
                        && method == BacklashCompensationMethod::DirectionalSneakUp),
                "axis {id} needs unsupported backlash compensation"
            );
            // ReferenceControllerAxis::isRotationalOnController uses this flag to
            // classify feed-rate contributions. Pure absolute C coordinates keep
            // the declared rotational unit and sign on millimeter-mode drivers.
            ensure!(
                !axis.invert_linear_rotational || axis_type == ModelAxisType::Rotation,
                "axis {id} classifies a linear coordinate as controller rotation"
            );
            if axis_type == ModelAxisType::Rotation {
                ensure!(
                    rotations.insert(letter),
                    "live nozzles require independent rotation axes"
                );
            }
        }
        let xyz = [x, y, z_id];
        ensure!(
            shared_axes.is_none_or(|first| first == xyz),
            "live nozzles must share the same controller X/Y/Z axes"
        );
        shared_axes = Some(xyz);
    }

    ensure!(
        axes.iter()
            .filter(|axis| axis.driver_id.as_deref() == Some(driver_id))
            .count()
            == 3 + ids.len(),
        "live job has unexpected controller axes"
    );
    let shared_z = if paired {
        ensure!(
            inverted_nozzles == 1,
            "paired live nozzles require one direct and one inverted Z mapping"
        );
        let [_, _, z_id] = shared_axes.context("paired nozzles have no shared Z axis")?;
        let z = unique_axis(axes, z_id)?;
        ensure!(
            z.safe_zone_low_enabled && z.safe_zone_high_enabled,
            "paired live nozzles require a bounded controller Safe Z zone"
        );
        let low = length_mm(z.safe_zone_low)?;
        let high = length_mm(z.safe_zone_high)?;
        ensure!(low <= high, "reversed shared controller Safe Z zone");
        Some((low, high))
    } else {
        None
    };
    Ok((ids, shared_z))
}

fn z_index(axes: &[AxisCoordinate]) -> Result<usize> {
    axes.iter()
        .position(|axis| matches!(axis.axis_type, AxisType::Z))
        .context("missing Z axis")
}

fn prepare_blinds_cover(
    path: &Path,
    run: &JobRun,
    config: &MachineConfiguration,
    feed_mm_per_min: f64,
) -> Result<HashMap<usize, BlindsCoverMotion>> {
    let models = xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let mut models = HashMap::new();
        for node in xml::elements(machine, "feeders") {
            if node.attribute("class") == Some(crate::feeder::BLINDS_FEEDER) {
                let id = xml::required(node, "id")?.to_owned();
                models.insert(id.clone(), crate::feeder::BlindsFeeder::parse(node, &id)?);
            }
        }
        Ok(models)
    })?;
    if models.is_empty() {
        return Ok(HashMap::new());
    }
    let mut motions = HashMap::new();
    let mut opened: HashSet<String> = HashSet::new();
    let mut push_cover_position: HashMap<String, f64> = HashMap::new();
    for (index, operation) in run.operations().iter().enumerate() {
        let OwnedOperation::Feed {
            feeder_id,
            pocket: Some(pocket),
            ..
        } = operation
        else {
            continue;
        };
        let Some(model) = models.get(feeder_id) else {
            continue;
        };
        let before = pocket
            .checked_sub(1)
            .with_context(|| format!("Blinds feeder {feeder_id} has invalid feed count"))?;
        let nozzle_id = match run.operations().get(index + 1) {
            Some(OwnedOperation::Pick { nozzle_id, .. }) => nozzle_id,
            _ => continue,
        };
        let tip_id = config
            .nozzles
            .iter()
            .find(|nozzle| nozzle.id == *nozzle_id)
            .and_then(|nozzle| nozzle.loaded_tip.as_deref())
            .with_context(|| format!("Blinds feeder {feeder_id} requires a loaded nozzle tip"))?;
        let tip = config
            .nozzle_tip(tip_id)
            .with_context(|| format!("Blinds feeder {feeder_id} unknown nozzle tip {tip_id}"))?;
        let tip_diameter = tip.diameter_low.value();
        ensure!(
            tip_diameter > 0.0,
            "Blinds feeder {feeder_id} nozzle tip {tip_id} has no push diameter"
        );
        let rate = feed_mm_per_min * model.push_speed;
        let geometry = model.recalculate_geometry();
        let rotation = model.pick_rotation_in_tape();
        match model.cover_type {
            crate::feeder::BlindsCoverType::NoCover => {}
            crate::feeder::BlindsCoverType::BlindsCover => match model.cover_actuation {
                crate::feeder::BlindsCoverActuation::Manual => {}
                crate::feeder::BlindsCoverActuation::CheckOpen => {
                    // The live runtime verifies the open cover through the
                    // feeder vision pipeline before this feed is dispatched.
                }
                crate::feeder::BlindsCoverActuation::OpenOnFirstUse
                | crate::feeder::BlindsCoverActuation::OpenOnJobStart => {
                    if opened.insert((*feeder_id).to_owned()) {
                        let x0 = -model.edge_open_distance_mm
                            - model.pocket_pitch_mm * 0.5
                            - model.sprocket_pitch_mm * 0.5
                            - tip_diameter * 0.5;
                        let x1 = -model.edge_open_distance_mm - tip_diameter * 0.5;
                        let z = model.location.z_mm + model.push_z_offset_mm;
                        let p0 = model.feeder_to_machine(crate::geometry::Pose {
                            x_mm: x0,
                            y_mm: model.pocket_centerline_mm,
                            z_mm: z,
                            rotation_deg: rotation,
                        })?;
                        let p1 = model.feeder_to_machine(crate::geometry::Pose {
                            x_mm: x1,
                            y_mm: model.pocket_centerline_mm,
                            z_mm: z,
                            rotation_deg: rotation,
                        })?;
                        motions.insert(
                            index,
                            BlindsCoverMotion {
                                waypoints: vec![p0, p1],
                                feed_mm_per_min: rate,
                            },
                        );
                    }
                }
            },
            crate::feeder::BlindsCoverType::PushCover => {
                let pocket_number = before as f64 + model.first_pocket as f64;
                let pick_x =
                    model.pocket_pitch_mm * (pocket_number - 1.0) + geometry.pocket_distance_mm;
                let pick_y = model.pocket_centerline_mm;
                let x0 = if before == 0 || !push_cover_position.contains_key(feeder_id.as_str()) {
                    -model.pocket_pitch_mm * 0.5 - tip_diameter
                } else {
                    push_cover_position[feeder_id.as_str()]
                        - model.pocket_pitch_mm * 0.5
                        - tip_diameter
                };
                let x1 = pick_x + model.pocket_pitch_mm * 0.5 - tip_diameter * 0.5;
                let z = model.location.z_mm - model.push_z_offset_mm;
                let p0 = model.feeder_to_machine(crate::geometry::Pose {
                    x_mm: x0,
                    y_mm: pick_y,
                    z_mm: z,
                    rotation_deg: rotation,
                })?;
                let p1 = model.feeder_to_machine(crate::geometry::Pose {
                    x_mm: x1,
                    y_mm: pick_y,
                    z_mm: z,
                    rotation_deg: rotation,
                })?;
                let pick = model.pick_location_for_feed_count(before + 1)?;
                let final_pose = crate::geometry::Pose {
                    x_mm: pick.x_mm,
                    y_mm: pick.y_mm,
                    z_mm: p1.z_mm,
                    rotation_deg: pick.rotation_deg,
                };
                push_cover_position.insert((*feeder_id).to_owned(), pick_x);
                motions.insert(
                    index,
                    BlindsCoverMotion {
                        waypoints: vec![p0, p1, final_pose],
                        feed_mm_per_min: rate,
                    },
                );
            }
        }
    }
    Ok(motions)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        controller::ReportedAxis,
        geometry::{Pose, Side},
        job::PlacementTarget,
        motion::AxisUnit,
    };

    const MACHINE: &str = r#"<openpnp-machine>
        <machine class="org.openpnp.machine.reference.ReferenceMachine">
            <axes>
                <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
                <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
                <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z" safe-zone-low-enabled="true" safe-zone-high-enabled="true" soft-limit-low-enabled="true" soft-limit-high-enabled="true">
                    <safe-zone-low units="Millimeters" value="0"/>
                    <safe-zone-high units="Millimeters" value="0"/>
                    <soft-limit-low units="Millimeters" value="-10"/>
                    <soft-limit-high units="Millimeters" value="2"/>
                </axis>
                <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
            </axes>
            <heads>
                <head class="org.openpnp.machine.reference.ReferenceHead" id="H">
                    <nozzles>
                        <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N" rotation-mode="PlacementAngle" axis-X-id="x" axis-Y-id="y" axis-Z-id="z" axis-rotation-id="c" current-nozzle-tip-id="T">
                            <compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids>
                            <vacuum-actuator-name>Valve</vacuum-actuator-name>
                        </nozzle>
                    </nozzles>
                    <actuators>
                        <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V" name="Valve" driver-id="D" value-type="Boolean"/>
                        <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A" name="Advance" driver-id="D" value-type="Boolean"/>
                        <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="R" name="Reset" driver-id="D" value-type="Boolean"/>
                    </actuators>
                </head>
            </heads>
            <drivers>
                <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters">
                    <command type="MOVE_TO_COMMAND"><text>G1 {X:X%.4f} {Y:Y%.4f} {Z:Z%.4f} {C:C%.4f} {FeedRate:F%.2f}</text></command>
                    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V"><text>{True:M42 P1 S1}{False:M42 P1 S0}</text></command>
                    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A"><text>{True:M42 P2 S1}{False:M42 P2 S0}</text></command>
                    <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="R"><text>{True:M42 P3 S1}{False:M42 P3 S0}</text></command>
                </driver>
            </drivers>
            <feeders>
                <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" enabled="true" part-id="P">
                    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
                </feeder>
            </feeders>
            <nozzle-tips>
                <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T">
                    <method-part-on>Absolute</method-part-on>
                    <method-part-off>Absolute</method-part-off>
                </nozzle-tip>
            </nozzle-tips>
        </machine>
    </openpnp-machine>"#;

    fn fixture(machine: &str) -> (tempfile::TempDir, JobPlan) {
        let config = tempfile::tempdir().unwrap();
        fs::write(config.path().join("machine.xml"), machine).unwrap();
        fs::write(
            config.path().join("parts.xml"),
            r#"<openpnp-parts><part id="P" package-id="PK" height="1" height-units="Millimeters"/></openpnp-parts>"#,
        )
        .unwrap();
        fs::write(
            config.path().join("packages.xml"),
            r#"<openpnp-packages><package id="PK"><compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids></package></openpnp-packages>"#,
        )
        .unwrap();
        let mut job = JobPlan::default();
        job.placements = vec![PlacementTarget {
            board_id: "B".into(),
            placement_id: "P1".into(),
            part_id: Some("P".into()),
            side: Side::Top,
            enabled: true,
            already_placed: false,
            rank: 0,
            frame_rotation_deg: 0.0,
            pose: Pose {
                x_mm: 100.0,
                y_mm: 90.0,
                z_mm: -5.0,
                rotation_deg: 90.0,
            },
        }];
        (config, job)
    }

    fn reported() -> PositionReport {
        let axes = [
            ("x", "X", 11.0),
            ("y", "Y", 22.0),
            ("z", "Z", -4.0),
            ("c", "C", 5.0),
        ]
        .into_iter()
        .map(|(id, letter, coordinate)| ReportedAxis {
            axis_id: id.into(),
            letter: letter.into(),
            unit: if letter == "C" {
                AxisUnit::Degrees
            } else {
                AxisUnit::Millimeters
            },
            coordinate,
        })
        .collect();
        PositionReport {
            axes,
            controller_line: String::new(),
        }
    }

    fn check_move(action: &LiveAction, expected: &[(&str, f64)]) {
        let LiveAction::Move { movement, axes, .. } = action else {
            panic!("expected motion, found {action:?}");
        };
        assert_eq!(movement.driver_id, "D");
        let actual: Vec<_> = axes
            .iter()
            .map(|axis| (axis.letter.as_deref().unwrap(), axis.coordinate))
            .collect();
        assert_eq!(actual, expected);
    }

    fn paired_machine() -> String {
        MACHINE
            .replace(
                r#"<soft-limit-high units="Millimeters" value="2"/>"#,
                r#"<soft-limit-high units="Millimeters" value="10"/>"#,
            )
            .replace(
                r#"<safe-zone-low units="Millimeters" value="0"/>"#,
                r#"<safe-zone-low units="Millimeters" value="-1"/>"#,
            )
            .replace(
                r#"<safe-zone-high units="Millimeters" value="0"/>"#,
                r#"<safe-zone-high units="Millimeters" value="1"/>"#,
            )
            .replace("</axes>", r#"
                <axis class="org.openpnp.machine.reference.axis.ReferenceMappedAxis" id="inverted" type="Z" input-axis-id="z">
                  <map-output-1 units="Millimeters" value="-1"/>
                </axis>
                <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="r" type="Rotation" driver-id="D" letter="A"/>
              </axes>"#)
            .replace("</nozzles>", r#"
                <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2" rotation-mode="PlacementAngle" axis-X-id="x" axis-Y-id="y" axis-Z-id="inverted" axis-rotation-id="r" current-nozzle-tip-id="T2">
                  <compatible-nozzle-tip-ids><string>T2</string></compatible-nozzle-tip-ids>
                  <vacuum-actuator-name>Valve2</vacuum-actuator-name>
                </nozzle>
              </nozzles>"#)
            .replace("</actuators>", r#"
                <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="V2" name="Valve2" driver-id="D" value-type="Boolean"/>
              </actuators>"#)
            .replace("</nozzle-tips>", r#"
                <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T2">
                    <method-part-on>Absolute</method-part-on>
                    <method-part-off>Absolute</method-part-off>
                </nozzle-tip>
              </nozzle-tips>"#)
            .replace("{C:C%.4f}", "{C:C%.4f} {A:A%.4f}")
            .replace("</driver>", r#"
                <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="V2"><text>{True:M42 P4 S1}{False:M42 P4 S0}</text></command>
              </driver>"#)
            .replace("</feeders>", r#"
                <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F2" enabled="true" part-id="Q">
                  <location units="Millimeters" x="31" y="36" z="-3" rotation="37.5"/>
                </feeder>
              </feeders>"#)
    }

    fn paired_fixture(machine: &str) -> (tempfile::TempDir, JobPlan) {
        let (config, mut job) = two_placements(machine);
        job.placements[1].part_id = Some("Q".into());
        job.placements[1].rank = 1;
        let parts = config.path().join("parts.xml");
        let packages = config.path().join("packages.xml");
        fs::write(&parts, fs::read_to_string(&parts).unwrap().replace("</openpnp-parts>",
            r#"<part id="Q" package-id="PK2" height="1" height-units="Millimeters"/></openpnp-parts>"#)).unwrap();
        fs::write(&packages, fs::read_to_string(&packages).unwrap().replace("</openpnp-packages>",
            r#"<package id="PK2"><compatible-nozzle-tip-ids><string>T2</string></compatible-nozzle-tip-ids></package></openpnp-packages>"#)).unwrap();
        (config, job)
    }

    fn backlash_machine(x_upper: f64, y_lower: f64) -> String {
        [
            ("x", "X", 11.0, 0.05187, -100.0, x_upper),
            ("y", "Y", 22.0, 0.06885, y_lower, 200.0),
        ]
        .into_iter()
        .fold(
            MACHINE.to_owned(),
            |machine, (id, letter, home, offset, low, high)| {
                let base =
                    format!(r#"id="{id}" type="{letter}" driver-id="D" letter="{letter}"/>"#);
                machine.replace(
                    &base,
                    &format!(
                        r#"
                  id="{id}" type="{letter}" driver-id="D" letter="{letter}"
                  backlash-compensation-method="DirectionalSneakUp" backlash-speed-factor="0.25"
                  soft-limit-low-enabled="true" soft-limit-high-enabled="true">
                    <home-coordinate units="Millimeters" value="{home}"/>
                    <backlash-offset units="Millimeters" value="{offset}"/>
                    <sneak-up-offset units="Millimeters" value="0.113137"/>
                    <feedrate-per-second units="Millimeters" value="4"/>
                    <soft-limit-low units="Millimeters" value="{low}"/>
                    <soft-limit-high units="Millimeters" value="{high}"/>
                  </axis>"#
                    ),
                )
            },
        )
    }

    #[test]
    fn sneaks_into_directional_targets_and_preserves_offsets_through_z_moves() {
        let (config, job) = two_placements(&backlash_machine(200.0, -100.0));
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let steps = plan.commands(&reported()).unwrap();
        check_move(
            &steps[1][0],
            &[("C", -52.5), ("X", 29.9387), ("Y", 34.9557)],
        );
        check_move(&steps[1][1], &[("X", 30.0519), ("Y", 35.0688)]);
        let LiveAction::Move { movement, .. } = &steps[1][1] else {
            panic!("missing sneak-up")
        };
        let feed = movement.commands[0].split_whitespace().last().unwrap()[1..]
            .parse::<f64>()
            .unwrap();
        assert!((84.8..84.9).contains(&feed), "{}", movement.commands[0]);
        check_move(&steps[1][3], &[("Z", -3.0)]);
        // Return toward the feeder in the opposite direction. No offset is applied.
        check_move(
            &steps[4][0],
            &[("C", -52.5), ("X", 30.1131), ("Y", 35.1131)],
        );
        check_move(&steps[4][1], &[("X", 30.0), ("Y", 35.0)]);
        let mut away = reported();
        away.axes[0].coordinate += 0.01;
        assert!(format!("{:#}", plan.commands(&away).unwrap_err()).contains("configured home"));
    }

    #[test]
    fn short_same_direction_sneak_keeps_stationary_axis_at_its_corrected_position() {
        let (config, mut job) = fixture(&backlash_machine(200.0, -100.0));
        job.placements[0].pose.x_mm = 30.01;
        job.placements[0].pose.y_mm = 35.0;
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        // Rotation can finish while both linear axes hold their last corrected position.
        check_move(&steps[2][1], &[("C", 0.0), ("X", 30.0519), ("Y", 35.0688)]);
        check_move(&steps[2][2], &[("X", 30.0619)]);
        check_move(&steps[2][3], &[("Z", -4.0)]);
    }

    #[test]
    fn rejects_backlash_coordinates_outside_limits_and_rapid_sneak_up() {
        for (machine, reason) in [
            (
                backlash_machine(100.01, -100.0),
                "backlash corrected target",
            ),
            (
                backlash_machine(200.0, 34.98).replace(r#"value="22""#, r#"value="34.98""#),
                "backlash preposition",
            ),
            (
                backlash_machine(200.0, -100.0).replace("<text>G1 ", "<text>G0 "),
                "requires G1",
            ),
        ] {
            let (config, job) = fixture(&machine);
            let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
                .err()
                .unwrap();
            assert!(format!("{error:#}").contains(reason), "{error:#}");
        }
    }

    #[test]
    fn uses_raw_rotational_reports_and_accepts_zero_effect_z_backlash() {
        let machine = MACHINE
            .replace(
                r#"letter="C"/>"#,
                r#"letter="C" invert-linear-rotational="true"/>"#,
            )
            .replace(
                r#"letter="Z" safe-zone"#,
                r#"letter="Z" backlash-compensation-method="DirectionalCompensation" safe-zone"#,
            )
            .replace(
                "<safe-zone-low",
                r#"<backlash-offset units="Millimeters" value="0"/><safe-zone-low"#,
            );
        let (config, job) = fixture(&machine);
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let mut position = reported();
        position
            .axes
            .iter_mut()
            .find(|axis| axis.letter == "C")
            .unwrap()
            .coordinate = -725.0;
        let motion = plan.start(&position).unwrap();
        assert_eq!(
            motion
                .current
                .iter()
                .find(|axis| axis.letter.as_deref() == Some("C"))
                .unwrap()
                .coordinate,
            -725.0
        );
        let steps = plan.commands(&position).unwrap();
        check_move(&steps[0][0], &[("Z", 0.0)]);
        check_move(&steps[1][0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);

        let machine = machine.replace(
            r#"<backlash-offset units="Millimeters" value="0"/>"#,
            r#"<backlash-offset units="Millimeters" value="0.05"/>"#,
        );
        let (config, job) = fixture(&machine);
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("axis z needs unsupported backlash compensation"));
    }

    #[test]
    fn alternates_opposing_nozzles_with_both_clear_for_each_traverse() {
        let (config, job) = paired_fixture(&paired_machine());
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        assert_eq!(plan.nozzle_ids(), ["N", "N2"]);
        let mut position = reported();
        assert!(
            plan.commands(&position)
                .unwrap_err()
                .to_string()
                .contains("missing mapped axis r")
        );
        position.axes.push(ReportedAxis {
            axis_id: "r".into(),
            letter: "A".into(),
            unit: AxisUnit::Degrees,
            coordinate: 17.0,
        });
        let steps = plan.commands(&position).unwrap();
        check_move(&steps[0][0], &[("Z", -1.0)]);
        for (index, expected) in [(1, "N"), (2, "N2")] {
            assert!(
                matches!(&steps[0][index], LiveAction::CheckVacuum { nozzle_id, holding: false } if nozzle_id == expected)
            );
        }
        check_move(&steps[1][0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        check_move(&steps[1][2], &[("Z", -3.0)]);
        check_move(&steps[2][4], &[("Z", -1.0)]);

        let second_pick = &steps[4];
        check_move(&second_pick[0], &[("Z", 1.0)]);
        check_move(&second_pick[1], &[("A", -52.5), ("X", 31.0), ("Y", 36.0)]);
        check_move(&second_pick[3], &[("Z", 3.0)]);
        assert!(
            matches!(&second_pick[4], LiveAction::OpenPickVacuum { action, .. } if action.actuator_id == "V2" && action.on)
        );
        check_move(&second_pick[5], &[("Z", 1.0)]);
        assert!(
            matches!(&second_pick[6], LiveAction::CheckVacuum { nozzle_id, holding: true } if nozzle_id == "N2")
        );
        check_move(&steps[5][2], &[("Z", 4.0)]);
        check_move(&steps[5][4], &[("Z", 1.0)]);
        assert!(
            matches!(&steps[5][5], LiveAction::CheckVacuum { nozzle_id, holding: false } if nozzle_id == "N2")
        );
    }

    #[test]
    fn refuses_unsafe_two_nozzle_z_configurations() {
        for (machine, reason) in [
            (
                paired_machine().replace(
                    r#"<map-output-1 units="Millimeters" value="-1"/>"#,
                    r#"<map-output-1 units="Millimeters" value="2"/>"#,
                ),
                "linear inversion",
            ),
            (
                paired_machine().replace(r#"axis-Z-id="inverted""#, r#"axis-Z-id="z""#),
                "one direct and one inverted Z mapping",
            ),
        ] {
            let (config, job) = paired_fixture(&machine);
            let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
                .err()
                .expect("unsafe paired-nozzle configuration was accepted");
            assert!(format!("{error:#}").contains(reason), "{error:#}");
        }
    }

    #[test]
    fn minimal_rotation_reloads_post_feed_angle_and_keeps_winding_through_bottom_place() {
        let machine = MACHINE
            .replace("PlacementAngle", "MinimalRotation")
            .replace(
                r#"ReferenceTubeFeeder" id="F""#,
                r#"ReferenceAutoFeeder" id="F" move-before-feed="true" actuator-name="Advance" actuator-value="1""#,
            );
        let (config, job) = fixture(&machine);
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let mut initial = reported();
        initial
            .axes
            .iter_mut()
            .find(|axis| axis.letter == "C")
            .unwrap()
            .coordinate = 725.0;
        let mut motion = plan.start(&initial).unwrap();
        let feed = plan.compile_step(0, &mut motion, None).unwrap();
        check_move(&feed[2], &[("C", 725.0), ("X", 30.0), ("Y", 35.0)]);
        assert!(plan.pick_needs_rotation_report(1));

        let mut after_feed = initial;
        for axis in &mut after_feed.axes {
            axis.coordinate = match axis.letter.as_str() {
                "X" => 30.0,
                "Y" => 35.0,
                "Z" => 0.0,
                "C" => 730.0,
                _ => unreachable!(),
            };
        }
        after_feed.axes[0].coordinate += 1.0;
        assert!(
            plan.refresh_pick_rotation(1, &mut motion, &after_feed)
                .is_err()
        );
        after_feed.axes[0].coordinate -= 1.0;
        plan.refresh_pick_rotation(1, &mut motion, &after_feed)
            .unwrap();
        let pick = plan.compile_step(1, &mut motion, None).unwrap();
        check_move(&pick[1], &[("Z", -3.0)]);

        let inspection = plan
            .bottom_inspection(
                2,
                &mut motion,
                Pose {
                    x_mm: 80.0,
                    y_mm: 80.0,
                    z_mm: -2.0,
                    ..Pose::default()
                },
            )
            .unwrap();
        check_move(
            &inspection.approach[0],
            &[("C", 730.0), ("X", 80.0), ("Y", 80.0)],
        );
        assert_eq!(inspection.desired.rotation_deg, 90.0);
        let correction = Pose {
            rotation_deg: 63.0,
            ..inspection.desired
        };
        let place = plan.compile_step(2, &mut motion, Some(correction)).unwrap();
        check_move(&place[1], &[("C", 783.0), ("X", 100.0), ("Y", 90.0)]);
        check_move(&place[4], &[("Z", 0.0)]);
    }

    #[test]
    fn splits_live_motion_and_checks_vacuum_while_retracted() {
        let (config, job) = fixture(MACHINE);
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let steps = plan.commands(&reported()).unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].len(), 2);
        check_move(&steps[0][0], &[("Z", 0.0)]);
        assert!(matches!(
            steps[0][1],
            LiveAction::CheckVacuum { holding: false, .. }
        ));

        let pick = &steps[1];
        assert_eq!(pick.len(), 6);
        check_move(&pick[0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        assert!(matches!(
            pick[1],
            LiveAction::CheckVacuum { holding: false, .. }
        ));
        check_move(&pick[2], &[("Z", -3.0)]);
        assert!(
            matches!(&pick[3], LiveAction::OpenPickVacuum { action, .. } if action.actuator_id == "V" && action.on)
        );
        check_move(&pick[4], &[("Z", 0.0)]);
        assert!(matches!(
            pick[5],
            LiveAction::CheckVacuum { holding: true, .. }
        ));

        let place = &steps[2];
        assert_eq!(place.len(), 6);
        assert!(matches!(
            place[0],
            LiveAction::CheckVacuumBeforePlace { .. }
        ));
        check_move(&place[1], &[("C", 0.0), ("X", 100.0), ("Y", 90.0)]);
        check_move(&place[2], &[("Z", -4.0)]);
        assert!(
            matches!(&place[3], LiveAction::Actuate(action) if action.actuator_id == "V" && !action.on)
        );
        check_move(&place[4], &[("Z", 0.0)]);
        assert!(matches!(
            place[5],
            LiveAction::CheckVacuum { holding: false, .. }
        ));
    }

    #[test]
    fn prerotates_nozzle_before_traverse_only_when_saved_job_processor_enables_it() {
        let processor = |value: &str| {
            MACHINE.replace(
                r#"<machine class="org.openpnp.machine.reference.ReferenceMachine">"#,
                &format!(
                    r#"<machine class="org.openpnp.machine.reference.ReferenceMachine"><pnp-job-processor pre-rotate-all-nozzles="{value}"/>"#
                ),
            )
        };

        let (config, job) = fixture(&processor("true"));
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let steps = plan.commands(&reported()).unwrap();
        let pick = &steps[1];
        assert_eq!(pick.len(), 7);
        check_move(&pick[0], &[("C", -52.5)]);
        check_move(&pick[1], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        assert!(matches!(
            pick[2],
            LiveAction::CheckVacuum { holding: false, .. }
        ));
        let place = &steps[2];
        assert_eq!(place.len(), 7);
        check_move(&place[1], &[("C", 0.0)]);
        check_move(&place[2], &[("C", 0.0), ("X", 100.0), ("Y", 90.0)]);

        for machine in [processor("false"), MACHINE.to_owned()] {
            let (config, job) = fixture(&machine);
            let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
            let steps = plan.commands(&reported()).unwrap();
            assert_eq!(steps[1].len(), 6);
            check_move(&steps[1][0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
            assert_eq!(steps[2].len(), 6);
            assert!(matches!(
                steps[2][0],
                LiveAction::CheckVacuumBeforePlace { .. }
            ));
            check_move(&steps[2][1], &[("C", 0.0), ("X", 100.0), ("Y", 90.0)]);
        }
    }

    #[test]
    fn renders_pre_move_commands_from_reported_positions_and_rejects_flag_conflict() {
        let pre_move = MACHINE
            .replace(
                r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters">"#,
                r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters" supporting-pre-move="true" using-letter-variables="false">"#,
            )
            .replace("{C:C%.4f}", "{Rotation:C%.4f}")
            .replace(
                r#"id="x" type="X" driver-id="D" letter="X"/>"#,
                r#"id="x" type="X" driver-id="D" letter="X"><pre-move-command>M42 P9 S{Coordinate:%.3f}</pre-move-command></axis>"#,
            );
        let (config, job) = fixture(&pre_move);
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let steps = plan.commands(&reported()).unwrap();
        let LiveAction::Move { movement, .. } = &steps[1][0] else {
            panic!("expected pick approach move");
        };
        assert_eq!(movement.pre_move_commands, ["M42 P9 S11.000"]);

        let conflict = MACHINE.replace(
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters">"#,
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters" supporting-pre-move="true" using-letter-variables="true">"#,
        );
        let (config, job) = fixture(&conflict);
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(
            format!("{error:#}")
                .contains("cannot enable both using-letter-variables and supporting-pre-move")
        );
    }

    #[test]
    fn verifies_rounded_horizontal_coordinates_against_controller_limits() {
        let x_axis = r#"id="x" type="X" driver-id="D" letter="X""#;
        let limited = MACHINE.replacen(&format!("{x_axis}/>"), &format!("{x_axis} soft-limit-high-enabled=\"true\"><soft-limit-high units=\"Millimeters\" value=\"100.00008\"/></axis>"), 1);
        let (config, mut job) = fixture(&limited);
        job.placements[0].pose.x_mm = 99.123456;
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let steps = plan.commands(&reported()).unwrap();
        check_move(&steps[2][1], &[("C", 0.0), ("X", 99.1235), ("Y", 90.0)]);
        check_move(&steps[2][2], &[("Z", -4.0)]);

        job.placements[0].pose.x_mm = 100.00008;
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("target 100.0001 exceeds soft limits"));
    }

    #[test]
    fn moves_before_feeding_and_checks_pick_before_post_pick_actuation() {
        let (config, job) = fixture(&MACHINE.replace(
            r#"ReferenceTubeFeeder" id="F""#,
            r#"ReferenceAutoFeeder" id="F" move-before-feed="true" actuator-name="Advance" actuator-value="1" post-pick-actuator-name="Reset" post-pick-actuator-value="1""#,
        ));
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        let feed = &steps[0];
        assert_eq!(feed.len(), 4);
        check_move(&feed[0], &[("Z", 0.0)]);
        assert!(matches!(
            feed[1],
            LiveAction::CheckVacuum { holding: false, .. }
        ));
        check_move(&feed[2], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        assert!(matches!(&feed[3], LiveAction::Actuate(action) if action.actuator_id == "A"));
        let pick = &steps[1];
        assert_eq!(pick.len(), 6);
        assert!(matches!(
            pick[0],
            LiveAction::CheckVacuum { holding: false, .. }
        ));
        check_move(&pick[1], &[("Z", -3.0)]);
        check_move(&pick[3], &[("Z", 0.0)]);
        assert!(matches!(
            pick[4],
            LiveAction::CheckVacuum { holding: true, .. }
        ));
        assert!(matches!(&pick[5], LiveAction::Actuate(action) if action.actuator_id == "R"));
    }

    #[test]
    fn rapid_feeder_compiles_string_actuation_action() {
        let machine = MACHINE
            .replace(
                r#"org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F""#,
                r#"org.openpnp.machine.rapidplacer.RapidFeeder" id="F" address="A1" pitch="8""#,
            )
            .replace(
                "</actuators>",
                r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="SR" name="RAPIDFEEDER" driver-id="D" value-type="String"/></actuators>"#,
            )
            .replace(
                "</driver>",
                r#"<command type="ACTUATE_STRING_COMMAND" head-mountable-id="SR"><text>RAPID {Id} {StringValue}</text></command></driver>"#,
            );
        let (config, job) = fixture(&machine);
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        let action = steps[0]
            .iter()
            .find_map(|action| match action {
                LiveAction::ActuateString(action) => Some(action),
                _ => None,
            })
            .expect("missing RapidFeeder live actuation");
        assert_eq!(action.actuator_id, "SR");
        assert_eq!(action.commands, ["RAPID SR A1 8"]);
        assert_eq!(action.value, "A1 8");
    }

    #[test]
    fn disabled_auto_feed_keeps_pick_approach_and_post_pick_action() {
        let (config, job) = fixture(&MACHINE.replace(
            r#"ReferenceTubeFeeder" id="F""#,
            r#"ReferenceAutoFeeder" id="F" feed-options="Disable" move-before-feed="true" post-pick-actuator-name="Reset" post-pick-actuator-value="1""#,
        ));
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        assert_eq!(steps[0].len(), 2);
        check_move(&steps[0][0], &[("Z", 0.0)]);
        check_move(&steps[1][0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        check_move(&steps[1][2], &[("Z", -3.0)]);
        assert!(
            matches!(steps[1].last(), Some(LiveAction::Actuate(action)) if action.actuator_id == "R")
        );
        assert!(!steps.iter().flatten().any(|action| matches!(action,
            LiveAction::Actuate(action) if action.actuator_id == "A")));
    }

    #[test]
    fn refuses_unsafe_template_and_incomplete_position_report() {
        let bad_template = MACHINE.replace("<text>G1 ", "<text>G1 X1 ");
        let (config, job) = fixture(&bad_template);
        assert!(LivePlan::prepare(&job, config.path(), "D", 120.0).is_err());

        let (config, job) = fixture(MACHINE);
        let plan = LivePlan::prepare(&job, config.path(), "D", 120.0).unwrap();
        let mut position = reported();
        position.axes.retain(|axis| axis.letter != "Z");
        assert!(
            plan.commands(&position)
                .unwrap_err()
                .to_string()
                .contains("missing mapped axis z")
        );
    }

    const TUBE_FEEDER: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" enabled="true" part-id="P">
                    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
                </feeder>"#;

    fn feeder(machine: &str, replacement: &str) -> String {
        machine.replace(TUBE_FEEDER, replacement)
    }

    fn tray(attributes: &str) -> String {
        format!(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTrayFeeder" id="F" enabled="true" part-id="P" {attributes}>
                    <location units="Millimeters" x="30" y="35" z="-3" rotation="37.5"/>
                    <offsets units="Millimeters" x="10" y="0"/>
                </feeder>"#
        )
    }

    fn two_placements(machine: &str) -> (tempfile::TempDir, JobPlan) {
        let (config, mut job) = fixture(machine);
        let first = job.placements[0].clone();
        job.placements.push(PlacementTarget {
            placement_id: "P2".into(),
            pose: Pose {
                x_mm: 110.0,
                ..first.pose
            },
            ..first
        });
        (config, job)
    }

    #[test]
    fn feeds_each_tray_pocket_in_order() {
        let (config, job) = two_placements(&feeder(
            MACHINE,
            &tray(r#"tray-count-x="2" tray-count-y="1""#),
        ));
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        assert_eq!(steps.len(), 6);
        // Advancing a tray is bookkeeping, so only the first operation moves.
        assert_eq!(steps[0].len(), 2);
        assert!(steps[3].is_empty());
        check_move(&steps[1][0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        check_move(&steps[4][0], &[("C", -52.5), ("X", 40.0), ("Y", 35.0)]);
    }

    #[test]
    fn resumes_a_tray_at_its_saved_feed_count() {
        let machine = feeder(
            MACHINE,
            &tray(r#"tray-count-x="3" tray-count-y="1" feed-count="1""#),
        );
        let (config, job) = two_placements(&machine);
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        check_move(&steps[1][0], &[("C", -52.5), ("X", 40.0), ("Y", 35.0)]);
        check_move(&steps[4][0], &[("C", -52.5), ("X", 50.0), ("Y", 35.0)]);
    }

    #[test]
    fn advances_a_rotated_tray_across_its_columns() {
        let rotated = feeder(
            MACHINE,
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder" id="F" enabled="true" part-id="P" tray-count-cols="2" tray-count-rows="2" component-rotation-in-tray="45">
                    <location units="Millimeters" x="30" y="35" z="-3" rotation="0"/>
                    <offsets units="Millimeters" x="10" y="10"/>
                </feeder>"#,
        );
        let (config, job) = two_placements(&rotated);
        let steps = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .unwrap()
            .commands(&reported())
            .unwrap();
        // A rotated tray fills one column before the next, so the second pocket keeps Y.
        check_move(&steps[1][0], &[("C", -45.0), ("X", 30.0), ("Y", 35.0)]);
        check_move(&steps[4][0], &[("C", -45.0), ("X", 40.0), ("Y", 35.0)]);
    }

    #[test]
    fn refuses_live_feeders_that_advance_untracked_pockets() {
        let strip = feeder(
            MACHINE,
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="F" enabled="true" part-id="P" standard-eia481="true" max-feed-count="4">
                    <location units="Millimeters" x="30" y="35" z="-3"/>
                    <reference-hole-location units="Millimeters" x="10" y="10" z="-3"/>
                    <last-hole-location units="Millimeters" x="18.2" y="10" z="-3"/>
                    <part-pitch units="Millimeters" value="2"/>
                </feeder>"#,
        );
        let (config, job) = fixture(&strip);
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("camera alignment"));
    }

    #[test]
    fn rejects_multiple_heads_loaded_by_the_machine_model() {
        let machine = MACHINE.replace(
            "</heads>",
            r#"<head class="org.openpnp.machine.reference.ReferenceHead" id="H2"/></heads>"#,
        );
        let (config, job) = fixture(&machine);
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(
            format!("{error:#}").contains("live jobs require one heads entry"),
            "{error:#}"
        );
    }

    #[test]
    fn validates_the_configured_driver_and_head_class_from_models() {
        let (config, job) = fixture(MACHINE);
        let error = LivePlan::prepare(&job, config.path(), "D2", 120.0)
            .err()
            .unwrap();
        assert!(
            format!("{error:#}").contains("live job driver does not match the configured driver"),
            "{error:#}"
        );

        let machine = MACHINE.replace(
            "org.openpnp.machine.reference.ReferenceHead",
            "org.openpnp.machine.reference.UnsupportedHead",
        );
        let (config, job) = fixture(&machine);
        let error = LivePlan::prepare(&job, config.path(), "D", 120.0)
            .err()
            .unwrap();
        assert!(
            format!("{error:#}")
                .contains("live jobs require org.openpnp.machine.reference.ReferenceHead"),
            "{error:#}"
        );
    }
}
