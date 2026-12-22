//! Live execution with a durable record of confirmed operations.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    DeferredRetrySnapshot, RunState,
    bottom_alignment::correct_bottom_place,
    interrupting,
    live_bottom_camera::{LiveBottomCamera, max_pick_tolerance_for_tip},
    live_plan::{LiveAction, LiveMotion, LivePlan, PositionConfirmation},
    live_strip_camera::{LiveStripCamera, LiveVision},
    live_tray::TrayCursors,
    live_vacuum::LiveVacuum,
    photon::LivePhoton,
};
use crate::{
    configuration::Configuration,
    controller::{ConnectedController, ControllerQuery},
    gcode::GcodeConfiguration,
    geometry::Pose,
    job::{
        JobPlan, PlacementStateChange, check_job_dependencies, update_placement_snapshot,
        write_new_job,
    },
    machine::MachineConfiguration,
    model::{ID_SEPARATOR, ReferenceActuator, ReferenceDriver},
    simulation::OwnedOperation,
    xml,
};

pub struct LiveJobOptions<'a> {
    pub source: &'a Path,
    pub configuration: &'a Path,
    pub output: &'a Path,
    pub driver_id: &'a str,
    pub serial_port: Option<&'a str>,
    pub strip_camera_device: Option<&'a str>,
    pub bottom_camera_device: Option<&'a str>,
    pub vision_port: u16,
    pub feed_mm_per_min: f64,
}

pub struct LiveRegistrationOptions<'a> {
    pub camera_id: &'a str,
    pub device: &'a str,
    pub holders: &'a [String],
    pub diameter_mm: f64,
    pub search_radius_mm: f64,
}

/// Return the driver ID of a machine with a single configured driver.
pub fn configured_live_driver(configuration: &Path) -> Result<String> {
    xml::read(
        &configuration.join("machine.xml"),
        "openpnp-machine",
        |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let mut drivers = xml::elements(machine, "drivers");
            let driver = drivers.next().context("missing machine driver")?;
            ensure!(
                drivers.next().is_none(),
                "live execution requires one controller driver"
            );
            Ok(ReferenceDriver::parse(driver, None)?.id)
        },
    )
}

/// Execute once against a machine the operator has homed and prepared. A failed
/// or interrupted command leaves the configuration locked for manual recovery.
pub fn execute_live_job(
    job: &JobPlan,
    options: LiveJobOptions<'_>,
    cancelled: impl Fn() -> bool,
) -> Result<usize> {
    execute_live_job_with_progress(job, options, None, cancelled, |_| {})
}

pub fn execute_live_job_with_registration(
    job: &JobPlan,
    options: LiveJobOptions<'_>,
    registration: LiveRegistrationOptions<'_>,
    cancelled: impl Fn() -> bool,
) -> Result<usize> {
    execute_live_job_with_progress(job, options, Some(registration), cancelled, |_| {})
}

fn validate_live_outputs(
    plan: &LivePlan,
    initial: &crate::controller::PositionReport,
    driver_id: &str,
) -> Result<()> {
    let mut boolean_channels = std::collections::HashSet::new();
    let mut numeric_channels = std::collections::HashSet::new();
    let mut string_channels = std::collections::HashSet::new();
    for action in plan.commands(initial)?.iter().flatten() {
        use crate::controller::{
            live_output_channel, live_string_output_channel, validate_live_boolean,
            validate_live_numeric, validate_live_string,
        };
        match action {
            LiveAction::Actuate(action) | LiveAction::OpenPickVacuum { action, .. } => {
                validate_live_boolean(action, driver_id)?;
                for line in &action.commands {
                    boolean_channels.insert(live_output_channel(line)?);
                }
            }
            LiveAction::ActuateNumeric(action) => {
                validate_live_numeric(action, driver_id)?;
                for line in &action.commands {
                    numeric_channels.insert(live_output_channel(line)?);
                }
            }
            LiveAction::ActuateString(action) => {
                validate_live_string(action, driver_id)?;
                for line in &action.commands {
                    string_channels.insert(live_string_output_channel(line)?);
                }
            }
            _ => (),
        }
    }
    ensure!(
        boolean_channels.is_disjoint(&numeric_channels),
        "numeric feeder output shares a controller address with a Boolean actuator"
    );
    ensure!(
        string_channels.is_disjoint(&boolean_channels),
        "String feeder output shares a controller address with a Boolean actuator"
    );
    ensure!(
        string_channels.is_disjoint(&numeric_channels),
        "String feeder output shares a controller address with a numeric feeder"
    );
    Ok(())
}

/// Validate live job inputs without opening the controller or writing a run journal.
pub fn preflight_live_job(
    job: &JobPlan,
    options: LiveJobOptions<'_>,
    registration: Option<LiveRegistrationOptions<'_>>,
    cancelled: impl Fn() -> bool,
) -> Result<usize> {
    run_live_job(job, options, registration, cancelled, |_| {}, true)
}

/// Report the cumulative placement count after each placement has been journaled.
pub fn execute_live_job_with_progress(
    job: &JobPlan,
    options: LiveJobOptions<'_>,
    registration: Option<LiveRegistrationOptions<'_>>,
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(usize),
) -> Result<usize> {
    run_live_job(job, options, registration, cancelled, progress, false)
}

