use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

use openpnp::{
    gcode::{CommandSession, GcodeConfiguration, LineEnding},
    job::{JobPlan, load_job},
    machine::MachineConfiguration,
    motion::Kinematics,
    routes::{preview_routes, preview_routes_with_start},
    runtime::{JobRun, PreviewOptions, RunState},
    simulation::{Operation, OwnedOperation, simulate},
};

fn fixture() -> (tempfile::TempDir, JobPlan) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            config.join(file),
        )
        .unwrap();
    }
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        config.join("machine.xml"),
    )
    .unwrap();

    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    (directory, job)
}

fn pre_move_fixture() -> (tempfile::TempDir, JobPlan) {
    let (directory, job) = fixture();
    let path = directory.path().join("machine.xml");
    let mut xml = fs::read_to_string(&path).unwrap();
    xml = xml.replace(
        "supporting-pre-move=\"false\"",
        "supporting-pre-move=\"true\"",
    );
    xml = xml.replace(
        "using-letter-variables=\"true\"",
        "using-letter-variables=\"false\"",
    );
    xml = xml.replace("{C:C%.4f}", "{Rotation:C%.4f}");
    let marker = "<resolution>1.0E-4</resolution>\n         </axis>";
    let mut output = String::new();
    let mut rest = xml.as_str();
    for pin in 1..=4 {
        let index = rest.find(marker).expect("missing controller axis");
        output.push_str(&rest[..index]);
        output.push_str(&format!(
            "<resolution>1.0E-4</resolution>\n            <pre-move-command>M42 P{pin} S{{Coordinate:%.2f}}</pre-move-command>\n         </axis>"
        ));
        rest = &rest[index + marker.len()..];
    }
    output.push_str(rest);
    fs::write(&path, output).unwrap();
    (directory, job)
}

fn axis_coordinate(point: &openpnp::routes::RoutePoint, id: &str) -> f64 {
    point
        .axes
        .iter()
        .find(|axis| axis.id == id)
        .unwrap()
        .coordinate
}

#[test]
fn previews_pick_and_place_waypoints_for_the_reference_job() {
    let (directory, job) = fixture();
    let config = directory.path();
    let machine = MachineConfiguration::load(config).unwrap();
    let model = Kinematics::load(config.join("machine.xml")).unwrap();
    let gcode = GcodeConfiguration::load(config.join("machine.xml")).unwrap();
    let simulation = simulate(&job, &machine).unwrap();
    let routes = preview_routes(&simulation, &machine, &model, Some((&gcode, 600.0))).unwrap();

    assert_eq!(simulation.placements, 32);
    assert_eq!(routes.len(), 64);
    assert_eq!(routes[0].approach.nozzle_pose.z_mm, 0.0);
    assert_eq!(routes[0].contact.nozzle_pose.z_mm, -10.0);
    assert_eq!(routes[0].retract.nozzle_pose.z_mm, 0.0);
    assert_eq!(
        routes[0].contact.driver_commands[0].commands[0],
        "G1 X140.2221 Y90.5336 Z-10.0000 C4.8651 F600.00"
    );
    let place = &routes[1];
    let Operation::Place { nominal_pose, .. } = simulation.operations[place.operation_index] else {
        panic!("missing paired placement");
    };
    assert!(place.contact.nozzle_pose.z_mm > nominal_pose.z_mm);
}

struct MockController {
    confirmations: usize,
    pending: Vec<u8>,
    reply: &'static [u8],
}

impl Write for MockController {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        assert!(self.pending.starts_with(b"G1 "));
        assert!(self.pending.ends_with(b"F600.00\n"));
        self.pending.clear();
        if self.confirmations > 0 {
            self.confirmations -= 1;
            self.reply = b"ok\n";
        }
        Ok(())
    }
}

impl Read for MockController {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.reply.read(bytes)
    }
}

#[test]
fn dry_run_stops_if_the_controller_fails_to_confirm_a_place_retract() {
    let (directory, job) = fixture();
    let gcode = GcodeConfiguration::load(directory.path().join("machine.xml")).unwrap();
    for confirmations in [5, 192] {
        let mut run =
            JobRun::preview(&job, directory.path(), 600.0, PreviewOptions::default()).unwrap();
        let pick = run
            .operations()
            .iter()
            .position(|op| matches!(op, OwnedOperation::Pick { .. }))
            .unwrap();
        let driver = run.route(pick).unwrap().contact.driver_commands[0]
            .driver_id
            .clone();
        let mock = MockController {
            confirmations,
            pending: Vec::new(),
            reply: &[],
        };
        let mut session = CommandSession::new(
            mock,
            gcode.response_patterns(&driver).unwrap(),
            LineEnding::Lf,
        );
        let mut sent = 0;
        run.start().unwrap();
        while run.state() == RunState::Running {
            let index = run.completed_operations();
            let result = run.step_with_preview(|step| {
                let (op, route) = (step.operation, step.route);
                assert_eq!(
                    route.is_some(),
                    matches!(
                        op,
                        OwnedOperation::Pick { .. } | OwnedOperation::Place { .. }
                    )
                );
                if let Some(route) = route {
                    assert_eq!(index, route.operation_index);
                    for waypoint in [&route.approach, &route.contact, &route.retract] {
                        for movement in &waypoint.driver_commands {
                            assert_eq!(driver, movement.driver_id);
                            for line in &movement.commands {
                                session.send(line)?;
                                sent += 1;
                            }
                        }
                    }
                }
                Ok(())
            });
            if let Err(error) = result {
                assert!(format!("{error:#}").contains("disconnected before confirming"));
                break;
            }
        }
        assert_eq!(sent, confirmations);
        if confirmations == 5 {
            assert_eq!(run.state(), RunState::Failed);
            assert!(run.placement_changes().is_empty());
            assert!(run.start().is_err());
        } else {
            assert_eq!(run.state(), RunState::Completed);
            assert_eq!(run.placement_changes().len(), 32);
        }
    }
}

const VALVE: &str = r#"<command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A1">
   <text><![CDATA[{True:VALVE <((Index:%%d))> ON ; engage}]]></text>
   <text><![CDATA[{False:VALVE <((Index:%%d))> OFF}]]></text>
</command>"#;

