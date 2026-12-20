//! Offline preview of a passive, uncalibrated reference nozzle-tip changer.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::actuator::unique;
use crate::{
    gcode::{DriverMove, GcodeConfiguration},
    geometry::Pose,
    model::{
        NozzleTip, ReferenceNozzle, VisionCalibration, VisionCalibrationTrigger,
        ZCalibrationTrigger,
    },
    motion::{AxisCoordinate, AxisType, Kinematics},
    xml,
};

#[derive(Debug, Serialize)]
pub struct TipChangePoint {
    pub waypoint: &'static str,
    pub nozzle_pose: Pose,
    pub requested_feed_mm_per_min: f64,
    pub axes: Vec<AxisCoordinate>,
    pub driver_commands: Vec<DriverMove>,
}

/// Preview the rack path from a nozzle already at Safe Z. This passive subset
/// requires saved start and end waypoints and no rack actuators, vision offsets,
/// automatic Z calibration or tip runout calibration.
pub fn preview_tip_change(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
) -> Result<Vec<TipChangePoint>> {
    preview_rack_path(
        machine_xml,
        nozzle_id,
        tip_id,
        unload,
        feed_mm_per_min,
        false,
        None,
    )
}

/// Preview the rack path with known raw-axis coordinates for the first approach.
/// Later waypoints always use the preceding waypoint as their previous position.
pub fn preview_tip_change_with_start(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<TipChangePoint>> {
    preview_rack_path(
        machine_xml,
        nozzle_id,
        tip_id,
        unload,
        feed_mm_per_min,
        false,
        start,
    )
}

/// Preview the rack path using an existing Java slot vision calibration.
pub fn preview_tip_change_with_saved_vision(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
) -> Result<Vec<TipChangePoint>> {
    preview_rack_path(
        machine_xml,
        nozzle_id,
        tip_id,
        unload,
        feed_mm_per_min,
        true,
        None,
    )
}

/// Preview the saved-vision rack path with known coordinates for the first approach.
pub fn preview_tip_change_with_saved_vision_and_start(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<TipChangePoint>> {
    preview_rack_path(
        machine_xml,
        nozzle_id,
        tip_id,
        unload,
        feed_mm_per_min,
        true,
        start,
    )
}

/// Change the saved mounted tip of one nozzle without writing the file.
#[cfg(feature = "controller")]
pub(super) fn update_saved_nozzle_tip(
    source: &str,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
) -> Result<String> {
    let doc = roxmltree::Document::parse(source).context("parsing machine XML")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "expected openpnp-machine"
    );
    let machine = xml::child(root, "machine").context("missing machine")?;
    let head = xml::elements(machine, "heads")
        .next()
        .context("missing default head")?;
    let nozzle = unique(head, "nozzles", "id", nozzle_id)?;
    let current = nozzle.attribute_node("current-nozzle-tip-id");
    let mut updated = source.to_owned();
    if unload {
        let mount = current
            .filter(|attribute| attribute.value() == tip_id)
            .with_context(|| {
                format!("requested unload tip {tip_id} does not match the saved mounted tip on nozzle {nozzle_id}")
            })?;
        updated.replace_range(mount.range(), "");
    } else {
        ensure!(
            current
                .as_ref()
                .is_none_or(|attribute| attribute.value().is_empty()),
            "loading tip {tip_id} requires a saved bare nozzle {nozzle_id}"
        );
        let value = tip_id
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
            .replace('<', "&lt;");
        if let Some(attribute) = current {
            updated.replace_range(attribute.range_value(), &value);
        } else {
            let start = nozzle.range().start;
            let prefix = format!("<{}", nozzle.tag_name().name());
            ensure!(
                source[start..].starts_with(&prefix),
                "qualified nozzle tags are unsupported"
            );
            updated.insert_str(
                start + prefix.len(),
                &format!(" current-nozzle-tip-id=\"{value}\""),
            );
        }
    }
    roxmltree::Document::parse(&updated).context("checking proposed nozzle identity")?;
    Ok(updated)
}

fn preview_rack_path(
    machine_xml: &Path,
    nozzle_id: &str,
    tip_id: &str,
    unload: bool,
    feed_mm_per_min: f64,
    use_saved_vision: bool,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<TipChangePoint>> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "tip change feed must be finite and positive"
    );
    let (waypoints, factors) = xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let nozzle_node = unique(head, "nozzles", "id", nozzle_id)?;
        let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, head_id)?;
        ensure!(
            nozzle.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzle")
                && nozzle.changer_enabled,
            "tip change preview requires a ReferenceNozzle with its changer enabled"
        );
        ensure!(
            nozzle
                .compatible_nozzle_tip_ids
                .iter()
                .any(|id| id == tip_id),
            "nozzle {nozzle_id} does not list tip {tip_id} as compatible"
        );
        let tip_node = unique(machine, "nozzle-tips", "id", tip_id)?;
        let tip = NozzleTip::parse(tip_node)?;
        ensure!(
            tip.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzleTip")
                && !tip
                    .name
                    .as_deref()
                    .unwrap_or(tip_id)
                    .starts_with("unloaded"),
            "tip change preview requires a physical ReferenceNozzleTip"
        );
        ensure!(
            tip.z_calibration_trigger == ZCalibrationTrigger::Manual && !tip.calibration.enabled,
            "calibrated nozzle-tip changer paths are unsupported"
        );
        let vision_mode = tip.vision_calibration;
        let has_offset = tip.vision_calibration_offset.is_some();
        let offset = if use_saved_vision {
            ensure!(
                matches!(
                    vision_mode,
                    VisionCalibration::FirstLocation
                        | VisionCalibration::SecondLocation
                        | VisionCalibration::ThirdLocation
                        | VisionCalibration::LastLocation
                        | VisionCalibration::TouchLocation
                ) && has_offset,
                "saved vision preview requires an enabled slot calibration and a stored offset"
            );
            ensure!(
                matches!(
                    tip.vision_calibration_trigger,
                    VisionCalibrationTrigger::Manual | VisionCalibrationTrigger::MachineHome
                ),
                "saved vision preview cannot refresh a calibration triggered by a tip change"
            );
            let offset = tip
                .vision_calibration_offset
                .context("stored offset")?
                .to_pose()?;
            ensure!(
                offset.z_mm == 0.0 && offset.rotation_deg == 0.0,
                "saved slot vision offset must contain only XY translation"
            );
            offset
        } else {
            ensure!(
                vision_mode == VisionCalibration::None && !has_offset,
                "calibrated nozzle-tip changer paths are unsupported without offline saved vision preview"
            );
            Pose::default()
        };
        for (name, value) in [
            (
                "changer-actuator-post-step-one",
                &tip.changer_actuator_post_step_one,
            ),
            (
                "changer-actuator-post-step-two",
                &tip.changer_actuator_post_step_two,
            ),
            (
                "changer-actuator-post-step-three",
                &tip.changer_actuator_post_step_three,
            ),
        ] {
            ensure!(value.is_none(), "tip-change actuator {name} is unsupported");
        }
        let mut waypoints = Vec::new();
        for (key, location) in [
            ("changer-start-location", tip.changer_start_location),
            ("changer-mid-location", tip.changer_mid_location),
            ("changer-mid-location-2", tip.changer_mid_location_2),
            ("changer-end-location", tip.changer_end_location),
        ] {
            let mut pose = location.to_pose()?;
            pose.x_mm += offset.x_mm;
            pose.y_mm += offset.y_mm;
            let initialized = (pose != Pose::default()).then_some(pose);
            if matches!(key, "changer-start-location" | "changer-end-location") {
                ensure!(
                    initialized.is_some(),
                    "missing or uninitialized {key} for tip {tip_id}"
                );
            }
            waypoints.push((key, initialized));
        }
        let mut factors = Vec::new();
        for (key, factor) in [
            ("changer-start-to-mid-speed", tip.changer_start_to_mid_speed),
            ("changer-mid-to-mid-2-speed", tip.changer_mid_to_mid2_speed),
            ("changer-mid-2-to-end-speed", tip.changer_mid2_to_end_speed),
        ] {
            ensure!(
                factor.is_finite() && factor > 0.0 && factor <= 1.0,
                "invalid {key}"
            );
            factors.push(factor);
        }
        Ok((waypoints, factors))
    })?;

    let kinematics = Kinematics::load(machine_xml)?;
    let gcode = GcodeConfiguration::load(machine_xml)?;
    let clearance = kinematics.traverse_z(nozzle_id, 0.0)?;
    let mut waypoints = waypoints;
    let mut factors = factors;
    if unload {
        waypoints.reverse();
        factors.reverse();
    }
    let first = waypoints[0].1.context("missing first rack waypoint")?;
    let last = waypoints[3].1.context("missing last rack waypoint")?;
    ensure!(
        first.z_mm < clearance && last.z_mm < clearance,
        "tip changer entry and exit must be below configured Safe Z"
    );

    let mut points = Vec::new();
    let mut previous = start.cloned();
    let mut append = |waypoint, nozzle_pose, factor, vertical_start| -> Result<()> {
        let mut axes = kinematics.raw_from_nozzle(nozzle_id, nozzle_pose)?;
        ensure!(
            axes.iter().all(|axis| axis.driver_id.is_some()),
            "tip changer needs controller-backed axes"
        );
        if let Some(other_pose) = vertical_start {
            let from = kinematics.raw_from_nozzle(nozzle_id, other_pose)?;
            ensure!(
                axes.len() == from.len()
                    && axes.iter().zip(from).all(|(end, begin)| {
                        end.id == begin.id
                            && (matches!(end.axis_type, AxisType::Z)
                                || (end.coordinate - begin.coordinate).abs() <= 1e-8)
                    }),
                "tip changer vertical motion would change an unrelated axis"
            );
            axes.retain(|axis| matches!(axis.axis_type, AxisType::Z));
            ensure!(
                axes.len() == 1,
                "tip changer requires an independent controller Z axis"
            );
        }
        let requested_feed_mm_per_min = feed_mm_per_min * factor;
        let driver_commands = match &previous {
            Some(previous) => gcode.preview_absolute_move_with_previous(
                nozzle_id,
                &axes,
                requested_feed_mm_per_min,
                previous,
            )?,
            None => gcode.preview_absolute_move(nozzle_id, &axes, requested_feed_mm_per_min)?,
        };
        ensure!(
            driver_commands.len() == 1,
            "passive tip change preview requires one controller"
        );
        let mut current = previous.take().unwrap_or_default();
        for axis in &axes {
            current.insert(axis.id.clone(), axis.coordinate);
        }
        previous = Some(current);
        points.push(TipChangePoint {
            waypoint,
            nozzle_pose,
            requested_feed_mm_per_min,
            axes,
            driver_commands,
        });
        Ok(())
    };
    let approach = Pose {
        z_mm: clearance,
        ..first
    };
    let retract = Pose {
        z_mm: clearance,
        ..last
    };
    append("approach-at-safe-z", approach, 1.0, None)?;
    for (index, (name, pose)) in waypoints.into_iter().enumerate() {
        if let Some(pose) = pose {
            // Java selects the rate by the destination even when it skips an
            // optional intermediate waypoint. Preserve the original index.
            append(
                name,
                pose,
                index.checked_sub(1).map_or(1.0, |edge| factors[edge]),
                (index == 0).then_some(approach),
            )?;
        }
    }
    append("retract-to-safe-z", retract, 1.0, Some(last))?;
    Ok(points)
}

