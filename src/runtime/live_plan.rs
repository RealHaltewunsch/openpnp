//! Compile the supported live pick/place operations before dispatching any movement.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};

use super::{JobRun, PreviewEvent, PreviewOptions, actuator::unique};
use crate::{
    controller::{PositionReport, rendered_live_axis_values},
    gcode::{DriverMove, GcodeConfiguration},
    job::JobPlan,
    motion::{AxisCoordinate, AxisType, Kinematics},
    routes::BooleanActuation,
    simulation::OwnedOperation,
    xml::{self, Element},
};

const AUTO_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";
const TUBE_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceTubeFeeder";
const STRIP_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceStripFeeder";
const TRAY_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceTrayFeeder";
const ROTATED_TRAY_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder";

#[derive(Debug)]
pub enum LiveAction {
    Move {
        movement: DriverMove,
        axes: Vec<AxisCoordinate>,
    },
    Actuate(BooleanActuation),
    CheckVacuum {
        nozzle_id: String,
        holding: bool,
    },
}

pub struct LivePlan {
    run: JobRun,
    nozzle_ids: Vec<String>,
    shared_z: Option<SharedZ>,
    driver_id: String,
    kinematics: Kinematics,
    gcode: GcodeConfiguration,
    feed_mm_per_min: f64,
    /// Saved starting pocket and capacity of every feeder that advances pockets.
    pockets: HashMap<String, (u64, u64)>,
}

impl LivePlan {
    pub fn prepare(
        job: &JobPlan,
        directory: &Path,
        driver_id: &str,
        feed_mm_per_min: f64,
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
        )?;
        let active_feeders = run
            .operations()
            .iter()
            .filter_map(|operation| match operation {
                OwnedOperation::Feed { feeder_id, .. } => Some(feeder_id.as_str()),
                _ => None,
            })
            .collect::<HashSet<_>>();

