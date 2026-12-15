//! Offline fiducial alignment in the nominal machine coordinate system.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Read,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::{geometry::Pose, job::JobPlan};

#[derive(Debug, Deserialize)]
pub struct FiducialMeasurement {
    pub holder_id: String,
    pub fiducial_id: String,
    pub x_mm: f64,
    pub y_mm: f64,
}

pub fn read_measurements(reader: impl Read) -> Result<Vec<FiducialMeasurement>> {
    // IDs come from XML attributes and may contain meaningful spaces. Only
    // trim headers and coordinates until the job's actual IDs are available.
    #[derive(Deserialize)]
    struct Row {
        holder_id: String,
        fiducial_id: String,
        x_mm: String,
        y_mm: String,
    }

    csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(reader)
        .deserialize::<Row>()
        .map(|row| {
            let row = row?;
            Ok(FiducialMeasurement {
                holder_id: row.holder_id,
                fiducial_id: row.fiducial_id,
                x_mm: row.x_mm.trim().parse().context("invalid x_mm")?,
                y_mm: row.y_mm.trim().parse().context("invalid y_mm")?,
            })
        })
        .collect::<Result<Vec<_>>>()
        .context("reading fiducial measurements")
}

#[derive(Clone, Debug)]
pub struct Alignment {
    corrections: BTreeMap<String, Correction>,
}

impl Alignment {
    /// Fit a similarity transform from two fiducials or an affine transform from
    /// three or more independently measured fiducials on each holder.
    pub fn fit(job: &JobPlan, measurements: &[FiducialMeasurement]) -> Result<Self> {
        ensure!(
            !measurements.is_empty(),
            "no fiducial measurements provided"
        );
        let nominal: HashMap<_, _> = job
            .fiducials
            .iter()
            .map(|mark| {
                (
                    (mark.holder_id.as_str(), mark.fiducial_id.as_str()),
                    [mark.pose.x_mm, mark.pose.y_mm],
                )
            })
            .collect();

        let mut measured_ids = HashSet::new();
        let mut by_holder: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for measured in measurements {
            let raw = (measured.holder_id.as_str(), measured.fiducial_id.as_str());
            // Prefer a literal match. Retain the previous tolerance for padded
            // values in hand-edited files, including duplicate detection.
            let id = if nominal.contains_key(&raw) {
                raw
            } else {
                (raw.0.trim(), raw.1.trim())
            };
            ensure!(
                measured_ids.insert(id),
                "duplicate measurement {} on {}",
                id.1,
                id.0
            );
            let expected = nominal
                .get(&id)
                .with_context(|| format!("unknown or inactive fiducial {} on {}", id.1, id.0))?;
            let position = [measured.x_mm, measured.y_mm];
            ensure!(
                position.iter().all(|coordinate| coordinate.is_finite()),
                "non-finite measurement {} on {}",
                id.1,
                id.0
            );
            by_holder
                .entry(id.0)
                .or_default()
                .push((*expected, position));
        }
        let corrections = by_holder
            .into_iter()
            .map(|(holder, points)| {
                let correction =
                    Correction::fit(&points).with_context(|| format!("aligning {holder}"))?;
                Ok((holder.to_owned(), correction))
            })
            .collect::<Result<_>>()?;
        Ok(Self { corrections })
    }

    pub fn residuals(&self) -> impl Iterator<Item = (&str, f64)> {
        self.corrections
            .iter()
            .map(|(holder, correction)| (holder.as_str(), correction.rms_mm))
    }

    /// Apply the nearest measured ancestor's correction. A board measurement
    /// takes precedence over measurements of the panel that contains it.
    pub fn apply(&self, mut job: JobPlan) -> Result<JobPlan> {
        for board in &mut job.boards {
            if let Some(correction) = self.for_holder(&board.id) {
                for corner in &mut board.corners_mm {
                    *corner = correction.point(*corner)?;
                }
            }
        }
        for row in &mut job.placements {
            if let Some(correction) = self.for_holder(&row.board_id) {
                correction.pose(&mut row.pose, &mut row.frame_rotation_deg)?;
            }
        }
        for mark in &mut job.fiducials {
            if let Some(correction) = self.for_holder(&mark.holder_id) {
                correction.pose(&mut mark.pose, &mut mark.frame_rotation_deg)?;
            }
        }
        Ok(job)
    }

    fn for_holder(&self, mut holder: &str) -> Option<&Correction> {
        loop {
            if let Some(correction) = self.corrections.get(holder) {
                return Some(correction);
            }
            match holder.rsplit_once(crate::job::ID_SEPARATOR) {
                Some((parent, _)) => holder = parent,
                None if !holder.is_empty() => holder = "",
                None => return None,
            }
        }
    }
}