fn run_live_job(
    job: &JobPlan,
    options: LiveJobOptions<'_>,
    registration: Option<LiveRegistrationOptions<'_>>,
    cancelled: impl Fn() -> bool,
    mut progress: impl FnMut(usize),
    preflight_only: bool,
) -> Result<usize> {
    let source = options
        .source
        .canonicalize()
        .context("resolving source job")?;
    let snapshot = job
        .source
        .as_deref()
        .context("live execution requires a plan loaded from a job file")?;
    let source_xml = snapshot.xml.as_str();
    ensure!(
        source == snapshot.path && fs::read_to_string(&source)? == source_xml,
        "source job changed since the live plan was loaded"
    );
    check_job_dependencies(&snapshot.dependencies)?;
    let marks = registration
        .as_ref()
        .map(|settings| super::setup::selected_fiducials(job, settings.holders))
        .transpose()?;
    let machine = options.configuration.join("machine.xml");
    let mut trays = TrayCursors::load(&machine)?;
    let mut plan = LivePlan::prepare_with_camera(
        job,
        options.configuration,
        options.driver_id,
        options.feed_mm_per_min,
        options.strip_camera_device.is_some(),
    )?;
    // Java's fiducial check handles top nesting levels first when fiducial-level
    // is enabled. Ordering the requested marks the same way keeps that runtime
    // behavior without changing which fiducials are checked.
    let marks = marks.map(|mut marks| {
        if plan.run().job_processor().fiducial_level > 0 {
            marks.sort_by_key(|mark| mark.holder_id.matches(ID_SEPARATOR).count());
        }
        marks
    });
    if job.pending().next().is_none() {
        return Ok(0);
    }
    let placements = job
        .pending()
        .map(|target| PlacementStateChange {
            board_id: target.board_id.clone(),
            placement_id: target.placement_id.clone(),
            enabled: None,
            placed: Some(true),
        })
        .collect::<Vec<_>>();
    let completed_xml = update_placement_snapshot(&source, source_xml.to_owned(), &placements)?;
    let position_confirmation = plan.position_confirmation();
    let vacuum = LiveVacuum::load_required(&machine, plan.required_tips(), options.driver_id)?;
    let mut current_tips: HashMap<String, String> = plan
        .initial_tips()
        .iter()
        .filter_map(|(nozzle, tip)| tip.clone().map(|tip| (nozzle.clone(), tip)))
        .collect();
    let mut vision = plan
        .vision_feeders()
        .iter()
        .map(|id| {
            Ok((
                id.clone(),
                LiveVision::load(&machine, id)
                    .with_context(|| format!("loading feeder vision for {id}"))?,
            ))
        })
        .collect::<Result<HashMap<_, _>>>()?;
    let camera = if vision.is_empty() {
        None
    } else {
        let device = options
            .strip_camera_device
            .context("feeder vision needs a camera device")?;
        Some(LiveStripCamera::load(&machine, options.driver_id, device)?)
    };
    let bottom = if LiveBottomCamera::enabled(&machine)? {
        let device = options.bottom_camera_device.context("enabled bottom vision requires --bottom-camera-device or a desktop bottom camera device")?;
        let camera =
            LiveBottomCamera::load(&machine, options.driver_id, device, options.vision_port)?;
        let configuration = Configuration::load(options.configuration)?;
        let mut inspection_poses = HashMap::new();
        for operation in plan.run().operations() {
            if let OwnedOperation::Place { part_id, .. } = operation {
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    inspection_poses.entry(part_id.clone())
                {
                    let height = configuration
                        .part(part_id)
                        .and_then(|part| part.height_mm)
                        .with_context(|| {
                            format!("bottom vision requires a calibrated part height for {part_id}")
                        })?;
                    let pose = camera
                        .nozzle_pose(height, 0.0)
                        .with_context(|| format!("checking bottom vision focus for {part_id}"))?;
                    entry.insert((height, pose));
                }
            }
        }
        let mut tolerances = HashMap::new();
        for (nozzle_id, tips) in plan.required_tips() {
            for tip_id in tips {
                tolerances.insert(
                    (nozzle_id.clone(), tip_id.clone()),
                    max_pick_tolerance_for_tip(&machine, nozzle_id, tip_id)?,
                );
            }
        }
        Some((camera, inspection_poses, tolerances))
    } else {
        None
    };
    let query = ControllerQuery::load(&machine, options.driver_id)?;
    query.validate_live_start()?;
    query.validate_connection(options.serial_port)?;
    ensure!(!cancelled(), "job cancelled before connecting");
    if let Some((camera, _, _)) = &bottom {
        camera.check_service()?;
        ensure!(!cancelled(), "job cancelled during bottom vision preflight");
    }
    #[cfg(windows)]
    {
        let devices = [
            (
                camera
                    .is_some()
                    .then_some(options.strip_camera_device)
                    .flatten(),
                "strip",
            ),
            (
                bottom
                    .is_some()
                    .then_some(options.bottom_camera_device)
                    .flatten(),
                "bottom vision",
            ),
            (
                registration.as_ref().map(|settings| settings.device),
                "fiducial",
            ),
        ];
        let devices = devices
            .into_iter()
            .filter_map(|(device, role)| device.map(|device| (role, device)))
            .collect::<Vec<_>>();
        crate::capture::check_live_devices(&devices)?;
        ensure!(!cancelled(), "job cancelled during DirectShow preflight");
    }
    let prepared_registration = if let Some((settings, marks)) = registration.zip(marks) {
        let options_for_registration = super::setup::FiducialSetupOptions {
            machine: &machine,
            driver_id: options.driver_id,
            serial_port: options.serial_port,
            camera_id: settings.camera_id,
            device: settings.device,
            mark: marks[0],
            feed_mm_per_min: options.feed_mm_per_min,
            diameter_mm: settings.diameter_mm,
            search_radius_mm: settings.search_radius_mm,
        };
        let prepared = super::setup::prepare_fiducials(&options_for_registration, &marks)?;
        Some((options_for_registration, marks, prepared))
    } else {
        None
    };
    if preflight_only {
        trays.ensure_unchanged()?;
        ensure!(
            fs::read_to_string(&source)? == source_xml,
            "source job changed during live preflight"
        );
        check_job_dependencies(&snapshot.dependencies)?;
        return Ok(placements.len());
    }
    let output = new_output(options.source, options.output)?;
    let mut journal_path = output.as_os_str().to_owned();
    journal_path.push(".run.jsonl");
    let journal_path = PathBuf::from(journal_path);
    let mut reservation = Reservation::acquire(options.configuration, &journal_path)?;
    trays.ensure_unchanged()?;
    ensure!(
        fs::read_to_string(&source)? == source_xml,
        "source job changed during live preflight"
    );
    check_job_dependencies(&snapshot.dependencies)?;
    let mut controller = query.connect(options.serial_port)?;
    let mut initial = controller.begin_live()?;
    // Photon feeders discover their slot addresses at runtime, so resolve
    // them before any motion and rebuild the plan with the real pick poses.
    let active_photon = plan
        .run()
        .operations()
        .iter()
        .filter_map(|operation| match operation {
            OwnedOperation::Feed { feeder_id, .. } => Some(feeder_id.clone()),
            _ => None,
        })
        .collect::<std::collections::HashSet<_>>();
    let mut photon = LivePhoton::load(&machine, options.driver_id, &active_photon)?;
    let mut photon_pick_poses = HashMap::new();
    if photon.has_feeders() {
        photon_pick_poses = photon.prepare(&mut controller)?;
        plan = LivePlan::prepare_with_camera_and_photon(
            job,
            options.configuration,
            options.driver_id,
            options.feed_mm_per_min,
            options.strip_camera_device.is_some(),
            &photon_pick_poses,
        )?;
    }
    validate_live_outputs(&plan, &initial, options.driver_id)?;
    if let Some((registration_options, marks, prepared)) = prepared_registration {
        let (measurements, after) = super::setup::capture_fiducials_on_controller(
            &registration_options,
            &marks,
            prepared,
            &mut controller,
            &mut reservation,
            initial,
            &cancelled,
        )?;
        let aligned_job = crate::alignment::Alignment::fit(job, &measurements)
            .context("validating pre-run board registration")?
            .apply(job.clone())?;
        plan = LivePlan::prepare_with_camera_and_photon(
            &aligned_job,
            options.configuration,
            options.driver_id,
            options.feed_mm_per_min,
            options.strip_camera_device.is_some(),
            &photon_pick_poses,
        )?;
        initial = after;
        validate_live_outputs(&plan, &initial, options.driver_id)?;
    }
    ensure!(
        fs::read_to_string(&source)? == source_xml,
        "source job changed before live execution"
    );
    check_job_dependencies(&snapshot.dependencies)?;
    let mut motion = plan.start(&initial)?;
    let mut interlocks = LiveInterlocks::load(&machine, &initial, options.driver_id)?;
    let mut journal = Journal::new(&journal_path)?;
    journal.write(&Record::Run {
        source: source.clone(),
        source_xml: source_xml.to_owned(),
        dependencies: snapshot.dependencies.clone(),
        driver: options.driver_id.to_owned(),
    })?;
    sync_directory(&journal_path)?;
    plan.run_mut().start()?;
    let mut signalers = LiveSignalers::load(&machine, options.configuration);
    signalers.emit(
        crate::routes::JobProcessorState::Running,
        &mut controller,
        options.configuration,
    );
    let mut confirmed = 0;
    for index in 0..plan.run().total_operations() {
        ensure!(!cancelled(), "job cancelled before operation {}", index + 1);
        let operations = plan.run().operations();
        journal.write(&Record::Started {
            index,
            operation: serde_json::to_value(&operations[index])?,
        })?;
        // If a process fails here, even an operation with no confirmed reply
        // may have moved the machine or changed feeder or nozzle state.
        reservation.retain = true;
        let tray_pick = match (
            &operations[index],
            index
                .checked_sub(1)
                .and_then(|previous| operations.get(previous)),
        ) {
            (
                OwnedOperation::Pick {
                    feeder_id,
                    nozzle_id,
                    ..
                },
                Some(OwnedOperation::Feed {
                    feeder_id: feed,
                    pocket: Some(pocket),
                    ..
                }),
            ) if feeder_id == feed => Some((feeder_id.clone(), nozzle_id.clone(), *pocket)),
            _ => None,
        };
        let mut blinds_check = None;
        if let OwnedOperation::Feed { feeder_id, .. } = &operations[index] {
            if matches!(vision.get(feeder_id), Some(LiveVision::Blinds(vision)) if vision.supports_cover_check())
            {
                let nozzle_id = match operations.get(index + 1) {
                    Some(OwnedOperation::Pick { nozzle_id, .. }) => nozzle_id.clone(),
                    _ => anyhow::bail!("Blinds cover check requires a following pick"),
                };
                let Some(LiveVision::Blinds(blinds)) = vision.get(feeder_id) else {
                    unreachable!();
                };
                blinds_check = Some((feeder_id.clone(), nozzle_id, blinds.cover_check_target()?));
            }
        }
        let blinds_pick = match (
            &operations[index],
            index
                .checked_sub(1)
                .and_then(|previous| operations.get(previous)),
        ) {
            (
                OwnedOperation::Pick {
                    feeder_id,
                    nozzle_id,
                    ..
                },
                Some(OwnedOperation::Feed {
                    feeder_id: feed,
                    pocket: Some(pocket),
                    ..
                }),
            ) if feeder_id == feed
                && matches!(vision.get(feeder_id), Some(LiveVision::Blinds(_))) =>
            {
                Some((feeder_id.clone(), nozzle_id.clone(), *pocket))
            }
            _ => None,
        };
        let part_vision_pick = match (
            &operations[index],
            index
                .checked_sub(1)
                .and_then(|previous| operations.get(previous)),
        ) {
            (
                OwnedOperation::Pick {
                    feeder_id,
                    nozzle_id,
                    nominal_pose,
                    ..
                },
                Some(OwnedOperation::Feed {
                    feeder_id: feed, ..
                }),
            ) if feeder_id == feed
                && matches!(vision.get(feeder_id), Some(LiveVision::Part(_))) =>
            {
                Some((feeder_id.clone(), nozzle_id.clone(), *nominal_pose))
            }
            _ => None,
        };
        let skipped_pick = if let OwnedOperation::Pick { feeder_id, .. } = &operations[index] {
            index.checked_sub(1)
                .and_then(|previous| plan.run().step_preview(previous))
                .filter(|feed| {
                    matches!(feed.operation, OwnedOperation::Feed { feeder_id: id, .. } if id == feeder_id)
                        && feed.events().any(|event| matches!(event, super::PreviewEvent::SkipFeed))
                })
                .map(|_| feeder_id.clone())
        } else {
            None
        };
        let bottom_part = match &operations[index] {
            OwnedOperation::Place {
                nozzle_id, part_id, ..
            } if bottom.is_some() => Some((nozzle_id.clone(), part_id.clone())),
            _ => None,
        };
        let result = (|| {
            let mut corrected_pick = None;
            if let Some((feeder, nozzle, target)) = &blinds_check {
                let Some(LiveVision::Blinds(blinds)) = vision.get_mut(feeder) else {
                    anyhow::bail!("missing preflighted Blinds vision for {feeder}");
                };
                let camera = camera
                    .as_ref()
                    .context("missing preflighted feeder camera")?;
                if !blinds.is_calibrated() {
                    calibrate_blinds_vision(
                        blinds,
                        camera,
                        &plan,
                        &mut motion,
                        &mut controller,
                        nozzle,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        position_confirmation,
                        &cancelled,
                    )?;
                }
                let (frame, camera_pose) = capture_vision_frame(
                    camera,
                    &plan,
                    &mut motion,
                    &mut controller,
                    nozzle,
                    *target,
                    &vacuum,
                    &current_tips,
                    &mut photon,
                    &mut interlocks,
                    position_confirmation,
                    &cancelled,
                )?;
                ensure!(
                    blinds.cover_is_open(camera, &frame, camera_pose)?,
                    "Feeder {feeder}: cover is not open. Please open manually."
                );
            }
            if let Some((feeder, nozzle, pocket)) = &blinds_pick {
                let Some(LiveVision::Blinds(blinds)) = vision.get_mut(feeder) else {
                    anyhow::bail!("missing preflighted Blinds vision for {feeder}");
                };
                let camera = camera
                    .as_ref()
                    .context("missing preflighted feeder camera")?;
                if !blinds.is_calibrated() {
                    calibrate_blinds_vision(
                        blinds,
                        camera,
                        &plan,
                        &mut motion,
                        &mut controller,
                        nozzle,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        position_confirmation,
                        &cancelled,
                    )?;
                }
                corrected_pick = Some(blinds.pick_pose(*pocket)?);
            }
            if let Some((feeder, nozzle, pocket)) = &tray_pick {
                if let Some(LiveVision::Strip(vision)) = vision.get_mut(feeder) {
                    let camera = camera
                        .as_ref()
                        .context("missing preflighted strip camera")?;
                    while let Some(observation) = vision.next_observation(*pocket)? {
                        let xy = camera.target_raw_xy(observation);
                        ensure!(!cancelled(), "job cancelled before camera clearance check");
                        camera.verify_clearance(&mut controller, xy)?;
                        let (moves, expected_raw_xy) = plan.camera_xy(&mut motion, nozzle, xy)?;
                        for action in &moves {
                            ensure!(!cancelled(), "job cancelled before camera motion");
                            dispatch(
                                &mut controller,
                                &vacuum,
                                &current_tips,
                                &mut photon,
                                &mut interlocks,
                                action,
                                position_confirmation,
                            )?;
                        }
                        let measured = camera.capture_at(
                            &mut controller,
                            vision,
                            observation,
                            expected_raw_xy,
                            &cancelled,
                        )?;
                        vision.record_hole(observation, measured)?;
                    }
                    corrected_pick = Some(vision.pick_pose(*pocket)?);
                }
            }
            if let Some((feeder, nozzle, nominal_pose)) = &part_vision_pick {
                let Some(LiveVision::Part(part)) = vision.get(feeder) else {
                    anyhow::bail!("missing preflighted part vision for {feeder}");
                };
                let camera = camera
                    .as_ref()
                    .context("missing preflighted feeder camera")?;
                let mut target = part.target_for_pick(*nominal_pose);
                for _ in 0..part.attempts() {
                    let (frame, camera_pose) = capture_vision_frame(
                        camera,
                        &plan,
                        &mut motion,
                        &mut controller,
                        nozzle,
                        target,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        position_confirmation,
                        &cancelled,
                    )?;
                    let Some(found) = camera.locate_part_frame(part, &frame, camera_pose)? else {
                        anyhow::bail!("Feeder {feeder}: No parts found.");
                    };
                    target = found;
                }
                corrected_pick = Some(target);
            }
            let correction = if let (
                Some((nozzle_id, part_id)),
                Some((camera, inspection_poses, tolerances)),
            ) = (&bottom_part, &bottom)
            {
                let &(part_height, focus) = inspection_poses.get(part_id).with_context(|| {
                    format!("missing preflighted bottom vision focus for {part_id}")
                })?;
                let inspection = plan.bottom_inspection(index, &mut motion, focus)?;
                for action in &inspection.approach {
                    ensure!(!cancelled(), "job cancelled before bottom camera motion");
                    dispatch(
                        &mut controller,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        action,
                        position_confirmation,
                    )?;
                }
                let reported = controller.read_position()?;
                let measured_nozzle = plan.checked_bottom_pose(
                    &motion,
                    nozzle_id,
                    &inspection.inspection_axes,
                    &reported,
                )?;
                let max_vision_retries = plan.run().job_processor().max_vision_retries;
                let detection = camera.capture_with_retries(
                    &mut controller,
                    part_height,
                    &cancelled,
                    max_vision_retries,
                );
                for action in &inspection.retract {
                    ensure!(
                        !cancelled(),
                        "job cancelled before bottom camera retraction"
                    );
                    dispatch(
                        &mut controller,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        action,
                        position_confirmation,
                    )?;
                }
                let (frame, detection) = detection?;
                let corrected = correct_bottom_place(
                    &frame,
                    &detection,
                    camera.camera_pose(),
                    measured_nozzle,
                    inspection.desired,
                )?;
                let displacement = (corrected.x_mm - inspection.desired.x_mm)
                    .hypot(corrected.y_mm - inspection.desired.y_mm);
                let tip = current_tips
                    .get(nozzle_id)
                    .with_context(|| format!("missing mounted tip for nozzle {nozzle_id}"))?;
                let tolerance = tolerances
                    .get(&(nozzle_id.clone(), tip.clone()))
                    .with_context(|| {
                        format!(
                            "missing preflighted pick tolerance for nozzle {nozzle_id} tip {tip}"
                        )
                    })?;
                ensure!(
                    displacement <= *tolerance,
                    "bottom alignment correction {displacement:.4} mm exceeds nozzle {nozzle_id} pick tolerance"
                );
                Some(corrected)
            } else {
                corrected_pick
            };
            if plan.pick_needs_rotation_report(index) {
                ensure!(
                    !cancelled(),
                    "job cancelled before MinimalRotation position report"
                );
                let reported = controller.read_position()?;
                plan.refresh_pick_rotation(index, &mut motion, &reported)?;
            }
            let actions = plan.compile_step(index, &mut motion, correction)?;
            plan.run_mut().step(|operation| {
                for action in &actions {
                    ensure!(!cancelled(), "job cancelled between controller actions");
                    dispatch(
                        &mut controller,
                        &vacuum,
                        &current_tips,
                        &mut photon,
                        &mut interlocks,
                        action,
                        position_confirmation,
                    )?;
                }
                if let Some((feeder_id, _, pocket)) = tray_pick {
                    let confirmed = if corrected_pick.is_some() {
                        trays.confirm_observed_pick(&feeder_id, pocket)
                    } else {
                        trays.confirm_pick(&feeder_id, pocket)
                    };
                    confirmed.map_err(|error| {
                        interrupting(format!(
                            "live tray state update failed after controller actions: {error:#}"
                        ))
                    })?;
                }
                if let Some(feeder_id) = &skipped_pick {
                    if !photon.handles(feeder_id) {
                        trays.confirm_skipped_auto_pick(feeder_id).map_err(|error| {
                            interrupting(format!(
                                "live auto-feeder skip state update failed after controller actions: {error:#}"
                            ))
                        })?;
                    }
                }
                match operation {
                    OwnedOperation::UnloadTip { nozzle_id, .. } => {
                        trays.confirm_tip_change(nozzle_id, None).map_err(|error| {
                            interrupting(format!(
                                "live nozzle tip state update failed after controller actions: {error:#}"
                            ))
                        })?;
                        current_tips.remove(nozzle_id);
                    }
                    OwnedOperation::LoadTip { nozzle_id, tip_id } => {
                        trays
                            .confirm_tip_change(nozzle_id, Some(tip_id))
                            .map_err(|error| {
                                interrupting(format!(
                                    "live nozzle tip state update failed after controller actions: {error:#}"
                                ))
                            })?;
                        current_tips.insert(nozzle_id.clone(), tip_id.clone());
                    }
                    _ => {}
                }
                let placement = match operation {
                    OwnedOperation::Place {
                        board_id,
                        placement_id,
                        ..
                    } => Some(ConfirmedPlacement {
                        board_id: board_id.clone(),
                        placement_id: placement_id.clone(),
                    }),
                    _ => None,
                };
                journal
                    .write(&Record::Confirmed { index, placement })
                    .map_err(|error| {
                        interrupting(format!(
                            "live journal confirmation failed after controller actions: {error:#}"
                        ))
                    })
            })
        })();
        if let Err(error) = result {
            signalers.emit(
                crate::routes::JobProcessorState::Error,
                &mut controller,
                options.configuration,
            );
            plan.run_mut().require_reconciliation();
            let deferred = plan.run().deferred_retry_snapshot();
            let failed = Record::Failed {
                index,
                message: format!("{error:#}"),
                deferred: deferred.clone(),
                reconciliation_required: true,
            };
            if let Err(journal_error) = journal.write(&failed) {
                return Err(error).with_context(|| {
                    format!(
                        "live job stopped and could not record the failure in {}: {journal_error:#}; reconcile the machine before clearing {}",
                        journal_path.display(),
                        reservation.path.display()
                    )
                });
            }
            return Err(error).with_context(|| match &deferred {
                Some(deferred) => format!(
                    "live job stopped with a deferred placement retry pending for placement {}:{} on feeder {} (attempt {}/{}, recent feeder faults {:?}, feeder disabled {}); live execution does not replay failed controller actions, reconcile the machine before clearing {} (journal {})",
                    deferred.board_id,
                    deferred.placement_id,
                    deferred.feeder_id,
                    deferred.placement_processing_count,
                    deferred.max_placement_retries,
                    deferred.feeder_faults,
                    deferred.feeder_disabled,
                    reservation.path.display(),
                    journal_path.display()
                ),
                None => format!(
                    "live job stopped; live execution does not replay failed controller actions, reconcile the machine before clearing {} (journal {})",
                    reservation.path.display(),
                    journal_path.display()
                ),
            });
        }
        let count = plan.run().placement_changes().len();
        if count != confirmed {
            confirmed = count;
            progress(confirmed);
        }
    }
    ensure!(
        plan.run().state() == RunState::Completed
            && plan.run().placement_changes().len() == placements.len(),
        "live job ended with incomplete placements"
    );
    ensure!(
        fs::read_to_string(&source)? == source_xml,
        "source job changed during execution; confirmed operations are in {}",
        journal_path.display()
    );
    check_job_dependencies(&snapshot.dependencies).with_context(|| {
        format!(
            "job inputs changed during execution; journal {}",
            journal_path.display()
        )
    })?;
    write_new_job(&output, completed_xml.as_bytes())?;
    journal.write(&Record::Finished)?;
    signalers.emit(
        crate::routes::JobProcessorState::Finished,
        &mut controller,
        options.configuration,
    );
    drop(controller);
    reservation.release()?;
    Ok(placements.len())
}