        let (nozzle_ids, shared_z, pockets) = xml::read(&path, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            require_class(machine, "org.openpnp.machine.reference.ReferenceMachine")?;
            let head = single(machine, "heads")?;
            require_class(head, "org.openpnp.machine.reference.ReferenceHead")?;
            let driver = single(machine, "drivers")?;
            ensure!(
                driver.attribute("id") == Some(driver_id),
                "live job driver does not match the configured driver"
            );
            require_class(driver, "org.openpnp.machine.reference.driver.GcodeDriver")?;
            ensure!(
                matches!(driver.attribute("units"), None | Some("Millimeters")),
                "live job driver must use millimeters"
            );
            ensure!(
                !xml::bool_attr(driver, "supporting-pre-move", false)?,
                "driver pre-move commands are unsupported for live jobs"
            );
            let (nozzle_ids, shared_z) = checked_nozzles(machine, head, driver_id)?;

            let mut pockets = HashMap::new();
            for feeder_id in &active_feeders {
                let feeder = unique(machine, "feeders", "id", feeder_id)?;
                ensure!(
                    matches!(feeder.attribute("feed-options"), None | Some("Normal")),
                    "feeder {feeder_id} needs unsupported mutable feed state"
                );
                let location = xml::child(feeder, "location")
                    .with_context(|| format!("feeder {feeder_id} has no fixed pick location"))?;
                for axis in ["x", "y", "z"] {
                    xml::required(location, axis)?;
                }
                ensure!(
                    matches!(
                        feeder.attribute("class"),
                        Some(AUTO_FEEDER)
                            | Some(TUBE_FEEDER)
                            | Some(STRIP_FEEDER)
                            | Some(TRAY_FEEDER)
                            | Some(ROTATED_TRAY_FEEDER)
                    ),
                    "feeder {feeder_id} requires unsupported live feeder behavior"
                );
                // Reuse the saved feeder geometry so live pocket checks match simulation.
                if let Some(range) =
                    crate::feeder::Feeder::parse(feeder, feeder_id)?.live_pockets()?
                {
                    pockets.insert((*feeder_id).to_owned(), range);
                }
            }
            Ok((nozzle_ids, shared_z, pockets))
        })?;
        let plan = Self {
            run,
            nozzle_ids,
            shared_z,
            driver_id: driver_id.to_owned(),
            kinematics: Kinematics::load(&path)?,
            gcode: GcodeConfiguration::load(&path)?,
            feed_mm_per_min,
            pockets,
        };
        // Prove all saved geometry, templates and operation projections without a transport.
        if !plan.is_empty() {
            let mut axes = BTreeMap::new();
            for point in plan.run.routes.iter().map(|route| &route.contact) {
                for axis in &point.axes {
                    axes.entry(axis.id.clone()).or_insert_with(|| axis.clone());
                }
            }
            plan.compile(axes.into_values().collect())?;
        }
        Ok(plan)
    }

    pub fn nozzle_ids(&self) -> &[String] {
        &self.nozzle_ids
    }

    pub fn is_empty(&self) -> bool {
        self.run.operations().is_empty()
    }

    pub fn into_run(self) -> JobRun {
        self.run
    }

    /// Recompile the complete job from the verified initial position.
    /// The caller can dispatch one action list per logical operation.
    pub fn commands(&self, position: &PositionReport) -> Result<Vec<Vec<LiveAction>>> {
        if self.is_empty() {
            return Ok(Vec::new());
        }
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
        self.compile(axes.into_values().collect())
    }

    fn compile(&self, mut current: Vec<AxisCoordinate>) -> Result<Vec<Vec<LiveAction>>> {
        let mut fed: HashMap<&str, u64> = HashMap::new();
        let first = self
            .run
            .routes
            .first()
            .context("missing live motion routes")?;
        let initial_nozzle = first.nozzle_id.as_str();
        let initial_z = if let Some((low, high)) = self.shared_z {
            current[z_index(&current)?].coordinate.clamp(low, high)
        } else {
            let start = self
                .kinematics
                .nozzle_pose_from_raw(initial_nozzle, &current)?;
            let clearance = self.kinematics.raw_from_nozzle(
                initial_nozzle,
                crate::geometry::Pose {
                    z_mm: self.kinematics.traverse_z(initial_nozzle, 0.0)?,
                    ..start
                },
            )?;
            clearance[z_index(&clearance)?].coordinate
        };
        let mut holding = None;
        let mut steps = Vec::with_capacity(self.run.total_operations());
        for index in 0..self.run.total_operations() {
            let mut actions = Vec::new();
            if index == 0 {
                self.move_to_clearance(
                    initial_nozzle,
                    &mut current,
                    initial_z,
                    true,
                    &mut actions,
                )?;
                actions.extend(
                    self.nozzle_ids
                        .iter()
                        .map(|nozzle| vacuum_check(nozzle, false)),
                );
            }
            let step = self
                .run
                .step_preview(index)
                .context("missing live operation")?;
            let nozzle = match step.operation {
                OwnedOperation::Pick { nozzle_id, .. }
                | OwnedOperation::Place { nozzle_id, .. } => nozzle_id.as_str(),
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
                _ => bail!("live jobs cannot change nozzle tips"),
            };
            ensure!(
                self.nozzle_ids.iter().any(|id| id == nozzle),
                "unqualified live nozzle {nozzle}"
            );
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
                        holding = Some(nozzle);
                    } else {
                        ensure!(
                            holding == Some(nozzle),
                            "live place nozzle does not hold a part"
                        );
                        actions.push(vacuum_check(nozzle, true));
                        holding = None;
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
                                format!(
                                    "feeder {feeder_id} advances pockets the live job cannot track"
                                )
                            })?;
                        let advanced = fed.get(feeder_id.as_str()).copied().unwrap_or(0);
                        ensure!(
                            *pocket == initial + advanced + 1 && *pocket <= *capacity,
                            "feeder {feeder_id} cannot feed pocket {pocket} of {capacity}"
                        );
                        fed.insert(feeder_id.as_str(), advanced + 1);
                    }
                }
                _ => bail!("live jobs cannot change nozzle tips"),
            }

            for event in step.events() {
                match event {
                    PreviewEvent::Approach(point) => {
                        let z = point.axes[z_index(&point.axes)?].coordinate;
                        self.move_to_clearance(nozzle, &mut current, z, false, &mut actions)?;
                        self.plan_move(nozzle, &mut current, &point.axes, &mut actions, false)?;
                    }
                    PreviewEvent::Contact(point) => {
                        if matches!(step.operation, OwnedOperation::Pick { .. }) {
                            actions.push(vacuum_check(nozzle, false));
                        }
                        self.plan_move(nozzle, &mut current, &point.axes, &mut actions, true)?;
                    }
                    PreviewEvent::Retract(point) => {
                        self.plan_move(nozzle, &mut current, &point.axes, &mut actions, true)?;
                        self.check_clearance(current[z_index(&current)?].coordinate)?;
                        actions.push(vacuum_check(
                            nozzle,
                            matches!(step.operation, OwnedOperation::Pick { .. }),
                        ));
                    }
                    PreviewEvent::Feed(action)
                    | PreviewEvent::Pump(action)
                    | PreviewEvent::Vacuum(action)
                    | PreviewEvent::PostPick(action) => {
                        ensure!(
                            action.driver_id == self.driver_id,
                            "live actuation uses another controller"
                        );
                        actions.push(LiveAction::Actuate(action.clone()));
                    }
                    PreviewEvent::SkipFeed => bail!("live job cannot skip a configured feed"),
                }
            }
            steps.push(actions);
        }
        ensure!(
            holding.is_none(),
            "live job ends while a nozzle holds a part"
        );
        Ok(steps)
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
            self.plan_move(nozzle, current, &[clearance], actions, true)?;
        }
        self.check_clearance(current[index].coordinate)
    }

    fn plan_move(
        &self,
        nozzle: &str,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
        vertical: bool,
    ) -> Result<()> {
        let mut requested = Vec::new();
        // Half of the last digit of the standard four-decimal G-code template.
        // Clearance and contact heights remain exact.
        const HORIZONTAL_ROUNDING: f64 = 0.000050001;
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
                ensure!(
                    (start.coordinate - end.coordinate).abs() <= tolerance,
                    "live move would change an unrelated axis {}",
                    end.id
                );
            }
        }
        let mut movements =
            self.gcode
                .preview_absolute_move(nozzle, &requested, self.feed_mm_per_min)?;
        ensure!(
            movements.len() == 1,
            "live move must address exactly one driver"
        );
        let movement = movements.pop().context("missing live movement")?;
        ensure!(
            movement.driver_id == self.driver_id,
            "live move addresses another driver"
        );
        let tolerance = if vertical { 1e-8 } else { HORIZONTAL_ROUNDING };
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
        });
        Ok(())
    }
}