#[test]
fn mock_vacuum_uses_head_actuator_and_combined_tip_dwell() {
    let (directory, job) = fixture();
    let path = directory.path().join("machine.xml");
    let xml = fs::read_to_string(&path)
        .unwrap()
        .replace("</driver>", &format!("{VALVE}</driver>"))
        .replace(
            "pick-dwell-milliseconds=\"0\"",
            "pick-dwell-milliseconds=\"15\"",
        )
        .replace(
            "place-dwell-milliseconds=\"0\"",
            "place-dwell-milliseconds=\"7\"",
        );
    fs::write(&path, xml).unwrap();
    let mut run = JobRun::preview(
        &job,
        directory.path(),
        600.0,
        PreviewOptions {
            vacuum: true,
            auto_feed: false,
        },
    )
    .unwrap();
    run.start().unwrap();
    let mut valves = Vec::new();
    while run.state() == RunState::Running {
        run.step_with_preview(|step| {
            let (operation, route) = (step.operation, step.route);
            if let Some(route) = route {
                let valve = route.vacuum.as_ref().unwrap();
                assert_eq!(valve.on, matches!(operation, OwnedOperation::Pick { .. }));
                assert_eq!(valve.actuator_id, "A1");
                assert_eq!(valve.driver_id, route.contact.driver_commands[0].driver_id);
                assert_eq!(valve.dwell_ms, if valve.on { 30 } else { 14 });
                valves.extend_from_slice(&valve.commands);
            }
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(valves.len(), 64);
    assert!(
        valves
            .chunks_exact(2)
            .all(|pair| pair == ["VALVE 0 ON", "VALVE 0 OFF"])
    );
}

#[test]
fn vacuum_preview_fails_closed_before_dispatch() {
    let (directory, job) = fixture();
    let path = directory.path().join("machine.xml");
    let original = fs::read_to_string(&path).unwrap();
    let xml = original.replace("</driver>", &format!("{VALVE}</driver>"));
    for (input, message) in [
        (original, "missing ACTUATE_BOOLEAN_COMMAND"),
        (xml.replace("</vacuum-actuator-name>", "</vacuum-actuator-name><vacuum-actuator-name>Other</vacuum-actuator-name>"), "ambiguous vacuum-actuator-name"),
        (xml.replace("head-mountable-id=\"A1\"", "head-mountable-id=\"*\"").replace("</driver>", "<command type=\"ACTUATE_BOOLEAN_COMMAND\"><text>MOCK {BooleanValue}</text></command></driver>"), "ambiguous ACTUATE_BOOLEAN_COMMAND default"),
        (
            xml.replace(
                "A1</vacuum-actuator-name>",
                "MISSING</vacuum-actuator-name>",
            ),
            "missing actuators entry",
        ),
        (
            xml.replace("name=\"TOP_LIGHT\"", "name=\"A1\""),
            "ambiguous actuators",
        ),
        (
            xml.replace("value-type=\"Boolean\"", "value-type=\"Double\""),
            "Boolean ReferenceActuator",
        ),
        (
            xml.replace("VALVE <((Index:%%d))> OFF", "VALVE <((Index:%%d))> ON"),
            "identical on and off",
        ),
        (
            xml.replace("{False:VALVE <((Index:%%d))> OFF}", ""),
            "empty Boolean command",
        ),
        (
            xml.replace("Index:%%d", "Unknown:%%d"),
            "unresolved actuator template",
        ),
        (
            xml.replace(
                "<nozzles>",
                "<pump-actuator-name>PUMP</pump-actuator-name><nozzles>",
            ),
            "shared pump",
        ),
        (
            xml.replace("id=\"NT1\"", "id=\"NT1\" place-blow-off-level=\"0.1\""),
            "needs blow-off",
        ),
    ] {
        fs::write(&path, input).unwrap();
        let error = JobRun::preview(
            &job,
            directory.path(),
            600.0,
            PreviewOptions {
                vacuum: true,
                auto_feed: false,
            },
        )
        .err()
        .unwrap();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

const ALL_OUTPUTS: PreviewOptions = PreviewOptions {
    vacuum: true,
    auto_feed: true,
};

fn auto_feed_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let (directory, job) = fixture();
    let path = directory.path().join("machine.xml");
    let xml = fs::read_to_string(path).unwrap()
        .replace("ReferenceStripFeeder\"", r#"ReferenceAutoFeeder" feed-options="Normal" actuator-name="Advance" actuator-value="2.5" post-pick-actuator-name="Reset" post-pick-actuator-value="0""#)
        .replace(r#"x="0.0" y="0.0" z="-10.0""#, r#"x="30.0" y="35.0" z="-10.0""#)
        .replacen("<actuators>", r#"<actuators>
           <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="AF1" name="Advance" value-type="Boolean" driver-id="DRV165852d288e966d4"/>"#, 1)
        .replace(r#"<actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ACT16584ca976098384""#, r#"<actuator id="IGNORED" name="Advance"/>
           <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="AF2" name="Reset" value-type="Boolean" driver-id="DRV165852d288e966d4"/>
           <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="ACT16584ca976098384""#)
        .replace("</driver>", &format!(r#"{VALVE}
           <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="*"><text>MOCK {{Id}} {{BooleanValue}}</text></command></driver>"#));
    (directory, job, xml)
}

#[test]
fn auto_feed_resolves_head_then_machine_and_runs_post_pick_after_retract() {
    use openpnp::runtime::PreviewEvent::*;
    let (directory, job, xml) = auto_feed_fixture();
    for mode in ["Normal", "SkipNext", "Disable"] {
        fs::write(
            directory.path().join("machine.xml"),
            xml.replace(
                "feed-options=\"Normal\"",
                &format!("feed-options=\"{mode}\""),
            ),
        )
        .unwrap();
        let mut run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        run.start().unwrap();
        let mut used = std::collections::HashSet::new();
        let mut fed = 0;
        while run.state() == RunState::Running {
            run.step_with_preview(|step| {
                let events: Vec<_> = step.events().collect();
                match step.operation {
                    OwnedOperation::Feed {feeder_id, ..} => {
                        let first = used.insert(feeder_id.clone());
                        if mode == "Disable" || (first && mode == "SkipNext") {
                            assert!(matches!(events.as_slice(), [SkipFeed]));
                        } else {
                            assert!(matches!(events.as_slice(), [Feed(openpnp::routes::FeederActuation::Boolean(action))] if action.commands == ["MOCK AF1 true"]));
                            fed += 1;
                        }
                    }
                    OwnedOperation::Pick {..} => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Vacuum(on), Retract(_), PostPick(openpnp::routes::FeederActuation::Boolean(reset))] if on.on && reset.commands == ["MOCK AF2 false"]
                    )),
                    OwnedOperation::Place {..} => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Vacuum(off), Retract(_)] if !off.on
                    )),
                    _ => panic!("unexpected operation"),
                }
                Ok(())
            }).unwrap();
        }
        assert_eq!(
            fed,
            match mode {
                "Normal" => 32,
                "Disable" => 0,
                _ => 32 - used.len(),
            }
        );
    }
}

#[test]
fn auto_feed_refuses_undefined_mappings_and_unsupported_motion() {
    let (directory, job, xml) = auto_feed_fixture();
    for (input, message) in [
        (
            xml.replace(
                "actuator-value=\"2.5\"",
                "actuator-type=\"Double\" actuator-value=\"2.5\"",
            ),
            "unsupported legacy actuator-type",
        ),
        (
            xml.replace("actuator-value=\"2.5\"", "actuator-value=\"invalid\""),
            "invalid actuator-value",
        ),
        (
            xml.replace("actuator-name=\"Advance\"", ""),
            "requires actuator-name",
        ),
        (
            xml.replace(
                "post-pick-actuator-name=\"Reset\"",
                "post-pick-actuator-name=\"unknown\"",
            ),
            "missing actuators entry",
        ),
        (
            xml.replace(
                "actuator-value=\"2.5\"",
                "move-before-feed=\"invalid\" actuator-value=\"2.5\"",
            ),
            "invalid boolean",
        ),
    ] {
        fs::write(directory.path().join("machine.xml"), input).unwrap();
        let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

#[test]
fn cli_reports_ordered_offline_events_and_no_partial_plan_on_error() {
    let (directory, _, xml) = auto_feed_fixture();
    let machine = directory.path().join("machine.xml");
    let preview = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .args(["preview", "samples/pnp-test/pnp-test.job.xml", "--config"])
            .arg(directory.path())
            .args(["--gcode-feed-mm-per-min", "600", "--vacuum", "--auto-feed"])
            .output()
            .unwrap()
    };
    fs::write(
        &machine,
        xml.replace("feed-options=\"Normal\"", "feed-options=\"SkipNext\""),
    )
    .unwrap();
    let output = preview();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["offline"], true);
    assert_eq!(report["source_simulated"], false);
    assert_eq!(report["placements"], 32);
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 96);
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(step["operation_index"], index);
    }
    assert_eq!(steps[0]["events"][0]["event"], "skip_feed");
    assert_eq!(steps[1]["operation"], "pick");
    let pick = steps[1]["events"].as_array().unwrap();
    assert_eq!(
        pick.iter()
            .map(|event| event["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["approach", "contact", "vacuum", "retract", "post_pick"]
    );
    assert_eq!(pick[2]["on"], true);
    assert_eq!(pick[4]["commands"][0], "MOCK AF2 false");
    assert_eq!(steps[2]["events"][2]["on"], false);
    fs::write(
        machine,
        xml.replace(
            "post-pick-actuator-name=\"Reset\"",
            "post-pick-actuator-name=\"Missing\"",
        ),
    )
    .unwrap();
    let failed = preview();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("Missing"));
}

#[test]
fn cli_aligns_placements_and_motion_from_measured_fiducials() {
    let (directory, job) = fixture();
    let holder = &job.pending().next().unwrap().board_id;
    let measurements = directory.path().join("measurements.csv");
    let mut csv = csv::Writer::from_path(&measurements).unwrap();
    csv.write_record(["holder_id", "fiducial_id", "x_mm", "y_mm"])
        .unwrap();
    for mark in job
        .fiducials
        .iter()
        .filter(|mark| &mark.holder_id == holder)
    {
        csv.write_record([
            holder,
            &mark.fiducial_id,
            &(mark.pose.x_mm + 1.0).to_string(),
            &(mark.pose.y_mm + 2.0).to_string(),
        ])
        .unwrap();
    }
    csv.flush().unwrap();

    let run = |subcommand, options: &[&str], align| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"));
        command
            .args([subcommand, "samples/pnp-test/pnp-test.job.xml", "--config"])
            .arg(directory.path())
            .args(options);
        if align {
            command.arg("--measurements").arg(&measurements);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };

    let check_shift = |nominal: &serde_json::Value, aligned: &serde_json::Value| {
        for (axis, delta) in [("x_mm", 1.0), ("y_mm", 2.0)] {
            let shift = aligned[axis].as_f64().unwrap() - nominal[axis].as_f64().unwrap();
            assert!((shift - delta).abs() < 1e-8, "{axis} shifted by {shift}");
        }
    };
    let nominal = run("simulate", &[], false);
    let aligned = run("simulate", &[], true);
    let nominal_operations = nominal["operations"].as_array().unwrap();
    let aligned_operations = aligned["operations"].as_array().unwrap();
    let index = nominal_operations
        .iter()
        .position(|operation| {
            operation["operation"] == "place" && operation["board_id"] == holder.as_str()
        })
        .unwrap();
    assert_eq!(&nominal_operations[..index], &aligned_operations[..index]);
    check_shift(
        &nominal_operations[index]["nominal_pose"],
        &aligned_operations[index]["nominal_pose"],
    );

    let options = ["--gcode-feed-mm-per-min", "600"];
    let nominal = run("preview", &options, false);
    let aligned = run("preview", &options, true);
    assert_eq!(nominal["steps"][index - 1], aligned["steps"][index - 1]);
    let contact = |report: &serde_json::Value| report["steps"][index]["events"][1].clone();
    assert_eq!(contact(&aligned)["event"], "contact");
    check_shift(
        &contact(&nominal)["nozzle_pose"],
        &contact(&aligned)["nozzle_pose"],
    );
}

fn pump_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let (directory, job, xml) = auto_feed_fixture();
    let xml = xml.replace("id=\"H1\"", "id=\"H1\" pump-on-wait-milliseconds=\"275\"")
        .replace("<nozzles>", "<pump-actuator-name>Supply</pump-actuator-name><nozzles>")
        .replacen("<actuators>", r#"<actuators>
           <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="AP1" name="Supply" value-type="Boolean" driver-id="DRV165852d288e966d4"/>"#, 1)
        .replace("pick-dwell-milliseconds=\"0\"", "pick-dwell-milliseconds=\"12\"")
        .replace("place-dwell-milliseconds=\"0\"", "place-dwell-milliseconds=\"9\"");
    (directory, job, xml)
}

#[test]
fn shared_pump_startup_precedes_valve_and_release_dwell_follows_pump_off() {
    use openpnp::runtime::PreviewEvent::*;
    let (directory, job, xml) = pump_fixture();
    for mode in ["", "PartOn", "None"] {
        let config = if mode.is_empty() {
            xml.clone()
        } else {
            xml.replace(
                "id=\"H1\"",
                &format!("id=\"H1\" vacuum-pump-control=\"{mode}\""),
            )
        };
        fs::write(directory.path().join("machine.xml"), config).unwrap();
        let mut run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        run.start().unwrap();
        while run.state() == RunState::Running {
            run.step_with_preview(|step| {
                let events: Vec<_> = step.events().collect();
                match (step.operation, mode) {
                    (OwnedOperation::Pick {..}, "None") => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Vacuum(valve), Retract(_), PostPick(_)] if valve.on && valve.dwell_ms == 24)),
                    (OwnedOperation::Place {..}, "None") => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Vacuum(valve), Retract(_)] if !valve.on && valve.dwell_ms == 18)),
                    (OwnedOperation::Pick {..}, _) => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Pump(pump), Vacuum(valve), Retract(_), PostPick(_)]
                        if pump.on && pump.commands == ["MOCK AP1 true"] && pump.dwell_ms == 275 && valve.on && valve.dwell_ms == 24)),
                    (OwnedOperation::Place {..}, _) => assert!(matches!(events.as_slice(),
                        [Approach(_), Contact(_), Vacuum(valve), Pump(pump), Retract(_)]
                        if !valve.on && valve.dwell_ms == 0 && !pump.on && pump.commands == ["MOCK AP1 false"] && pump.dwell_ms == 18)),
                    _ => assert!(matches!(events.as_slice(), [Feed(_)])),
                }
                Ok(())
            }).unwrap();
        }
        assert_eq!(run.placement_changes().len(), 32);
    }
}