struct LiveInterlocks {
    bindings: Vec<super::actuator::InterlockBinding>,
    positions: HashMap<String, f64>,
    conditional_last: HashMap<String, Option<bool>>,
}

impl LiveInterlocks {
    fn load(
        machine: &Path,
        initial: &crate::controller::PositionReport,
        driver_id: &str,
    ) -> Result<Self> {
        let bindings = super::actuator::load_interlocks(machine, driver_id)?;
        let positions = initial
            .axes
            .iter()
            .map(|axis| (axis.axis_id.clone(), axis.coordinate))
            .collect();
        Ok(Self {
            bindings,
            positions,
            conditional_last: HashMap::new(),
        })
    }

    fn moved_axes(
        &self,
        axes: &[crate::motion::AxisCoordinate],
    ) -> Vec<crate::motion::AxisCoordinate> {
        axes.iter()
            .filter(|axis| {
                self.bindings
                    .iter()
                    .any(|binding| binding.axis_ids.iter().any(|id| id == &axis.id))
                    && self
                        .positions
                        .get(&axis.id)
                        .is_none_or(|previous| (previous - axis.coordinate).abs() > 1e-9)
            })
            .cloned()
            .collect()
    }

    fn update_positions(&mut self, axes: &[crate::motion::AxisCoordinate]) {
        for axis in axes {
            self.positions.insert(axis.id.clone(), axis.coordinate);
        }
    }

