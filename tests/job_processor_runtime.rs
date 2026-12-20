use std::{fs, path::Path};

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    machine::MachineConfiguration,
    runtime::JobRun,
    simulation::{Operation, simulate, simulate_ordered},
};

fn machine_xml(processor: Option<&str>) -> String {
    let processor = match processor {
        Some(processor) => format!("<pnp-job-processor {processor}/>"),
        None => String::new(),
    };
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
                    <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="FB" enabled="true" part-id="B">
                        <location units="Millimeters" x="40" y="35" z="-3"/>
                    </feeder>
                </feeders>
                <nozzle-tips>
                    <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T"/>
                </nozzle-tips>
            </machine>
        </openpnp-machine>"#
    )
}

fn board_xml(name: &str, placements: &[(&str, &str, f64, i32)]) -> String {
    let mut xml = format!(
        r#"<openpnp-board name="{name}">
            <dimensions units="Millimeters" x="50" y="50"/>
            <placements>"#
    );
    for (id, part_id, x, rank) in placements {
        xml.push_str(&format!(
            r#"<placement id="{id}" side="Top" part-id="{part_id}" type="Place" rank="{rank}">
                <location units="Millimeters" x="{x}" y="10" rotation="0"/>
            </placement>"#
        ));
    }
    xml.push_str("</placements></openpnp-board>");
    xml
}

/// Build a minimal configuration and job with four pending placements.
///
/// Saved rank order is P0 (A, B2), P1 (B, B1), P2 (A, B1), P3 (B, B2).
/// Part A is 2 mm high, part B is 1 mm high. Feeder FA is at X=30, FB at X=40.
fn fixture(processor: Option<&str>) -> (tempfile::TempDir, openpnp::job::JobPlan) {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    fs::write(config.join("machine.xml"), machine_xml(processor)).unwrap();
    fs::write(
        config.join("parts.xml"),
        r#"<openpnp-parts>
            <part id="A" package-id="PK" height="2" height-units="Millimeters"/>
            <part id="B" package-id="PK" height="1" height-units="Millimeters"/>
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
    let board1 = config.join("b1.board.xml");
    let board2 = config.join("b2.board.xml");
    fs::write(
        &board1,
        board_xml("B1", &[("P2", "A", 10.0, 2), ("P1", "B", 25.0, 1)]),
    )
    .unwrap();
    fs::write(
        &board2,
        board_xml("B2", &[("P0", "A", 20.0, 0), ("P3", "B", 15.0, 3)]),
    )
    .unwrap();
    let job = config.join("job.xml");
    let mount = |id: &str, source: &Path| JobMount {
        id: id.into(),
        source: source.to_path_buf(),
        kind: MountKind::Board,
        side: Side::Top,
        nominal_pose: Pose::default(),
        enabled: true,
        check_fiducials: false,
    };
    create_job(&job, &[mount("B1", &board1), mount("B2", &board2)]).unwrap();
    let plan = load_job(&job).unwrap();
    (directory, plan)
}

fn placement_order(processor: Option<&str>) -> Vec<String> {
    let (directory, job) = fixture(processor);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let result = simulate_ordered(&job, &config).unwrap();
    placement_ids(result.operations)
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

#[test]
fn applies_saved_job_order_hints_in_runtime_planning() {
    let cases: [(&str, &[&str]); 8] = [
        ("Part", &["P0", "P2", "P1", "P3"]),
        ("PartHeight", &["P1", "P3", "P0", "P2"]),
        ("PartBoard", &["P2", "P0", "P1", "P3"]),
        ("HeightPartBoard", &["P1", "P3", "P2", "P0"]),
        ("BoardPart", &["P2", "P1", "P0", "P3"]),
        ("PickLocation", &["P2", "P0", "P1", "P3"]),
        ("PickPlaceLocation", &["P2", "P0", "P3", "P1"]),
        ("Unsorted", &["P0", "P1", "P2", "P3"]),
    ];
    for (order, expected) in cases {
        let processor = format!(r#"job-order="{order}""#);
        assert_eq!(
            placement_order(Some(&processor)),
            expected,
            "unexpected order for {order}"
        );
    }
}

#[test]
fn keeps_saved_rank_order_for_tip_based_hints_and_missing_processor() {
    let expected = ["P0", "P1", "P2", "P3"];
    assert_eq!(placement_order(None), expected);
    for order in ["NozzleTips", "NozzleTipsByFlexibility"] {
        let processor = format!(r#"job-order="{order}""#);
        assert_eq!(
            placement_order(Some(&processor)),
            expected,
            "unexpected order for {order}"
        );
    }
}

#[test]
fn legacy_offline_simulate_keeps_saved_rank_order() {
    // Existing offline preview callers and their fixtures expect the saved rank
    // order even when the machine carries a non-default job-order hint.
    let (directory, job) = fixture(Some(r#"job-order="PartHeight""#));
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let result = simulate(&job, &config).unwrap();
    assert_eq!(placement_ids(result.operations), ["P0", "P1", "P2", "P3"]);
}

#[test]
fn exposes_saved_job_processor_settings_on_the_run() {
    let (directory, job) = fixture(Some(
        r#"job-order="BoardPart" max-vision-retries="4" max-placement-retries="7"
           fiducial-level="2" stepping-to-next-motion="false"
           optimize-multiple-nozzles="false" pre-rotate-all-nozzles="false""#,
    ));
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let run = JobRun::new(&job, &config).unwrap();
    let processor = run.job_processor();
    assert_eq!(processor.max_vision_retries, 4);
    assert_eq!(processor.max_placement_retries, 7);
    assert_eq!(processor.fiducial_level, 2);
    assert!(!processor.stepping_to_next_motion);
    assert!(!processor.optimize_multiple_nozzles);
    assert!(!processor.pre_rotate_all_nozzles);
    let places = run
        .operations()
        .iter()
        .filter_map(|operation| match operation {
            openpnp::simulation::OwnedOperation::Place { placement_id, .. } => {
                Some(placement_id.as_str())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(places, ["P2", "P1", "P0", "P3"]);
}

#[cfg(feature = "controller")]
#[test]
fn configured_live_driver_uses_the_driver_model() {
    let (directory, _job) = fixture(None);
    assert_eq!(
        openpnp::runtime::configured_live_driver(directory.path()).unwrap(),
        "D"
    );
}
