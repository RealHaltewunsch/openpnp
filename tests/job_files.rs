use std::fs;

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, PlacementStateChange, create_job, load_job, write_edited_job},
};

const BOARD: &[u8] =
    include_bytes!("../src/test/resources/config/JobProcessorTest/pnp-test.board.xml");

#[test]
fn creates_and_edits_an_openpnp_job_without_overwriting_its_source() {
    let directory = tempfile::tempdir().unwrap();
    let board = directory.path().join("board & parts.xml");
    fs::write(&board, BOARD).unwrap();
    let job = directory.path().join("test.job.xml");
    let mount = JobMount {
        id: "Brd1".into(),
        source: board,
        kind: MountKind::Board,
        side: Side::Top,
        nominal_pose: Pose::default(),
        enabled: true,
        check_fiducials: true,
    };
    create_job(&job, std::slice::from_ref(&mount)).unwrap();
    let original = fs::read_to_string(&job).unwrap();
    assert!(original.contains("file-name=\"board &amp; parts.xml\""));
    assert!(create_job(&job, &[mount]).is_err());

    let output = directory.path().join("edited.job.xml");
    write_edited_job(
        &job,
        &output,
        &[
            PlacementStateChange {
                board_id: "Brd1".into(),
                placement_id: "R1".into(),
                enabled: Some(false),
                placed: Some(true),
            },
            PlacementStateChange {
                board_id: "Brd1".into(),
                placement_id: "R8".into(),
                enabled: Some(false),
                placed: Some(true),
            },
        ],
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&job).unwrap(), original);
    let plan = load_job(&output).unwrap();
    let entry = plan
        .placements
        .iter()
        .find(|row| row.placement_id == "R1")
        .unwrap();
    assert!(!entry.enabled && entry.already_placed);
    assert_eq!(plan.pending().count(), 10);
}

#[test]
fn updates_saved_legacy_array_status_in_both_serialized_locations() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("pnp-test.board.xml"), BOARD).unwrap();
    let job = directory.path().join("array.job.xml");
    let original = include_str!("fixtures/legacy-array.job.xml")
        .replace("../../src/test/resources/config/JobProcessorTest/", "");
    fs::write(&job, &original).unwrap();
    let output = directory.path().join("resumed.job.xml");
    write_edited_job(
        &job,
        &output,
        &[PlacementStateChange {
            board_id: "Pnl1⇒Brd[1,2]".into(),
            placement_id: "R13".into(),
            placed: Some(false),
            ..Default::default()
        }],
    )
    .unwrap();

    let plan = load_job(output).unwrap();
    assert_eq!(plan.pending().count(), 12);
    assert_eq!(fs::read_to_string(job).unwrap(), original);
}