    fn before_move(
        &mut self,
        controller: &mut ConnectedController,
        moved: &[crate::motion::AxisCoordinate],
        nominal_speed: f64,
    ) -> Result<()> {
        self.evaluate(controller, moved, true, nominal_speed)
    }

    fn after_move(
        &mut self,
        controller: &mut ConnectedController,
        moved: &[crate::motion::AxisCoordinate],
        nominal_speed: f64,
    ) -> Result<()> {
        self.evaluate(controller, moved, false, nominal_speed)
    }

    fn evaluate(
        &mut self,
        controller: &mut ConnectedController,
        moved: &[crate::motion::AxisCoordinate],
        before_move: bool,
        nominal_speed: f64,
    ) -> Result<()> {
        if moved.is_empty() {
            return Ok(());
        }
        use crate::model::ActuatorInterlockType::{
            ConfirmInRangeAfterAxesMove, ConfirmInRangeBeforeAxesMove, ConfirmMatchAfterAxesMove,
            ConfirmMatchBeforeAxesMove, SignalAxesMoving, SignalAxesStandingStill,
        };
        let Self {
            bindings,
            conditional_last,
            ..
        } = self;
        for binding in bindings {
            let Some(kind) = binding.monitor.interlock_type else {
                continue;
            };
            let supported = matches!(
                kind,
                ConfirmInRangeBeforeAxesMove
                    | ConfirmInRangeAfterAxesMove
                    | ConfirmMatchBeforeAxesMove
                    | ConfirmMatchAfterAxesMove
                    | SignalAxesMoving
                    | SignalAxesStandingStill
            );
            if !supported {
                continue;
            }
            if !moved
                .iter()
                .any(|axis| binding.axis_ids.iter().any(|id| id == &axis.id))
            {
                continue;
            }
            let conditional = binding
                .conditional_actuator_id
                .as_deref()
                .and_then(|id| controller.actuator_state(id));
            let last = conditional_last
                .entry(binding.actuator_id.clone())
                .or_insert(None);
            let action = {
                let mut read = || -> Result<String> {
                    let query = binding
                        .confirm_query
                        .as_ref()
                        .context("missing interlock confirmation query")?;
                    Ok(controller.read_actuator(query)?.value)
                };
                crate::routes::actuator_runtime::evaluate_interlock(
                    &binding.monitor,
                    &binding.actuator_name,
                    true,
                    before_move,
                    nominal_speed,
                    conditional,
                    last,
                    false,
                    false,
                    &mut read,
                )
                .with_context(|| {
                    format!(
                        "evaluating interlock for actuator {:?}",
                        binding.actuator_id
                    )
                })?
            };
            if let Some(on) = action {
                let actions = binding
                    .signal_actions
                    .as_ref()
                    .context("missing interlock signal actuation")?;
                controller.execute_boolean(if on { &actions[1] } else { &actions[0] })?;
            }
        }
        Ok(())
    }
}

