//! Compile the supported live pick/place operations before dispatching any movement.

use std::{
    collections::{HashMap, HashSet},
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
        holding: bool,
    },
}

pub struct LivePlan {
    run: JobRun,
    nozzle_id: String,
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

        let (nozzle_id, pockets) = xml::read(&path, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            require_class(machine, "org.openpnp.machine.reference.ReferenceMachine")?;
            let head = single(machine, "heads")?;
            require_class(head, "org.openpnp.machine.reference.ReferenceHead")?;
            let nozzle = single(head, "nozzles")?;
            require_class(nozzle, "org.openpnp.machine.reference.ReferenceNozzle")?;
            let nozzle_id = xml::required(nozzle, "id")?.to_owned();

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
            for (mapping, axis_type) in [
                ("axis-X-id", "X"),
                ("axis-Y-id", "Y"),
                ("axis-Z-id", "Z"),
                ("axis-rotation-id", "Rotation"),
            ] {
                let id = xml::required(nozzle, mapping)?;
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
                    "live job requires a dedicated {axis_type} controller axis for nozzle {nozzle_id}"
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
            }
            ensure!(
                xml::elements(machine, "axes")
                    .filter(|axis| axis.attribute("driver-id") == Some(driver_id))
                    .count()
                    == 4,
                "live job requires exactly four controller axes"
            );
            ensure!(
                !xml::bool_attr(nozzle, "nozzle-tip-changed-on-manual-feed", false)?,
                "manual-feed nozzle tip changes are unsupported for live jobs"
            );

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
                            | Some(TRAY_FEEDER)
                            | Some(ROTATED_TRAY_FEEDER)
                    ),
                    "feeder {feeder_id} requires unsupported live feeder behavior"
                );
                // Reuse the saved feeder geometry so live pocket checks match simulation.
                if let Some(range) = crate::feeder::Feeder::parse(feeder, feeder_id)?.pockets() {
                    pockets.insert((*feeder_id).to_owned(), range);
                }
            }
            Ok((nozzle_id, pockets))
        })?;
        let plan = Self {
            run,
            nozzle_id,
            driver_id: driver_id.to_owned(),
            kinematics: Kinematics::load(&path)?,
            gcode: GcodeConfiguration::load(&path)?,
            feed_mm_per_min,
            pockets,
        };
        // Prove all saved geometry, templates and operation projections without a transport.
        if let Some(first) = plan.run.routes.first() {
            plan.compile(first.contact.axes.clone())?;
        }
        Ok(plan)
    }

    pub fn nozzle_id(&self) -> &str {
        &self.nozzle_id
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
        let (axes, _) =
            self.kinematics
                .checked_nozzle_position(&self.nozzle_id, &self.driver_id, position)?;
        ensure!(
            position.axes.len() == axes.len(),
            "live job controller reported unexpected axes"
        );
        self.compile(axes)
    }

    fn compile(&self, mut current: Vec<AxisCoordinate>) -> Result<Vec<Vec<LiveAction>>> {
        let mut fed: HashMap<&str, u64> = HashMap::new();
        let start = self
            .kinematics
            .nozzle_pose_from_raw(&self.nozzle_id, &current)?;
        let start_at_clearance = self.kinematics.raw_from_nozzle(
            &self.nozzle_id,
            crate::geometry::Pose {
                z_mm: self.kinematics.traverse_z(&self.nozzle_id, 0.0)?,
                ..start
            },
        )?;
        let mut steps = Vec::with_capacity(self.run.total_operations());
        for index in 0..self.run.total_operations() {
            let mut actions = Vec::new();
            if index == 0 {
                self.move_z(&mut current, &start_at_clearance, &mut actions)?;
                actions.push(LiveAction::CheckVacuum { holding: false });
            }
            let step = self
                .run
                .step_preview(index)
                .context("missing live operation")?;
            match step.operation {
                OwnedOperation::Pick { nozzle_id, .. }
                | OwnedOperation::Place { nozzle_id, .. } => {
                    ensure!(
                        nozzle_id == &self.nozzle_id,
                        "live operation selected another nozzle"
                    );
                    let route = step.route.context("live operation has no motion route")?;
                    ensure!(
                        route.approach.nozzle_pose.z_mm > route.contact.nozzle_pose.z_mm
                            && route.retract.nozzle_pose.z_mm > route.contact.nozzle_pose.z_mm,
                        "live contact must be below approach and retract clearance"
                    );
                    let holding = matches!(step.operation, OwnedOperation::Pick { .. });
                    ensure!(
                        route
                            .vacuum
                            .as_ref()
                            .is_some_and(|action| action.on == holding),
                        "live operation is missing a vacuum transition"
                    );
                    if !holding {
                        actions.push(LiveAction::CheckVacuum { holding: true });
                    }
                }
                OwnedOperation::Feed {
                    feeder_id, pocket, ..
                } => {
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
                        let mut clearance = current.clone();
                        let index = z_index(&clearance)?;
                        clearance[index].coordinate = point.axes[z_index(&point.axes)?].coordinate;
                        if clearance[index].coordinate != current[index].coordinate {
                            self.move_z(&mut current, &clearance, &mut actions)?;
                        }
                        self.move_horizontal(&mut current, &point.axes, &mut actions)?;
                    }
                    PreviewEvent::Contact(point) => {
                        if matches!(step.operation, OwnedOperation::Pick { .. }) {
                            actions.push(LiveAction::CheckVacuum { holding: false });
                        }
                        self.move_z(&mut current, &point.axes, &mut actions)?;
                    }
                    PreviewEvent::Retract(point) => {
                        self.move_z(&mut current, &point.axes, &mut actions)?;
                        actions.push(LiveAction::CheckVacuum {
                            holding: matches!(step.operation, OwnedOperation::Pick { .. }),
                        });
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
        Ok(steps)
    }

    fn move_z(
        &self,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        self.plan_move(current, target, actions, true)
    }

    fn move_horizontal(
        &self,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
    ) -> Result<()> {
        self.plan_move(current, target, actions, false)
    }

    fn plan_move(
        &self,
        current: &mut [AxisCoordinate],
        target: &[AxisCoordinate],
        actions: &mut Vec<LiveAction>,
        vertical: bool,
    ) -> Result<()> {
        ensure!(
            current.len() == target.len(),
            "live move changed axis mappings"
        );
        let mut requested = Vec::new();
        // Half of the last digit of the standard four-decimal G-code template.
        // Clearance and contact heights remain exact.
        const HORIZONTAL_ROUNDING: f64 = 0.000050001;
        for (start, end) in current.iter().zip(target) {
            ensure!(start.id == end.id, "live move changed axis mappings");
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
                .preview_absolute_move(&self.nozzle_id, &requested, self.feed_mm_per_min)?;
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
        for (start, end) in current
            .iter_mut()
            .filter(|axis| matches!(axis.axis_type, AxisType::Z) == vertical)
            .zip(&requested)
        {
            start.coordinate = end.coordinate;
        }
        actions.push(LiveAction::Move {
            movement,
            axes: requested,
        });
        Ok(())
    }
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
            LiveAction::CheckVacuum { holding: false }
        ));

        let pick = &steps[1];
        assert_eq!(pick.len(), 6);
        check_move(&pick[0], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        assert!(matches!(
            pick[1],
            LiveAction::CheckVacuum { holding: false }
        ));
        check_move(&pick[2], &[("Z", -3.0)]);
        assert!(
            matches!(&pick[3], LiveAction::Actuate(action) if action.actuator_id == "V" && action.on)
        );
        check_move(&pick[4], &[("Z", 0.0)]);
        assert!(matches!(pick[5], LiveAction::CheckVacuum { holding: true }));

        let place = &steps[2];
        assert_eq!(place.len(), 6);
        assert!(matches!(
            place[0],
            LiveAction::CheckVacuum { holding: true }
        ));
        check_move(&place[1], &[("C", 0.0), ("X", 100.0), ("Y", 90.0)]);
        check_move(&place[2], &[("Z", -4.0)]);
        assert!(
            matches!(&place[3], LiveAction::Actuate(action) if action.actuator_id == "V" && !action.on)
        );
        check_move(&place[4], &[("Z", 0.0)]);
        assert!(matches!(
            place[5],
            LiveAction::CheckVacuum { holding: false }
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
            LiveAction::CheckVacuum { holding: false }
        ));
        check_move(&feed[2], &[("C", -52.5), ("X", 30.0), ("Y", 35.0)]);
        assert!(matches!(&feed[3], LiveAction::Actuate(action) if action.actuator_id == "A"));
        let pick = &steps[1];
        assert_eq!(pick.len(), 6);
        assert!(matches!(
            pick[0],
            LiveAction::CheckVacuum { holding: false }
        ));
        check_move(&pick[1], &[("Z", -3.0)]);
        check_move(&pick[3], &[("Z", 0.0)]);
        assert!(matches!(pick[4], LiveAction::CheckVacuum { holding: true }));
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
        assert!(format!("{error:#}").contains("unsupported live feeder behavior"));
    }
}