fn vacuum_check(nozzle_id: &str, holding: bool) -> LiveAction {
    LiveAction::CheckVacuum {
        nozzle_id: nozzle_id.to_owned(),
        holding,
    }
}

type SharedZ = (f64, f64);

fn checked_nozzles(
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    driver_id: &str,
) -> Result<(Vec<String>, Option<SharedZ>)> {
    let nozzles: Vec<_> = xml::elements(head, "nozzles").collect();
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
        require_class(nozzle, "org.openpnp.machine.reference.ReferenceNozzle")?;
        ids.push(xml::required(nozzle, "id")?.to_owned());
        ensure!(
            !xml::bool_attr(nozzle, "nozzle-tip-changed-on-manual-feed", false)?,
            "manual-feed nozzle tip changes are unsupported for live jobs"
        );
        let x = xml::required(nozzle, "axis-X-id")?;
        let y = xml::required(nozzle, "axis-Y-id")?;
        let rotation = xml::required(nozzle, "axis-rotation-id")?;
        let z = unique(machine, "axes", "id", xml::required(nozzle, "axis-Z-id")?)?;
        let z_id = if z.attribute("class")
            == Some("org.openpnp.machine.reference.axis.ReferenceMappedAxis")
        {
            ensure!(
                paired && z.attribute("type") == Some("Z"),
                "live jobs need a direct Z axis or a paired inverted Z mapping"
            );
            let input = xml::length_mm_or(z, "map-input-1", 1.0)?
                - xml::length_mm_or(z, "map-input-0", 0.0)?;
            let output = xml::length_mm_or(z, "map-output-1", 1.0)?
                - xml::length_mm_or(z, "map-output-0", 0.0)?;
            ensure!(
                input.is_finite() && output.is_finite() && input != 0.0 && output == -input,
                "paired nozzle Z mapping must be a linear inversion"
            );
            inverted_nozzles += 1;
            xml::required(z, "input-axis-id")?
        } else {
            xml::required(z, "id")?
        };
        for (id, axis_type) in [(x, "X"), (y, "Y"), (z_id, "Z"), (rotation, "Rotation")] {
            let axis = unique(machine, "axes", "id", id)?;
            require_class(
                axis,
                "org.openpnp.machine.reference.axis.ReferenceControllerAxis",
            )?;
            let letter = xml::required(axis, "letter")?;
            ensure!(
                axis.attribute("type") == Some(axis_type)
                    && axis.attribute("driver-id") == Some(driver_id)
                    && (letter == axis_type
                        || (axis_type == "Rotation" && matches!(letter, "A" | "B" | "C"))),
                "live job requires a dedicated {axis_type} controller axis for nozzle {}",
                xml::required(nozzle, "id")?
            );
            ensure!(
                matches!(
                    axis.attribute("backlash-compensation-method"),
                    None | Some("None")
                ),
                "axis {id} needs backlash compensation"
            );
            ensure!(
                !xml::bool_attr(axis, "invert-linear-rotational", false)?,
                "axis {id} inverts the configured linear or rotational coordinate"
            );
            if axis_type == "Rotation" {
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
        xml::elements(machine, "axes")
            .filter(|axis| axis.attribute("driver-id") == Some(driver_id))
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
        let z = unique(machine, "axes", "id", z_id)?;
        ensure!(
            xml::bool_attr(z, "safe-zone-low-enabled", false)?
                && xml::bool_attr(z, "safe-zone-high-enabled", false)?,
            "paired live nozzles require a bounded controller Safe Z zone"
        );
        for bound in ["safe-zone-low", "safe-zone-high"] {
            let limit = xml::child(z, bound)
                .with_context(|| format!("shared controller Z is missing {bound}"))?;
            xml::required(limit, "value")?;
        }
        let low = xml::length_mm(z, "safe-zone-low")?;
        let high = xml::length_mm(z, "safe-zone-high")?;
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

fn single<'a, 'input>(owner: Element<'a, 'input>, group: &str) -> Result<Element<'a, 'input>> {
    let mut entries = xml::elements(owner, group);
    let entry = entries
        .next()
        .with_context(|| format!("live jobs require one {group} entry"))?;
    ensure!(
        entries.next().is_none(),
        "live jobs require one {group} entry"
    );
    Ok(entry)
}

fn require_class(node: Element<'_, '_>, class: &str) -> Result<()> {
    ensure!(
        node.attribute("class") == Some(class),
        "live jobs require {class}"
    );
    Ok(())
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
        let job = JobPlan {
            placements: vec![PlacementTarget {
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
            }],
            ..JobPlan::default()
        };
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
        let LiveAction::Move { movement, axes } = action else {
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
            matches!(&second_pick[4], LiveAction::Actuate(action) if action.actuator_id == "V2" && action.on)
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
            matches!(&pick[3], LiveAction::Actuate(action) if action.actuator_id == "V" && action.on)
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
            LiveAction::CheckVacuum { holding: true, .. }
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
}