struct LiveSignalers {
    configs: Vec<crate::routes::SignalerConfig>,
    known: HashMap<String, bool>,
    gcode: Option<GcodeConfiguration>,
    actuators: HashMap<String, ReferenceActuator>,
}

impl LiveSignalers {
    fn load(machine_xml: &Path, configuration: &Path) -> Self {
        let configs = fs::read_to_string(machine_xml)
            .ok()
            .and_then(|source| crate::routes::parse_signalers_xml(&source).ok())
            .unwrap_or_default();
        let has_actuators = configs
            .iter()
            .any(|signaler| matches!(signaler.kind, crate::routes::SignalerKind::Actuator { .. }));
        let (gcode, actuators) = if has_actuators {
            match (
                GcodeConfiguration::load(machine_xml),
                MachineConfiguration::load(configuration),
            ) {
                (Ok(gcode), Ok(machine)) => (Some(gcode), machine.reference_actuators().clone()),
                _ => (None, HashMap::new()),
            }
        } else {
            (None, HashMap::new())
        };
        Self {
            configs,
            known: HashMap::new(),
            gcode,
            actuators,
        }
    }

    fn emit(
        &mut self,
        state: crate::routes::JobProcessorState,
        controller: &mut ConnectedController,
        configuration: &Path,
    ) {
        if self.configs.is_empty() {
            return;
        }
        let actions = crate::routes::actuator_runtime::signaler_actions(
            &self.configs,
            state,
            &mut self.known,
        );
        if let Some(gcode) = &self.gcode {
            for (actuator_id, on) in actions {
                let Some(actuator) = self.actuators.get(&actuator_id) else {
                    continue;
                };
                let Ok([off, on_action]) = super::actuator::boolean_actuation(actuator, gcode)
                else {
                    continue;
                };
                let action = if on { &on_action } else { &off };
                let _ = controller.execute_boolean(action);
            }
        }
        for sound in crate::routes::actuator_runtime::signaler_sounds(&self.configs, state) {
            crate::routes::actuator_runtime::play_sound(configuration, sound);
        }
    }
}