type Point = [f64; 2];

#[derive(Clone, Debug)]
struct Correction {
    linear: [Point; 2],
    nominal_center: Point,
    measured_center: Point,
    rms_mm: f64,
}

impl Correction {
    fn fit(points: &[(Point, Point)]) -> Result<Self> {
        ensure!(
            points.len() >= 2,
            "at least two fiducial measurements are required"
        );
        let n = points.len() as f64;
        let mut nominal_center = [0.0; 2];
        let mut measured_center = [0.0; 2];
        for (nominal, measured) in points {
            for axis in 0..2 {
                nominal_center[axis] += nominal[axis] / n;
                measured_center[axis] += measured[axis] / n;
            }
        }
        let nominal_scale = points
            .iter()
            .map(|(p, _)| (p[0] - nominal_center[0]).hypot(p[1] - nominal_center[1]))
            .fold(0.0, f64::max);
        ensure!(
            nominal_scale.is_finite() && nominal_scale > 0.0,
            "nominal fiducials coincide"
        );
        let normalized = points.iter().map(|(p, q)| {
            (
                [
                    (p[0] - nominal_center[0]) / nominal_scale,
                    (p[1] - nominal_center[1]) / nominal_scale,
                ],
                [
                    (q[0] - measured_center[0]) / nominal_scale,
                    (q[1] - measured_center[1]) / nominal_scale,
                ],
            )
        });

        let linear = if points.len() == 2 {
            let (mut length_squared, mut dot, mut cross) = (0.0, 0.0, 0.0);
            for ([x, y], [u, v]) in normalized {
                length_squared += x * x + y * y;
                dot += x * u + y * v;
                cross += x * v - y * u;
            }
            let a = dot / length_squared;
            let b = cross / length_squared;
            [[a, -b], [b, a]]
        } else {
            let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
            let (mut ux, mut uy, mut vx, mut vy) = (0.0, 0.0, 0.0, 0.0);
            for ([x, y], [u, v]) in normalized {
                xx += x * x;
                xy += x * y;
                yy += y * y;
                ux += u * x;
                uy += u * y;
                vx += v * x;
                vy += v * y;
            }
            let determinant = xx * yy - xy * xy;
            ensure!(
                determinant > (xx + yy).powi(2) * 1e-12,
                "nominal fiducials are collinear or too close to collinear"
            );
            [
                [
                    (ux * yy - uy * xy) / determinant,
                    (uy * xx - ux * xy) / determinant,
                ],
                [
                    (vx * yy - vy * xy) / determinant,
                    (vy * xx - vx * xy) / determinant,
                ],
            ]
        };

        let determinant = linear[0][0] * linear[1][1] - linear[0][1] * linear[1][0];
        let magnitude = linear
            .iter()
            .flatten()
            .map(|value| value * value)
            .sum::<f64>();
        ensure!(
            determinant.is_finite() && determinant > magnitude * 1e-12,
            "fiducial measurements produce a degenerate or mirrored transform"
        );
        let mut correction = Self {
            linear,
            nominal_center,
            measured_center,
            rms_mm: 0.0,
        };
        let mut sum = 0.0_f64;
        for (nominal, measured) in points {
            let [x, y] = correction.point(*nominal)?;
            sum = sum.hypot((x - measured[0]).hypot(y - measured[1]) / n.sqrt());
        }
        correction.rms_mm = sum;
        Ok(correction)
    }

    fn vector(&self, [x, y]: Point) -> Point {
        self.linear.map(|[a, b]| a * x + b * y)
    }

    fn point(&self, [x, y]: Point) -> Result<Point> {
        let [dx, dy] = self.vector([x - self.nominal_center[0], y - self.nominal_center[1]]);
        let point = [dx + self.measured_center[0], dy + self.measured_center[1]];
        ensure!(
            point.iter().all(|coordinate| coordinate.is_finite()),
            "non-finite aligned coordinates"
        );
        Ok(point)
    }

    fn pose(&self, pose: &mut Pose, frame_rotation_deg: &mut f64) -> Result<()> {
        [pose.x_mm, pose.y_mm] = self.point([pose.x_mm, pose.y_mm])?;
        // Transform the holder axis, then add the original component angle.
        let (sin, cos) = frame_rotation_deg.to_radians().sin_cos();
        let [x, y] = self.vector([cos, sin]);
        let rotation = y.atan2(x).to_degrees();
        pose.rotation_deg = (pose.rotation_deg - *frame_rotation_deg) + rotation;
        *frame_rotation_deg = rotation;
        Ok(())
    }
}
