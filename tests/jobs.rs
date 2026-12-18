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

#[test]
fn legacy_bottom_array_preserves_mirrored_order_and_placement_status() {
    let plan = load_job(repository_file("tests/fixtures/legacy-array.job.xml")).unwrap();
    assert_eq!((plan.board_count, plan.panel_count), (2, 1));
    assert_eq!(plan.pending().count(), 11);
    let mut r13 = plan
        .placements
        .iter()
        .filter(|row| row.placement_id == "R13");
    let left = r13.next().unwrap();
    let right = r13.next().unwrap();
    assert_eq!(left.board_id, "Pnl1⇒Brd[1,1]");
    assert!(!left.enabled && !left.already_placed);
    assert!((left.pose.x_mm - 77.027819).abs() < 1e-6);
    assert_eq!(right.board_id, "Pnl1⇒Brd[1,2]");
    assert!(right.enabled && right.already_placed);
    assert!((right.pose.x_mm - 38.390786).abs() < 1e-6);
}

#[test]
fn derives_panel_fiducials_from_descendants_on_the_active_face() {
    let path = repository_file("samples/pnp-test/pnp-test-panelized.job.xml");
    let plan = load_job(path).unwrap();
    let pseudo = plan
        .fiducials
        .iter()
        .filter(|mark| mark.holder_id == "Pnl2")
        .collect::<Vec<_>>();
    assert_eq!(pseudo.len(), 4);
    let mark = pseudo
        .iter()
        .find(|mark| mark.fiducial_id == "Brd3⇒FID2")
        .unwrap();
    assert_eq!(mark.side, Side::Bottom);
    assert!((mark.pose.x_mm - 223.050884).abs() < 1e-6);
    assert!((mark.pose.y_mm - 149.902692).abs() < 1e-6);
    assert!((mark.pose.rotation_deg - 66.086816).abs() < 1e-6);
}

#[test]
fn aligns_an_existing_job_from_cli_camera_fiducial_measurements() {
    use openpnp::alignment::{Alignment, read_measurements};

    let job_path = repository_file("samples/EAT001/EAT001.job.xml");
    let job = load_job(&job_path).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let machine = dir.path().join("machine.xml");
    std::fs::write(
        &machine,
        r#"<openpnp-machine><machine><cameras><camera id="TOP" looking="Down">
        <units-per-pixel units="Millimeters" x="0.05" y="0.05"/>
        </camera></cameras></machine></openpnp-machine>"#,
    )
    .unwrap();
    let image = dir.path().join("fiducial.png");
    image::RgbImage::from_fn(100, 100, |x, y| {
        let inside = (i64::from(x) - 56).pow(2) + (i64::from(y) - 47).pow(2) <= 100;
        image::Rgb([if inside { 215 } else { 42 }; 3])
    })
    .save(&image)
    .unwrap();

    let mut measurements = Vec::new();
    for fiducial in ["FID1", "FID2"] {
        let mark = job
            .fiducials
            .iter()
            .find(|mark| mark.holder_id == "Brd1" && mark.fiducial_id == fiducial)
            .unwrap();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_openpnp"))
            .arg("measure-fiducial")
            .arg(&job_path)
            .arg(&image)
            .arg("--machine")
            .arg(&machine)
            .args([
                "--camera",
                "TOP",
                "--holder",
                "Brd1",
                "--fiducial",
                fiducial,
                "--diameter-mm",
                "1",
                "--search-radius-mm",
                "1.5",
                "--camera-x-mm",
                &mark.pose.x_mm.to_string(),
                "--camera-y-mm",
                &mark.pose.y_mm.to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        measurements.extend(read_measurements(output.stdout.as_slice()).unwrap());
    }
    let aligned = Alignment::fit(&job, &measurements)
        .unwrap()
        .apply(job.clone())
        .unwrap();
    let before = job
        .pending()
        .find(|placement| placement.board_id == "Brd1")
        .unwrap();
    let after = aligned
        .pending()
        .find(|placement| placement.board_id == "Brd1")
        .unwrap();
    assert!((after.pose.x_mm - before.pose.x_mm - 0.3).abs() < 1e-8);
    assert!((after.pose.y_mm - before.pose.y_mm - 0.15).abs() < 1e-8);
}