fn mounted_vacuum<'a>(
    vacuum: &'a HashMap<(String, String), LiveVacuum>,
    current_tips: &HashMap<String, String>,
    nozzle_id: &str,
) -> Result<&'a LiveVacuum> {
    let tip = current_tips
        .get(nozzle_id)
        .with_context(|| format!("nozzle {nozzle_id} has no mounted tip"))?;
    vacuum
        .get(&(nozzle_id.to_owned(), tip.clone()))
        .with_context(|| {
            format!("missing preflighted nozzle vacuum configuration for {nozzle_id} tip {tip}")
        })
}

#[allow(clippy::too_many_arguments)]
fn capture_vision_frame(
    camera: &LiveStripCamera,
    plan: &LivePlan,
    motion: &mut LiveMotion,
    controller: &mut ConnectedController,
    nozzle: &str,
    target: Pose,
    vacuum: &HashMap<(String, String), LiveVacuum>,
    current_tips: &HashMap<String, String>,
    photon: &mut LivePhoton,
    interlocks: &mut LiveInterlocks,
    position_confirmation: Option<PositionConfirmation>,
    cancelled: &impl Fn() -> bool,
) -> Result<(image::RgbImage, Pose)> {
    let xy = camera.target_raw_xy_for_location(target);
    ensure!(!cancelled(), "job cancelled before camera clearance check");
    camera.verify_clearance(controller, xy)?;
    let (moves, expected_raw_xy) = plan.camera_xy(motion, nozzle, xy)?;
    for action in &moves {
        ensure!(!cancelled(), "job cancelled before camera motion");
        dispatch(
            controller,
            vacuum,
            current_tips,
            photon,
            interlocks,
            action,
            position_confirmation,
        )?;
    }
    camera.capture_frame(controller, target, expected_raw_xy, cancelled)
}