#[test]
fn invalid_pump_or_conflicting_outputs_fail_before_playback() {
    let (directory, job, xml) = pump_fixture();
    for (input, message) in [
        (
            xml.replace("Supply</pump-actuator-name>", "A1</pump-actuator-name>"),
            "assigned to both pump and vacuum valve",
        ),
        (
            xml.replace(
                "Supply</pump-actuator-name>",
                "Advance</pump-actuator-name>",
            ),
            "assigned to both feeder and pump",
        ),
        (
            xml.replace("actuator-name=\"Advance\"", "actuator-name=\"A1\""),
            "assigned to both feeder and vacuum valve",
        ),
        (
            xml.replace("MOCK {Id}", "MOCK"),
            "identical commands for feeder and pump",
        ),
        (
            xml.replace(
                "id=\"H1\"",
                "id=\"H1\" vacuum-pump-control=\"TaskDuration\"",
            ),
            "unsupported vacuum-pump-control",
        ),
        (
            xml.replace("id=\"H1\"", "id=\"H1\" vacuum-pump-control=\"KeepRunning\""),
            "unsupported vacuum-pump-control",
        ),
        (
            xml.replace(
                "pump-on-wait-milliseconds=\"275\"",
                "pump-on-wait-milliseconds=\"-1\"",
            ),
            "invalid pump-on-wait-milliseconds",
        ),
        (
            xml.replace(
                "<nozzles>",
                "<pump-actuator-name>Supply</pump-actuator-name><nozzles>",
            ),
            "ambiguous pump-actuator-name",
        ),
    ] {
        fs::write(directory.path().join("machine.xml"), input).unwrap();
        let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

fn pre_feed_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let (directory, job, xml) = auto_feed_fixture();
    let xml = xml
        .replace(
            "feed-options=\"Normal\"",
            "move-before-feed=\"true\" feed-options=\"Normal\"",
        )
        .replace(
            "x=\"30.0\" y=\"35.0\" z=\"-10.0\" rotation=\"0.0\"",
            "x=\"30.0\" y=\"35.0\" z=\"-10.0\" rotation=\"37.5\"",
        );
    (directory, job, xml)
}

fn rotation_fixture() -> (tempfile::TempDir, JobPlan, String) {
    use openpnp::alignment::{Alignment, FiducialMeasurement};

    let (directory, mut job, xml) = pre_feed_fixture();
    let holder = job.pending().next().unwrap().board_id.clone();
    job.placements.retain(|placement| {
        placement.board_id == holder && placement.enabled && !placement.already_placed
    });
    job.placements.sort_by_key(|placement| placement.rank);
    job.placements.truncate(2);
    job.placements[0].pose.rotation_deg = 0.0;
    job.placements[1].pose.rotation_deg = 30.0;
    let measurements: Vec<_> = job
        .fiducials
        .iter()
        .filter(|mark| mark.holder_id == holder)
        .map(|mark| FiducialMeasurement {
            holder_id: mark.holder_id.clone(),
            fiducial_id: mark.fiducial_id.clone(),
            x_mm: 100.0 - mark.pose.y_mm,
            y_mm: mark.pose.x_mm,
        })
        .collect();
    let aligned = Alignment::fit(&job, &measurements)
        .unwrap()
        .apply(job)
        .unwrap();
    assert_angle(aligned.placements[0].pose.rotation_deg, 90.0);
    assert_angle(aligned.placements[1].pose.rotation_deg, 120.0);
    (directory, aligned, xml)
}

fn assert_angle(angle: f64, expected: f64) {
    assert!(
        (angle - expected).abs() < 1e-8,
        "expected {expected}°, got {angle}°"
    );
}

fn assert_gcode_angle(point: &openpnp::routes::RoutePoint, expected: f64) {
    let command = &point.driver_commands[0].commands[0];
    let angle = command
        .split_whitespace()
        .find_map(|word| word.strip_prefix('C'))
        .unwrap()
        .parse()
        .unwrap();
    assert_angle(angle, expected);
}

#[test]
fn placement_angle_uses_each_aligned_place_angle_until_release() {
    use openpnp::{geometry::Pose, runtime::PreviewEvent::*};

    let (directory, job, xml) = rotation_fixture();
    let xml = xml.replace("move-before-feed=\"true\" ", "");
    let machine_path = directory.path().join("machine.xml");
    for mode in ["PlacementAngle", "AbsolutePartAngle"] {
        fs::write(
            &machine_path,
            xml.replace("id=\"N1\"", &format!("id=\"N1\" rotation-mode=\"{mode}\"")),
        )
        .unwrap();
        let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        let mut places = 0;
        for (index, operation) in run.operations().iter().enumerate() {
            let OwnedOperation::Place { nominal_pose, .. } = operation else {
                continue;
            };
            assert_eq!(*nominal_pose, job.placements[places].pose);
            let pick = run.step_preview(index - 1).unwrap();
            let pick_pose = Pose {
                x_mm: 30.0,
                y_mm: 35.0,
                z_mm: -10.0,
                rotation_deg: 37.5,
            };
            assert!(
                matches!(pick.operation, OwnedOperation::Pick { nominal_pose: Some(pose), .. } if *pose == pick_pose)
            );
            let pick_events: Vec<_> = pick.events().collect();
            let [
                Approach(pick_approach),
                Contact(pick_contact),
                Vacuum(on),
                Retract(pick_retract),
                PostPick(_),
            ] = pick_events.as_slice()
            else {
                panic!("unexpected pick events {pick_events:?}");
            };
            assert!(on.on);
            assert_eq!(pick_contact.nozzle_pose, pick_pose);
            let release_angle = if mode == "PlacementAngle" {
                0.0
            } else {
                nominal_pose.rotation_deg
            };
            let pick_angle = 37.5 - (nominal_pose.rotation_deg - release_angle);
            for point in [pick_approach, pick_contact, pick_retract] {
                assert_gcode_angle(point, pick_angle);
            }

            let place = run.step_preview(index).unwrap();
            let place_events: Vec<_> = place.events().collect();
            let [
                Approach(place_approach),
                Contact(place_contact),
                Vacuum(off),
                Retract(place_retract),
            ] = place_events.as_slice()
            else {
                panic!("unexpected place events {place_events:?}");
            };
            assert!(!off.on);
            assert_angle(
                place_contact.nozzle_pose.rotation_deg,
                nominal_pose.rotation_deg,
            );
            assert_angle(place_retract.nozzle_pose.rotation_deg, release_angle);
            for point in [place_approach, place_contact, place_retract] {
                assert_gcode_angle(point, release_angle);
            }
            places += 1;
        }
        assert_eq!(places, 2);
    }
}

#[test]
fn move_before_feed_keeps_the_placement_angle_pick_compensation() {
    use openpnp::runtime::PreviewEvent::*;

    let (directory, job, xml) = rotation_fixture();
    let xml = xml.replace("id=\"N1\"", "id=\"N1\" rotation-mode=\"PlacementAngle\"");
    for mode in ["Normal", "SkipNext", "Disable"] {
        fs::write(
            directory.path().join("machine.xml"),
            xml.replace(
                "feed-options=\"Normal\"",
                &format!("feed-options=\"{mode}\""),
            ),
        )
        .unwrap();
        let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        let mut used = std::collections::HashSet::new();
        let mut count = 0;
        for (index, operation) in run.operations().iter().enumerate() {
            let OwnedOperation::Feed { feeder_id, .. } = operation else {
                continue;
            };
            let feed = run.step_preview(index).unwrap();
            let pick = run.step_preview(index + 1).unwrap();
            let feed_events: Vec<_> = feed.events().collect();
            let pick_events: Vec<_> = pick.events().collect();
            let skip = mode == "Disable" || (mode == "SkipNext" && used.insert(feeder_id));
            let (approach, contact) = match (skip, feed_events.as_slice(), pick_events.as_slice()) {
                (
                    false,
                    [Approach(a), Feed(_)],
                    [Contact(c), Vacuum(_), Retract(_), PostPick(_)],
                )
                | (
                    true,
                    [SkipFeed],
                    [Approach(a), Contact(c), Vacuum(_), Retract(_), PostPick(_)],
                ) => (a, c),
                _ => panic!("unexpected feed {feed_events:?} or pick {pick_events:?}"),
            };
            assert_eq!(approach.nozzle_pose.rotation_deg, 37.5);
            assert_eq!(approach.nozzle_pose.z_mm, 0.0);
            assert_eq!(contact.nozzle_pose.z_mm, -10.0);
            let pick_angle = 37.5 - job.placements[count].pose.rotation_deg;
            assert_gcode_angle(approach, pick_angle);
            assert_gcode_angle(contact, pick_angle);
            count += 1;
        }
        assert_eq!(count, 2);
    }
}

#[test]
fn limited_articulation_centers_aligned_rotations_and_keeps_release_angle() {
    let (directory, job, xml) = rotation_fixture();
    fs::write(
        directory.path().join("machine.xml"),
        xml.replace(
            "id=\"N1\"",
            "id=\"N1\" rotation-mode=\"LimitedArticulation\"",
        ),
    )
    .unwrap();
    let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
    let routes: Vec<_> = (0..run.operations().len())
        .filter_map(|index| run.route(index))
        .collect();
    assert_eq!(routes.len(), 4);
    for (pair, [pick, place]) in routes
        .chunks_exact(2)
        .zip([[-48.75, 3.75], [-63.75, 18.75]])
    {
        for point in [&pair[0].approach, &pair[0].contact, &pair[0].retract] {
            assert_gcode_angle(point, pick);
        }
        for point in [&pair[1].approach, &pair[1].contact, &pair[1].retract] {
            assert_gcode_angle(point, place);
        }
        assert_angle(pair[0].contact.nozzle_pose.rotation_deg, 37.5);
        assert_angle(pair[1].retract.nozzle_pose.rotation_deg, place);
    }
}

#[test]
fn limited_articulation_distributes_remaining_tolerance_inside_soft_limits() {
    let (directory, mut job, xml) = rotation_fixture();
    job.placements.truncate(1);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let rotation = doc
        .descendants()
        .find(|node| node.attribute("name") == Some("RotationN1"))
        .unwrap()
        .range();
    let mut machine = xml.clone();
    machine.replace_range(
        rotation.clone(),
        &xml[rotation]
            .replace(
                "wrap-around-rotation=\"true\"",
                "wrap-around-rotation=\"false\"",
            )
            .replace(
                "soft-limit-low-enabled=\"false\"",
                "soft-limit-low-enabled=\"true\"",
            )
            .replace(
                "soft-limit-high-enabled=\"false\"",
                "soft-limit-high-enabled=\"true\"",
            )
            .replace(
                "<soft-limit-low value=\"0.0\"",
                "<soft-limit-low value=\"-40.0\"",
            )
            .replace(
                "<soft-limit-high value=\"0.0\"",
                "<soft-limit-high value=\"20.0\"",
            ),
    );
    let path = directory.path().join("machine.xml");
    let machine = machine.replace(
        "id=\"N1\"",
        "id=\"N1\" rotation-mode=\"LimitedArticulation\" max-pick-articulation-angle=\"30\"",
    );
    fs::write(&path, &machine).unwrap();
    let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
    let routes: Vec<_> = (0..run.operations().len())
        .filter_map(|index| run.route(index))
        .collect();
    assert_gcode_angle(&routes[0].contact, -36.25);
    assert_gcode_angle(&routes[1].contact, 16.25);
    assert_gcode_angle(&routes[1].retract, 16.25);

    fs::write(
        &path,
        machine.replace(
            "<soft-limit-high value=\"20.0\"",
            "<soft-limit-high value=\"10.0\"",
        ),
    )
    .unwrap();
    let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
        .err()
        .expect("an impossible articulation was accepted");
    assert!(format!("{error:#}").contains("LimitedArticulation nozzle N1 cannot reach"));
}

fn minimal_rotation_machine(xml: &str, home: f64) -> String {
    let doc = roxmltree::Document::parse(xml).unwrap();
    let rotation = doc
        .descendants()
        .find(|node| node.attribute("name") == Some("RotationN1"))
        .unwrap()
        .range();
    let mut machine = xml.to_owned();
    machine.replace_range(
        rotation.clone(),
        &xml[rotation].replace(
            r#"<home-coordinate value="0.0""#,
            &format!(r#"<home-coordinate value="{home}""#),
        ),
    );
    machine.replace(r#"id="N1""#, r#"id="N1" rotation-mode="MinimalRotation""#)
}

#[test]
fn minimal_rotation_starts_at_home_and_carries_actual_place_angle_to_next_feed() {
    use openpnp::runtime::PreviewEvent;

    let (directory, job, xml) = rotation_fixture();
    let machine = minimal_rotation_machine(&xml, 20.0);
    fs::write(directory.path().join("machine.xml"), machine).unwrap();
    let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
    let routes: Vec<_> = (0..run.operations().len())
        .filter_map(|index| run.route(index))
        .collect();
    for (pair, [pick, place]) in routes.chunks_exact(2).zip([[20.0, 72.5], [72.5, 155.0]]) {
        let feed = run.step_preview(pair[0].operation_index - 1).unwrap();
        let feed_approach = feed
            .events()
            .find_map(|event| match event {
                PreviewEvent::Approach(point) => Some(point),
                _ => None,
            })
            .unwrap();
        assert_gcode_angle(feed_approach, pick);
        assert_gcode_angle(&pair[0].contact, pick);
        assert_gcode_angle(&pair[1].contact, place);
        assert_gcode_angle(&pair[1].retract, place);
        assert_angle(pair[0].contact.nozzle_pose.rotation_deg, 37.5);
    }
}

#[test]
fn minimal_rotation_preserves_half_turn_ties_and_multi_turn_home_winding() {
    let (directory, mut job, xml) = rotation_fixture();
    job.placements.truncate(1);
    for home in [-142.5, 217.5, 720.0, -720.0] {
        fs::write(
            directory.path().join("machine.xml"),
            minimal_rotation_machine(&xml, home),
        )
        .unwrap();
        let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        let pick = (0..run.operations().len())
            .find_map(|index| run.route(index))
            .unwrap();
        assert_gcode_angle(&pick.contact, home);
    }
}

#[test]
fn preview_rejects_unimplemented_nozzle_rotation_modes() {
    let (directory, job, xml) = pre_feed_fixture();
    let mode = "UnknownRotationMode";
    fs::write(
        directory.path().join("machine.xml"),
        xml.replace("id=\"N1\"", &format!("id=\"N1\" rotation-mode=\"{mode}\"")),
    )
    .unwrap();
    let error = JobRun::preview(&job, directory.path(), 600.0, PreviewOptions::default())
        .err()
        .expect("an unimplemented nozzle rotation mode was accepted");
    let message = format!("{error:#}");
    assert!(
        message.contains("unsupported nozzle rotation mode"),
        "{message}"
    );
    assert!(message.contains(mode), "{message}");
    assert!(message.contains("N1"), "{message}");
}

#[test]
fn move_before_feed_transfers_one_checked_approach_only_for_active_feeds() {
    use openpnp::{geometry::Pose, runtime::PreviewEvent::*};
    let (directory, job, xml) = pre_feed_fixture();
    let expected = Pose {
        x_mm: 30.0,
        y_mm: 35.0,
        z_mm: 0.0,
        rotation_deg: 37.5,
    };
    for mode in ["Normal", "SkipNext", "Disable"] {
        fs::write(
            directory.path().join("machine.xml"),
            xml.replace(
                "feed-options=\"Normal\"",
                &format!("feed-options=\"{mode}\""),
            ),
        )
        .unwrap();
        let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
        let mut used = std::collections::HashSet::new();
        let mut count = 0;
        for (index, op) in run.operations().iter().enumerate() {
            let OwnedOperation::Feed { feeder_id, .. } = op else {
                continue;
            };
            let feed = run.step_preview(index).unwrap();
            let pick = run.step_preview(index + 1).unwrap();
            let mut events = feed.events().chain(pick.events());
            let skip = mode == "Disable" || (mode == "SkipNext" && used.insert(feeder_id));
            if skip {
                assert!(matches!(events.next(), Some(SkipFeed)));
                assert_eq!(feed.events().count(), 1);
            } else {
                assert_eq!(feed.events().count(), 2);
            }
            let Some(Approach(point)) = events.next() else {
                panic!("missing approach")
            };
            assert_eq!(point.nozzle_pose, expected);
            assert!(point.driver_commands[0].commands[0].contains("Z0.0000 C37.5000"));
            if !skip {
                assert!(matches!(events.next(), Some(Feed(_))));
            }
            assert!(matches!(events.collect::<Vec<_>>().as_slice(),
                [Contact(c), Vacuum(_), Retract(_), PostPick(_)] if c.nozzle_pose == Pose {z_mm: -10.0, ..expected}));
            count += 1;
        }
        assert_eq!(count, 32);
    }
}

#[test]
fn move_before_feed_rejects_unsupported_or_unverifiable_approaches() {
    let (directory, job, xml) = pre_feed_fixture();
    for (input, message) in [
        (
            xml.replace(
                "x=\"30.0\" y=\"35.0\" z=\"-10.0\"",
                "x=\"30.0\" y=\"35.0\" z=\"0.0\"",
            ),
            "Safe Z above the pick",
        ),
        (
            xml.replace(
                "safe-zone-low-enabled=\"true\"",
                "safe-zone-low-enabled=\"false\"",
            ),
            "no configured lower Safe Z",
        ),
        (
            xml.replace("x=\"30.0\" y=\"35.0\" z=\"-10.0\"", "x=\"30.0\" y=\"35.0\""),
            "requires z",
        ),
    ] {
        fs::write(directory.path().join("machine.xml"), input).unwrap();
        let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

fn two_nozzle_fixture() -> (tempfile::TempDir, JobPlan, String) {
    let (directory, job, xml) = auto_feed_fixture();
    let packages = directory.path().join("packages.xml");
    let original = fs::read_to_string(&packages).unwrap();
    let (before, after) = original.split_once("<package id=\"R0603\">").unwrap();
    fs::write(
        packages,
        format!(
            "{before}<package id=\"R0603\">{}",
            after.replacen("NT1", "NT2", 1)
        ),
    )
    .unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let by_id = |id: &str| {
        doc.descendants()
            .find(|node| node.attribute("id") == Some(id))
            .unwrap()
            .range()
    };
    let nozzle = xml[by_id("N1")]
        .replace("N1", "N2")
        .replace("NT1", "NT2")
        .replace(">A1<", ">A2<");
    let tip = xml[by_id("NT1")].replace("NT1", "NT2");
    let valve = xml[by_id("A1")].replace("A1", "A2");
    let source = fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let source_doc = roxmltree::Document::parse(&source).unwrap();
    let strip = source_doc
        .descendants()
        .find(|node| node.attribute("id") == Some("F2"))
        .unwrap();
    let xml = xml
        .replace(&xml[by_id("F2")], &source[strip.range()])
        .replace("</nozzles>", &format!("{nozzle}</nozzles>"))
        .replace("</nozzle-tips>", &format!("{tip}</nozzle-tips>"))
        .replacen("</actuators>", &format!("{valve}</actuators>"), 1);
    (directory, job, xml)
}

#[test]
fn placement_angle_pairs_interleaved_picks_by_nozzle() {
    use openpnp::{geometry::Pose, simulation::Simulation};

    let (directory, _, xml) = two_nozzle_fixture();
    let path = directory.path().join("machine.xml");
    let xml = xml.replace(
        "class=\"org.openpnp.machine.reference.ReferenceNozzle\"",
        "class=\"org.openpnp.machine.reference.ReferenceNozzle\" rotation-mode=\"PlacementAngle\"",
    );
    fs::write(&path, xml).unwrap();
    let machine = MachineConfiguration::load(directory.path()).unwrap();
    let kinematics = Kinematics::load(&path).unwrap();
    let gcode = GcodeConfiguration::load(&path).unwrap();
    let pose = Pose {
        x_mm: 30.0,
        y_mm: 35.0,
        z_mm: -10.0,
        rotation_deg: 37.5,
    };
    let pick = |nozzle_id, feeder_id, part_id| Operation::Pick {
        nozzle_id,
        feeder_id,
        part_id,
        nominal_pose: Some(pose),
    };
    let place = |nozzle_id, placement_id, part_id, rotation_deg| Operation::Place {
        nozzle_id,
        board_id: "board",
        placement_id,
        part_id,
        nominal_pose: Pose {
            rotation_deg,
            ..pose
        },
    };
    let simulation = Simulation {
        placements: 2,
        tip_changes: 0,
        operations: vec![
            pick("N1", "F5", "R0805-1K"),
            pick("N2", "F2", "R0603-1K"),
            place("N2", "R2", "R0603-1K", -30.0),
            place("N1", "R1", "R0805-1K", 90.0),
        ],
    };
    let routes = preview_routes(&simulation, &machine, &kinematics, Some((&gcode, 600.0))).unwrap();
    assert_eq!(routes.len(), 4);
    for (route, (nozzle, expected)) in
        routes
            .iter()
            .zip([("N1", -52.5), ("N2", 67.5), ("N2", 0.0), ("N1", 0.0)])
    {
        assert_eq!(route.nozzle_id, nozzle);
        assert_gcode_angle(&route.contact, expected);
        assert_gcode_angle(&route.retract, expected);
    }
}

#[test]
fn mixed_feeders_route_vacuum_to_the_assigned_nozzle_only() {
    let (directory, job, xml) = two_nozzle_fixture();
    let path = directory.path().join("machine.xml");
    fs::write(&path, &xml).unwrap();
    let run = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS).unwrap();
    let mut nozzles = std::collections::HashSet::new();
    for (index, operation) in run.operations().iter().enumerate() {
        let step = run.step_preview(index).unwrap();
        match operation {
            OwnedOperation::Feed { feeder_id, .. } => {
                assert_eq!(step.events().count(), usize::from(feeder_id != "F2"))
            }
            OwnedOperation::Pick {
                nozzle_id, part_id, ..
            }
            | OwnedOperation::Place {
                nozzle_id, part_id, ..
            } => {
                let (nozzle, valve) = if part_id == "R0603-1K" {
                    ("N2", "A2")
                } else {
                    ("N1", "A1")
                };
                assert_eq!(nozzle_id, nozzle);
                assert_eq!(
                    step.route.unwrap().vacuum.as_ref().unwrap().actuator_id,
                    valve
                );
                nozzles.insert(nozzle);
            }
            _ => panic!("unexpected tip change"),
        }
    }
    assert_eq!(nozzles.len(), 2);

    // Distinct IDs can still target the same valve through the same local Index.
    let alias = VALVE.replace("head-mountable-id=\"A1\"", "head-mountable-id=\"A2\"");
    fs::write(
        &path,
        xml.replace("</driver>", &format!("{alias}</driver>")),
    )
    .unwrap();
    let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
        .err()
        .expect("two nozzles use the same physical valve command");
    assert!(
        format!("{error:#}").contains("identical vacuum commands"),
        "{error:#}"
    );

    fs::write(&path, xml.replace(">A2<", ">A1<")).unwrap();
    let error = JobRun::preview(&job, directory.path(), 600.0, ALL_OUTPUTS)
        .err()
        .unwrap();
    assert!(
        format!("{error:#}").contains("shared by active nozzles"),
        "{error:#}"
    );
}

#[test]
fn feeder_only_preflight_reserves_nozzle_outputs_and_rejects_duplicate_ids() {
    let (directory, job, xml) = pump_fixture();
    for (input, message) in [
        (
            xml.replace("actuator-name=\"Advance\"", "actuator-name=\"A1\""),
            "both feeder and vacuum valve",
        ),
        (
            xml.replace("actuator-name=\"Advance\"", "actuator-name=\"Supply\""),
            "both feeder and pump",
        ),
        (
            xml.replace("id=\"IGNORED\"", "id=\"AF1\""),
            "ambiguous actuator ID",
        ),
    ] {
        fs::write(directory.path().join("machine.xml"), input).unwrap();
        let error = JobRun::preview(
            &job,
            directory.path(),
            600.0,
            PreviewOptions {
                vacuum: false,
                auto_feed: true,
            },
        )
        .err()
        .unwrap();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

const RAW_X: &str = "AXS160eec8a16c57c98";
const RAW_Z: &str = "AXS160eec8a16d12a0c";

#[test]
fn route_pre_move_uses_previous_waypoint_and_optional_start_coordinates() {
    let (directory, job) = pre_move_fixture();
    let config = directory.path();
    let path = config.join("machine.xml");
    let machine = MachineConfiguration::load(config).unwrap();
    let kinematics = Kinematics::load(&path).unwrap();
    let gcode = GcodeConfiguration::load(&path).unwrap();
    let simulation = simulate(&job, &machine).unwrap();
    let routes = preview_routes(&simulation, &machine, &kinematics, Some((&gcode, 600.0))).unwrap();
    let route = &routes[0];
    assert!(
        route.approach.driver_commands[0]
            .pre_move_commands
            .is_empty()
    );
    let approach_x = axis_coordinate(&route.approach, RAW_X);
    let approach_z = axis_coordinate(&route.approach, RAW_Z);
    let contact_z = axis_coordinate(&route.contact, RAW_Z);
    assert_eq!(
        route.contact.driver_commands[0].pre_move_commands,
        [format!("M42 P3 S{approach_z:.2}")]
    );
    assert_eq!(
        route.retract.driver_commands[0].pre_move_commands,
        [format!("M42 P3 S{contact_z:.2}")]
    );

    let mut start = route
        .approach
        .axes
        .iter()
        .map(|axis| (axis.id.clone(), axis.coordinate))
        .collect::<std::collections::HashMap<_, _>>();
    start.insert(RAW_X.to_owned(), approach_x - 5.0);
    let started = preview_routes_with_start(
        &simulation,
        &machine,
        &kinematics,
        Some((&gcode, 600.0)),
        Some(&start),
    )
    .unwrap();
    assert_eq!(
        started[0].approach.driver_commands[0].pre_move_commands,
        [format!("M42 P1 S{:.2}", approach_x - 5.0)]
    );
    assert_eq!(
        started[0].contact.driver_commands[0].pre_move_commands,
        route.contact.driver_commands[0].pre_move_commands
    );
    assert_eq!(
        started[1].approach.driver_commands[0].pre_move_commands,
        Vec::<String>::new()
    );

    let missing = std::collections::HashMap::new();
    let error = preview_routes_with_start(
        &simulation,
        &machine,
        &kinematics,
        Some((&gcode, 600.0)),
        Some(&missing),
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("pre-move command for axis"),
        "{error:#}"
    );
}

#[test]
fn cli_axes_and_simulate_accept_previous_raw_axes() {
    let (directory, _) = pre_move_fixture();
    let config = directory.path();
    let machine = config.join("machine.xml");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("axes")
        .arg(&machine)
        .args([
            "--nozzle",
            "N1",
            "--x-mm",
            "20",
            "--y-mm",
            "30",
            "--z-mm",
            "0",
            "--rotation-deg",
            "10",
            "--gcode-feed-mm-per-min",
            "600",
            "--previous-axis",
            "X=10",
            "--previous-axis",
            "Y=10",
            "--previous-axis",
            "Z=0",
            "--previous-axis",
            "C=0",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let moves: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!moves[0]["pre_move_commands"].as_array().unwrap().is_empty());

    let missing = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("axes")
        .arg(&machine)
        .args([
            "--nozzle",
            "N1",
            "--x-mm",
            "20",
            "--y-mm",
            "30",
            "--z-mm",
            "0",
            "--rotation-deg",
            "10",
            "--gcode-feed-mm-per-min",
            "600",
            "--previous-axis",
            "X=10",
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("requires its previous coordinate"));

    let job = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/pnp-test/pnp-test.job.xml");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .arg("simulate")
        .arg(&job)
        .arg("--config")
        .arg(config)
        .args([
            "--motion",
            "--gcode-feed-mm-per-min",
            "600",
            "--previous-axis",
            "X=0",
            "--previous-axis",
            "Y=0",
            "--previous-axis",
            "Z=0",
            "--previous-axis",
            "C=0",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !report["routes"][0]["approach"]["driver_commands"][0]["pre_move_commands"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}
