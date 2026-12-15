//! Convert a marked pixel in a prepared, downward-looking frame to a job measurement.

use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::CameraFrame;
use crate::{
    alignment::{Alignment, FiducialMeasurement},
    job::{FiducialTarget, JobPlan},
};

/// `camera_xy_mm` is the actual machine position of the image center at
/// exposure. A nominal fiducial location is not a camera position.
pub fn measure(
    mark: &FiducialTarget,
    frame: CameraFrame,
    camera_xy_mm: [f64; 2],
    center_px: [f64; 2],
) -> Result<FiducialMeasurement> {
    let frame = CameraFrame::new(frame.image_size_px, frame.scale_mm_per_px)?;
    ensure!(
        center_px
            .into_iter()
            .zip(frame.image_size_px)
            .all(|(p, n)| (0.0..f64::from(n)).contains(&p)),
        "fiducial center is outside the image"
    );
    let [dx, dy] = frame.pixel_offset_mm(center_px);
    let x_mm = camera_xy_mm[0] + dx;
    let y_mm = camera_xy_mm[1] + dy;
    ensure!(
        x_mm.is_finite() && y_mm.is_finite(),
        "invalid fiducial machine coordinates"
    );
    Ok(FiducialMeasurement {
        holder_id: mark.holder_id.clone(),
        fiducial_id: mark.fiducial_id.clone(),
        x_mm,
        y_mm,
    })
}

/// Verify the measurements against this job before creating a new CSV.
/// No nominal coordinates are filled in for unmeasured fiducials.
pub fn export_csv(job: &JobPlan, measurements: &[FiducialMeasurement], path: &Path) -> Result<()> {
    Alignment::fit(job, measurements)?;
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv")),
        "choose a CSV filename"
    );
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    {
        let mut writer = csv::Writer::from_writer(&mut temp);
        writer.write_record(["holder_id", "fiducial_id", "x_mm", "y_mm"])?;
        for row in measurements {
            writer.serialize((&row.holder_id, &row.fiducial_id, row.x_mm, row.y_mm))?;
        }
        writer.flush()?;
    }
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(())
}
