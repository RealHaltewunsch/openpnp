use std::path::{Path, PathBuf};

use openpnp::{geometry::Side, job::load_job};

fn repository_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

#[test]
fn plans_existing_panelized_job() {
    let path =
        repository_file("src/test/resources/config/JobProcessorTest/pnp-test-panelized.job.xml");
    let plan = load_job(path).unwrap();

    assert_eq!((plan.board_count, plan.panel_count), (8, 2));
    assert_eq!(plan.pending().count(), 96);
    let cases = [
        (
            "Brd7",
            "R13",
            Side::Bottom,
            163.805368,
            122.286385,
            -140.606916,
        ),
        (
            "Pnl1⇒Brd1",
            "R1",
            Side::Top,
            253.396830,
            19.545828,
            8.705368,
        ),
    ];
    for (board, placement, side, x, y, angle) in cases {
        let target = plan
            .placements
            .iter()
            .find(|row| row.board_id == board && row.placement_id == placement)
            .unwrap();
        assert_eq!(target.side, side);
        assert_eq!(target.pose.z_mm, -10.0);
        for (actual, expected) in [
            (target.pose.x_mm, x),
            (target.pose.y_mm, y),
            (target.pose.rotation_deg, angle),
        ] {
            assert!(
                (actual - expected).abs() < 1e-6,
                "{board} {placement}: {actual} instead of {expected}"
            );
        }
    }
}

#[test]
fn legacy_board_locations_and_ignored_placements() {
    let plan = load_job(repository_file("samples/EAT001/EAT001.job.xml")).unwrap();
    assert_eq!((plan.board_count, plan.panel_count), (1, 0));
    let ignored = plan
        .placements
        .iter()
        .find(|row| row.placement_id == "C5")
        .unwrap();
    assert_eq!(ignored.board_id, "Brd1");
    assert!(!ignored.enabled);
    assert!(plan.pending().any(|row| row.placement_id == "C7"));
}