#[allow(clippy::too_many_arguments)]
fn calibrate_blinds_vision(
    blinds: &mut super::live_strip_camera::BlindsVision,
    camera: &LiveStripCamera,
    plan: &LivePlan,
    motion: &mut LiveMotion,
    controller: &mut ConnectedController,
    nozzle: &str,
    vacuum: &HashMap<(String, String), LiveVacuum>,
    current_tips: &HashMap<String, String>,
    photon: &mut LivePhoton,
    interlocks: &mut LiveInterlocks,
    position_confirmation: Option<PositionConfirmation>,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    let targets = blinds.fiducial_targets();
    ensure!(
        !targets.is_empty(),
        "Blinds feeder {} has no initialized fiducial locations",
        blinds.feeder_id
    );
    for (index, target) in targets {
        let (frame, camera_pose) = capture_vision_frame(
            camera,
            plan,
            motion,
            controller,
            nozzle,
            target,
            vacuum,
            current_tips,
            photon,
            interlocks,
            position_confirmation,
            cancelled,
        )?;
        let found = blinds
            .locate_fiducial(camera, &frame, camera_pose, target)?
            .with_context(|| format!("Feeder {}: Fiducial {index} not found.", blinds.feeder_id))?;
        blinds.record_fiducial(index, found)?;
    }
    blinds.finish_calibration()
}

