use std::path::Path;

use openpnp::{
    alignment::{Alignment, FiducialMeasurement},
    job::{JobPlan, load_job},
};

fn sample() -> JobPlan {
    load_job(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/EAT001/EAT001.job.xml")).unwrap()
}

fn measurements(
    job: &JobPlan,
    transform: impl Fn(f64, f64) -> [f64; 2],
) -> Vec<FiducialMeasurement> {
    job.fiducials
        .iter()
        .map(|mark| {
            let [x_mm, y_mm] = transform(mark.pose.x_mm, mark.pose.y_mm);
            FiducialMeasurement {
                holder_id: mark.holder_id.clone(),
                fiducial_id: mark.fiducial_id.clone(),
                x_mm,
                y_mm,
            }
        })
        .collect()
}

#[test]
fn fits_a_similarity_from_two_fiducials() {
    let job = sample();
    let target = job.placements[0].pose;
    let measured = measurements(&job, |x, y| [130.0 - 1.02 * y, -20.0 + 1.02 * x]);
    let alignment = Alignment::fit(&job, &measured[..2]).unwrap();
    let aligned = alignment.apply(job).unwrap().placements[0].pose;

    assert!((aligned.x_mm - (130.0 - 1.02 * target.y_mm)).abs() < 1e-8);
    assert!((aligned.y_mm - (-20.0 + 1.02 * target.x_mm)).abs() < 1e-8);
    assert!((aligned.rotation_deg - target.rotation_deg - 90.0).abs() < 1e-8);
    assert_eq!(aligned.z_mm, target.z_mm);
}

#[test]
fn fits_affine_shear_and_rejects_mirrored_measurements() {
    let job = sample();
    let target = job.placements[0].pose;
    let measured = measurements(&job, |x, y| [4.0 + 1.02 * x + 0.1 * y, y - 10.0]);
    let alignment = Alignment::fit(&job, &measured).unwrap();
    assert!(alignment.residuals().all(|(_, rms)| rms < 1e-8));

    let mirrored = measurements(&job, |x, y| [-x, y]);
    let error = Alignment::fit(&job, &mirrored).unwrap_err();
    assert!(format!("{error:#}").contains("mirrored"));

    let aligned = alignment.apply(job).unwrap().placements[0].pose;
    assert!((aligned.x_mm - (4.0 + 1.02 * target.x_mm + 0.1 * target.y_mm)).abs() < 1e-8);
    assert!((aligned.y_mm - (target.y_mm - 10.0)).abs() < 1e-8);
}
