use std::fs;

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    machine::MachineConfiguration,
    runtime::JobRun,
    simulation::{Operation, simulate, simulate_ordered},
};

/// Build a machine with one head, one nozzle, one part feeder and one board.
///
/// Board placements are saved in rank order P0 (x=60), P1 (x=1),
/// P2 (x=61), P3 (x=0), all at y=10 with part A. The feeder is at (30, 35).
/// The saved rank order is therefore not the shortest travel order.
fn fixture(processor: &str) -> (tempfile::TempDir, openpnp::job::JobPlan) {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    fs::write(
        config.join("machine.xml"),
        format!(
            r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                {processor}
                <heads>
                    <head class="org.openpnp.machine.reference.ReferenceHead" id="H">
                        <nozzles>
                            <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N" current-nozzle-tip-id="T">
                                <compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids>
                            </nozzle>
                        </nozzles>
                    </head>
                </heads>
                <drivers>
                    <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters"/>
                </drivers>
                <feeders>
                    <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="FA" enabled="true" part-id="A">
                        <location units="Millimeters" x="30" y="35" z="-3"/>
                    </feeder>
                </feeders>
                <nozzle-tips>
                    <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T"/>
                </nozzle-tips>
            </machine>
        </openpnp-machine>"#
        ),
    )
    .unwrap();
    fs::write(
        config.join("parts.xml"),
        r#"<openpnp-parts>
            <part id="A" package-id="PK" height="2" height-units="Millimeters"/>
        </openpnp-parts>"#,
    )
    .unwrap();
    fs::write(
        config.join("packages.xml"),
        r#"<openpnp-packages>
            <package id="PK"><compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids></package>
        </openpnp-packages>"#,
    )
    .unwrap();
    let board = config.join("board.xml");
    let placements = [
        ("P0", "A", 60.0, 0),
        ("P1", "A", 1.0, 1),
        ("P2", "A", 61.0, 2),
        ("P3", "A", 0.0, 3),
    ];
    let mut board_xml = String::from(
        r#"<openpnp-board name="B">
            <dimensions units="Millimeters" x="80" y="50"/>
            <placements>"#,
    );
    for (id, part_id, x, rank) in placements {
        board_xml.push_str(&format!(
            r#"<placement id="{id}" side="Top" part-id="{part_id}" type="Place" rank="{rank}">
                <location units="Millimeters" x="{x}" y="10" rotation="0"/>
            </placement>"#
        ));
    }
    board_xml.push_str("</placements></openpnp-board>");
    fs::write(&board, board_xml).unwrap();
    let job_path = config.join("job.xml");
    create_job(
        &job_path,
        &[JobMount {
            id: "B".into(),
            source: board,
            kind: MountKind::Board,
            side: Side::Top,
            nominal_pose: Pose::default(),
            enabled: true,
            check_fiducials: false,
        }],
    )
    .unwrap();
    let plan = load_job(&job_path).unwrap();
    (directory, plan)
}

fn placement_ids(operations: Vec<Operation<'_>>) -> Vec<String> {
    operations
        .into_iter()
        .filter_map(|operation| match operation {
            Operation::Place { placement_id, .. } => Some(placement_id.to_owned()),
            _ => None,
        })
        .collect()
}

fn ordered(processor: &str) -> Vec<String> {
    let (directory, job) = fixture(processor);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    placement_ids(simulate_ordered(&job, &config).unwrap().operations)
}

fn processor(element: &str) -> String {
    format!(r#"<pnp-job-processor job-order="Part">{element}</pnp-job-processor>"#)
}

#[test]
fn planner_strategy_and_optimization_flag_control_travel_order() {
    let rank_order = ["P0", "P1", "P2", "P3"];
    let minimized = ["P1", "P0", "P3", "P2"];

    let minimize = processor(
        r#"<planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner" strategy="Minimize"/>"#,
    );
    let start_as_planned = processor(
        r#"<planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner" strategy="StartAsPlanned"/>"#,
    );
    let fully_as_planned = processor(
        r#"<planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner" strategy="FullyAsPlanned"/>"#,
    );
    let no_optimization = processor(
        r#"<planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner" strategy="Minimize"/>"#,
    )
    .replace(
        r#"<pnp-job-processor job-order="Part">"#,
        r#"<pnp-job-processor job-order="Part" optimize-multiple-nozzles="false">"#,
    );

    assert_eq!(ordered(&minimize), minimized);
    assert_eq!(ordered(&start_as_planned), minimized);
    assert_eq!(ordered(&fully_as_planned), rank_order);
    assert_eq!(ordered(&no_optimization), rank_order);
    // A saved job processor without a planner element keeps legacy ordering.
    assert_eq!(ordered(&processor("")), rank_order);
    assert_eq!(ordered(""), rank_order);
}

#[test]
fn job_run_uses_ordered_planning_and_exposes_saved_settings() {
    let element = r#"<pnp-job-processor job-order="Part" max-vision-retries="1" max-placement-retries="2" feeder-fault-limit="2" feeder-fault-window-size="4" stepping-to-next-motion="false" optimize-multiple-nozzles="true" pre-rotate-all-nozzles="false"><planner class="org.openpnp.machine.reference.ReferencePnpJobProcessor$SimplePnpJobPlanner" strategy="Minimize"/></pnp-job-processor>"#;
    let (directory, job) = fixture(element);
    let config = MachineConfiguration::load(directory.path()).unwrap();

    // The legacy offline simulation keeps saved rank order.
    assert_eq!(
        placement_ids(simulate(&job, &config).unwrap().operations),
        ["P0", "P1", "P2", "P3"]
    );

    let run = JobRun::new(&job, &config).unwrap();
    let settings = run.job_processor();
    assert_eq!(settings.max_vision_retries, 1);
    assert_eq!(settings.max_placement_retries, 2);
    assert_eq!(settings.feeder_fault_limit, 2);
    assert_eq!(settings.feeder_fault_window_size, 4);
    assert!(!settings.stepping_to_next_motion);
    assert!(settings.optimize_multiple_nozzles);
    assert!(!settings.pre_rotate_all_nozzles);
    assert_eq!(
        run.operations()
            .iter()
            .filter_map(|operation| match operation {
                openpnp::simulation::OwnedOperation::Place { placement_id, .. } => {
                    Some(placement_id.as_str())
                }
                _ => None,
            })
            .collect::<Vec<_>>(),
        ["P1", "P0", "P3", "P2"]
    );
}