fn dispatch(
    controller: &mut ConnectedController,
    vacuum: &HashMap<(String, String), LiveVacuum>,
    current_tips: &HashMap<String, String>,
    photon: &mut LivePhoton,
    interlocks: &mut LiveInterlocks,
    action: &LiveAction,
    position_confirmation: Option<PositionConfirmation>,
) -> Result<()> {
    match action {
        LiveAction::Move {
            movement,
            axes,
            nominal_speed,
        } => {
            let moved = interlocks.moved_axes(axes);
            interlocks.before_move(controller, &moved, *nominal_speed)?;
            controller.execute_move(movement)?;
            interlocks.update_positions(axes);
            if let Some(confirmation) = position_confirmation {
                let report = controller
                    .read_position()
                    .context("confirming live move endpoint")?;
                for axis in axes {
                    let mut matches = report
                        .axes
                        .iter()
                        .filter(|reported| reported.axis_id == axis.id);
                    let actual = matches
                        .next()
                        .with_context(|| format!("move report omitted axis {}", axis.id))?;
                    let is_safe_z = |coordinate| {
                        confirmation.z_safe_low.is_none_or(|low| coordinate >= low)
                            && confirmation
                                .z_safe_high
                                .is_none_or(|high| coordinate <= high)
                    };
                    let preserves_clearance = !matches!(axis.axis_type, crate::motion::AxisType::Z)
                        || !is_safe_z(axis.coordinate)
                        || is_safe_z(actual.coordinate);
                    ensure!(
                        matches.next().is_none()
                            && axis.letter.as_deref() == Some(actual.letter.as_str())
                            && axis.unit == actual.unit
                            && (axis.coordinate - actual.coordinate).abs() <= 0.02
                            && preserves_clearance,
                        "move endpoint axis {} reported {}, expected {}",
                        axis.id,
                        actual.coordinate,
                        axis.coordinate
                    );
                }
            }
            interlocks.after_move(controller, &moved, *nominal_speed)?;
            Ok(())
        }
        LiveAction::Actuate(action) => controller.execute_boolean(action),
        LiveAction::OpenPickVacuum { nozzle_id, action } => {
            mounted_vacuum(vacuum, current_tips, nozzle_id)?.open_pick_vacuum(controller, action)
        }
        LiveAction::ActuateNumeric(action) => controller.execute_numeric(action),
        LiveAction::ActuateString(action) => controller.execute_string(action),
        LiveAction::PhotonFeed(action) => photon.feed(action, controller),
        LiveAction::Dwell { milliseconds } => {
            std::thread::sleep(std::time::Duration::from_millis(*milliseconds));
            Ok(())
        }
        LiveAction::CheckVacuumBeforePlace { nozzle_id } => {
            mounted_vacuum(vacuum, current_tips, nozzle_id)?.check_part_on_before_place(controller)
        }
        LiveAction::CheckVacuum { nozzle_id, holding } => {
            let vacuum = mounted_vacuum(vacuum, current_tips, nozzle_id)?;
            if *holding {
                vacuum.check_part_on(controller)
            } else {
                vacuum.check_part_off(controller)
            }
        }
        LiveAction::ConfirmTipChangePosition {
            waypoint,
            axes,
            clearance_z,
            ..
        } => {
            let report = controller
                .read_position()
                .context("confirming tip change position")?;
            ensure!(
                report.axes.len() == axes.len(),
                "tip change {waypoint}: controller reported unexpected axes"
            );
            for expected in axes {
                let mut matches = report
                    .axes
                    .iter()
                    .filter(|reported| reported.axis_id == expected.id);
                let actual = matches.next().with_context(|| {
                    format!("tip change {waypoint}: report omitted axis {}", expected.id)
                })?;
                ensure!(
                    matches.next().is_none()
                        && expected.letter.as_deref() == Some(actual.letter.as_str())
                        && expected.unit == actual.unit,
                    "tip change {waypoint}: unexpected controller axis metadata for {}",
                    expected.id
                );
                let tolerance = if matches!(expected.axis_type, crate::motion::AxisType::Z)
                    && expected.coordinate == *clearance_z
                {
                    1e-8
                } else {
                    0.02
                };
                ensure!(
                    (expected.coordinate - actual.coordinate).abs() <= tolerance,
                    "tip change {waypoint}: axis {} reported {}, expected {}",
                    expected.id,
                    actual.coordinate,
                    expected.coordinate
                );
            }
            Ok(())
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Record {
    Run {
        source: PathBuf,
        source_xml: String,
        #[serde(default)]
        dependencies: HashMap<PathBuf, String>,
        driver: String,
    },
    Started {
        index: usize,
        operation: serde_json::Value,
    },
    Confirmed {
        index: usize,
        placement: Option<ConfirmedPlacement>,
    },
    Failed {
        index: usize,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deferred: Option<DeferredRetrySnapshot>,
        #[serde(default)]
        reconciliation_required: bool,
    },
    Finished,
}

#[derive(Serialize, Deserialize)]
struct ConfirmedPlacement {
    board_id: String,
    placement_id: String,
}

struct Journal(File);

impl Journal {
    fn new(path: &Path) -> Result<Self> {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map(Self)
            .with_context(|| format!("creating run journal {}", path.display()))
    }

    fn write(&mut self, record: &Record) -> Result<()> {
        let mut bytes = serde_json::to_vec(record)?;
        bytes.push(b'\n');
        self.0.write_all(&bytes).context("writing run journal")?;
        self.0.sync_all().context("syncing run journal")
    }
}

pub(super) struct Reservation {
    path: PathBuf,
    pub(super) retain: bool,
}

impl Reservation {
    pub(super) fn acquire(configuration: &Path, journal: &Path) -> Result<Self> {
        let path = configuration
            .canonicalize()?
            .join(".openpnp-rust-live.lock");
        let mut file = OpenOptions::new().create_new(true).write(true).open(&path)
            .with_context(|| format!("reserving machine at {}; an existing reservation requires reconciling the previous run", path.display()))?;
        let reservation = Self {
            path,
            retain: false,
        };
        writeln!(file, "{}", journal.display())?;
        file.sync_all()?;
        sync_directory(&reservation.path)?;
        Ok(reservation)
    }

    pub(super) fn release(mut self) -> Result<()> {
        fs::remove_file(&self.path)
            .with_context(|| format!("releasing {}", self.path.display()))?;
        self.retain = true; // Drop must not remove a new reservation.
        Ok(())
    }
}

fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(
        path.parent()
            .context("missing journal or reservation directory")?,
    )?
    .sync_all()
    .with_context(|| format!("syncing directory for {}", path.display()))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.retain {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn new_output(source: &Path, output: &Path) -> Result<PathBuf> {
    let directory = |path: &Path| -> Result<PathBuf> {
        let parent = path
            .parent()
            .filter(|part| !part.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        parent
            .canonicalize()
            .with_context(|| format!("resolving {}", parent.display()))
    };
    let parent = directory(output)?;
    ensure!(
        parent == directory(source)?,
        "save the output job next to the source job"
    );
    let path = parent.join(output.file_name().context("output needs a file name")?);
    match path.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(error).with_context(|| format!("checking {}", path.display())),
        Ok(_) => anyhow::bail!("output already exists: {}", path.display()),
    }
}

/// Export only confirmed placements from an interrupted run. This does not
/// connect to a controller or remove the run's machine reservation.
pub fn recover_confirmed_job(journal: &Path, output: &Path) -> Result<usize> {
    let mut reader = BufReader::new(File::open(journal)?);
    let mut buffer = Vec::new();
    let mut next_record = || -> Result<Option<Record>> {
        buffer.clear();
        reader.read_until(b'\n', &mut buffer)?;
        // A crash can leave an incomplete tail. It is not a confirmation.
        if buffer.last() != Some(&b'\n') {
            return Ok(None);
        }
        Ok(Some(
            serde_json::from_slice(&buffer).context("reading run journal record")?,
        ))
    };
    let Some(Record::Run {
        source,
        source_xml,
        dependencies,
        ..
    }) = next_record()?
    else {
        anyhow::bail!("missing run journal header");
    };
    let output = new_output(&source, output)?;
    let mut changes = Vec::new();
    let mut next_index = 0;
    let mut pending = false;
    while let Some(record) = next_record()? {
        match record {
            Record::Started { index, .. } if !pending && index == next_index => pending = true,
            Record::Confirmed { index, placement } if pending && index == next_index => {
                if let Some(placement) = placement {
                    changes.push(PlacementStateChange {
                        board_id: placement.board_id,
                        placement_id: placement.placement_id,
                        enabled: None,
                        placed: Some(true),
                    });
                }
                pending = false;
                next_index += 1;
            }
            Record::Failed { index, .. } if pending && index == next_index => break,
            Record::Finished if !pending => break,
            _ => anyhow::bail!(
                "invalid run journal sequence at operation {}",
                next_index + 1
            ),
        }
    }
    ensure!(
        fs::read_to_string(&source)? == source_xml,
        "source job changed since the recorded run"
    );
    check_job_dependencies(&dependencies)?;
    let content = if changes.is_empty() {
        source_xml
    } else {
        update_placement_snapshot(&source, source_xml, &changes)?
    };
    check_job_dependencies(&dependencies)?;
    write_new_job(&output, content.as_bytes())?;
    Ok(changes.len())
}