#[cfg(feature = "controller")]
mod execution {
    use std::{
        collections::HashMap,
        fs,
        io::{Read, Write},
        path::{Path, PathBuf},
    };

    use anyhow::{Context, Result, ensure};
    use serde::{Deserialize, Serialize};

    use super::{
        super::{live::Reservation, live_tray::TrayCursors},
        preview_tip_change, preview_tip_change_with_start,
    };
    use crate::{
        controller::{ControllerQuery, validate_live_move_axes},
        model::ReferenceNozzle,
        motion::{AxisType, Kinematics},
        xml,
    };

    pub struct PassiveTipChangeOptions<'a> {
        pub machine: &'a Path,
        pub driver_id: &'a str,
        pub serial_port: Option<&'a str>,
        pub nozzle_id: &'a str,
        pub tip_id: &'a str,
        pub unload: bool,
        pub feed_mm_per_min: f64,
        pub receipt: &'a Path,
    }

    #[derive(Serialize, Deserialize)]
    struct Receipt {
        machine: PathBuf,
        before: String,
        after: String,
    }

    const MOTION_COMPLETE: &str = "motion-complete";

    fn machine_directory(machine: &Path) -> &Path {
        machine
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }

    fn tip_change_xml(source: &str, nozzle_id: &str, tip_id: &str, unload: bool) -> Result<String> {
        let doc = roxmltree::Document::parse(source).context("parsing machine XML")?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("openpnp-machine"),
            "expected openpnp-machine"
        );
        let machine = xml::child(root, "machine").context("missing machine")?;
        let mut heads = xml::elements(machine, "heads");
        let head = heads.next().context("missing default head")?;
        ensure!(
            heads.next().is_none() && xml::elements(head, "nozzles").count() == 1,
            "passive tip change setup requires one physical nozzle"
        );
        super::update_saved_nozzle_tip(source, nozzle_id, tip_id, unload)
    }

    /// Move through the saved rack path. The machine stays reserved until the
    /// operator verifies the physical tip and finalizes the completed receipt.
    pub fn execute_passive_tip_change(options: PassiveTipChangeOptions<'_>) -> Result<()> {
        let machine = options.machine.canonicalize()?;
        let configuration = machine_directory(&machine);
        let before = fs::read_to_string(&machine)?;
        let after = tip_change_xml(&before, options.nozzle_id, options.tip_id, options.unload)?;
        let points = preview_tip_change(
            &machine,
            options.nozzle_id,
            options.tip_id,
            options.unload,
            options.feed_mm_per_min,
        )?;
        for point in &points {
            let [movement] = point.driver_commands.as_slice() else {
                anyhow::bail!("tip change requires one controller movement per waypoint");
            };
            ensure!(
                movement.driver_id == options.driver_id,
                "tip change waypoint uses another controller"
            );
            validate_live_move_axes(movement, &point.axes)?;
        }
        let kinematics = Kinematics::load(&machine)?;
        let query = ControllerQuery::load(&machine, options.driver_id)?;
        query.validate_live_start()?;
        let receipt_path = machine_directory(options.receipt).canonicalize()?.join(
            options
                .receipt
                .file_name()
                .context("missing tip change receipt name")?,
        );
        let mut reservation = Reservation::acquire(configuration, &receipt_path)?;
        ensure!(
            fs::read_to_string(&machine)? == before,
            "machine XML changed during tip change preflight"
        );
        let mut controller = query.connect(options.serial_port)?;
        let initial = controller.begin_live()?;
        let (mut current, _) =
            kinematics.checked_nozzle_position(options.nozzle_id, options.driver_id, &initial)?;
        ensure!(
            current.len() == 4 && initial.axes.len() == current.len(),
            "tip change needs four reported controller axes"
        );
        let start: HashMap<String, f64> = current
            .iter()
            .map(|axis| (axis.id.clone(), axis.coordinate))
            .collect();
        let points = preview_tip_change_with_start(
            &machine,
            options.nozzle_id,
            options.tip_id,
            options.unload,
            options.feed_mm_per_min,
            Some(&start),
        )?;
        for point in &points {
            let [movement] = point.driver_commands.as_slice() else {
                anyhow::bail!("tip change requires one controller movement per waypoint");
            };
            ensure!(
                movement.driver_id == options.driver_id,
                "tip change waypoint uses another controller"
            );
            validate_live_move_axes(movement, &point.axes)?;
        }
        let clearance = points[0]
            .axes
            .iter()
            .find(|axis| matches!(axis.axis_type, AxisType::Z))
            .context("tip change approach omitted Z")?;
        let measured = current
            .iter()
            .find(|axis| axis.id == clearance.id)
            .context("tip change report omitted Z")?;
        ensure!(
            (measured.coordinate - clearance.coordinate).abs() <= 1e-8,
            "tip change requires the reported Z at the configured traverse clearance"
        );

        let mut receipt_options = fs::OpenOptions::new();
        receipt_options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            receipt_options.mode(0o600);
        }
        let mut file = receipt_options
            .open(&receipt_path)
            .context("creating tip change receipt")?;
        fs2::FileExt::try_lock_exclusive(&file).context("locking new tip change receipt")?;
        serde_json::to_writer(
            &mut file,
            &Receipt {
                machine: machine.clone(),
                before,
                after,
            },
        )?;
        writeln!(file)?;
        file.sync_all()?;
        #[cfg(unix)]
        fs::File::open(machine_directory(&receipt_path))?.sync_all()?;

        reservation.retain = true;
        for point in &points {
            for axis in &point.axes {
                current
                    .iter_mut()
                    .find(|entry| entry.id == axis.id)
                    .context("tip change waypoint changed the axis mapping")?
                    .coordinate = axis.coordinate;
            }
            controller.execute_move(&point.driver_commands[0])?;
            let report = controller.read_position()?;
            let (measured, _) = kinematics.checked_nozzle_position(
                options.nozzle_id,
                options.driver_id,
                &report,
            )?;
            ensure!(
                report.axes.len() == current.len(),
                "unexpected tip change controller axes"
            );
            for (expected, actual) in current.iter().zip(measured) {
                let tolerance = if matches!(expected.axis_type, AxisType::Z)
                    && expected.coordinate == clearance.coordinate
                {
                    1e-8
                } else {
                    0.02
                };
                ensure!(
                    expected.id == actual.id
                        && (expected.coordinate - actual.coordinate).abs() <= tolerance,
                    "tip change {}: axis {} reported {}, expected {}",
                    point.waypoint,
                    expected.id,
                    actual.coordinate,
                    expected.coordinate
                );
            }
        }
        drop(controller);
        writeln!(file, "{MOTION_COMPLETE}")?;
        file.sync_all()?;
        Ok(())
    }

    /// The caller confirms the physical tip state before invoking this step.
    #[derive(Debug, PartialEq, Eq)]
    pub struct TipChangeConfirmation {
        pub nozzle_id: String,
        pub tip_id: String,
        pub unload: bool,
    }

    fn completed_receipt(machine: &Path, receipt: &Path, mut file: &fs::File) -> Result<Receipt> {
        let lock = machine_directory(machine).join(".openpnp-rust-live.lock");
        ensure!(
            fs::read_to_string(&lock)? == format!("{}\n", receipt.display()),
            "machine reservation does not match this tip change receipt"
        );
        let mut source = String::new();
        file.read_to_string(&mut source)?;
        let mut lines = source.lines();
        let data: Receipt =
            serde_json::from_str(lines.next().context("empty tip change receipt")?)?;
        ensure!(
            lines.next() == Some(MOTION_COMPLETE) && lines.next().is_none(),
            "tip change motion is incomplete and requires reconciliation"
        );
        ensure!(
            data.machine == machine,
            "tip change receipt belongs to a different machine"
        );
        Ok(data)
    }

    fn saved_nozzle_state(source: &str) -> Result<(String, Option<String>)> {
        let doc = roxmltree::Document::parse(source).context("parsing receipt machine XML")?;
        let machine = xml::child(doc.root_element(), "machine").context("missing machine")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let nozzle = xml::elements(head, "nozzles")
            .next()
            .context("missing nozzle")?;
        let nozzle = ReferenceNozzle::parse_for_head(nozzle, None)?;
        Ok((nozzle.id, nozzle.current_nozzle_tip_id))
    }

    /// Identify the physical state to verify for this machine's completed change.
    pub fn inspect_passive_tip_change(
        machine: &Path,
        receipt: &Path,
    ) -> Result<TipChangeConfirmation> {
        let machine = machine.canonicalize()?;
        let receipt = receipt.canonicalize()?;
        let data = completed_receipt(&machine, &receipt, &fs::File::open(&receipt)?)?;
        let current = fs::read_to_string(machine)?;
        ensure!(
            current == data.before || current == data.after,
            "machine XML changed since tip change preparation"
        );
        let (before_nozzle, before) = saved_nozzle_state(&data.before)?;
        let (nozzle_id, after) = saved_nozzle_state(&data.after)?;
        ensure!(before_nozzle == nozzle_id, "receipt nozzle changed");
        let (tip_id, unload) = match (before, after) {
            (Some(tip), None) => (tip, true),
            (None, Some(tip)) => (tip, false),
            _ => anyhow::bail!("receipt does not describe a single tip load or unload"),
        };
        Ok(TipChangeConfirmation {
            nozzle_id,
            tip_id,
            unload,
        })
    }

    pub fn finalize_passive_tip_change(machine: &Path, receipt: &Path) -> Result<()> {
        let receipt = receipt.canonicalize()?;
        let machine = machine.canonicalize()?;
        let configuration = machine_directory(&machine);
        let lock = configuration.join(".openpnp-rust-live.lock");
        // A process exit releases this lock without leaving a stale claim.
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&receipt)?;
        fs2::FileExt::try_lock_exclusive(&file)
            .context("locking tip change receipt for finalization")?;
        let data = completed_receipt(&machine, &receipt, &file)?;
        let mut writer = TrayCursors::load(&machine)?;
        let current = fs::read_to_string(&machine)?;
        if current != data.after {
            ensure!(
                current == data.before,
                "machine XML changed since tip change preparation"
            );
            writer.persist_xml(data.after)?;
        }
        fs::remove_file(&lock).context("releasing tip change reservation")
    }
}

#[cfg(feature = "controller")]
pub use execution::{
    PassiveTipChangeOptions, TipChangeConfirmation, execute_passive_tip_change,
    finalize_passive_tip_change, inspect_passive_tip_change,
};
