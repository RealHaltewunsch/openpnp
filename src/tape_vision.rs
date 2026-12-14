//! Sprocket row detection in a calibrated feeder camera frame.

use std::{collections::BTreeMap, f64::consts::PI, path::Path};

use anyhow::{Result, ensure};
use image::{
    GrayImage, RgbImage,
    imageops::{FilterType, blur, resize},
};
use serde::Serialize;

use crate::image_tools::{Component, load_rgb};

const MAX_PIXELS_PER_MM: f64 = 16.0;
const GRID_TOLERANCE_MM: f64 = 0.28;
const MIN_HOLES: usize = 3;

type Point = [f64; 2];

#[derive(Clone, Copy, Debug)]
pub struct TapeSearch {
    pub mm_per_pixel: [f64; 2],
    pub diameter_mm: f64,
    pub pitch_mm: f64,
    pub expected_px: Option<[f64; 2]>,
    pub lateral_distance_mm: f64,
    pub lateral_tolerance_mm: f64,
    pub allow_center_on_row: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SprocketRow {
    /// Metric coordinates relative to the upper left of the original frame.
    pub first_mm: [f64; 2],
    pub step_mm: [f64; 2],
    pub last_index: i32,
    pub holes_mm: Vec<[f64; 2]>,
}

impl SprocketRow {
    pub fn pitch_mm(&self) -> f64 {
        self.step_mm[0].hypot(self.step_mm[1])
    }
}

pub fn detect_file(path: impl AsRef<Path>, options: TapeSearch) -> Result<Option<SprocketRow>> {
    detect_row(&load_rgb(path.as_ref())?, options)
}

pub fn detect_row(image: &RgbImage, options: TapeSearch) -> Result<Option<SprocketRow>> {
    let [sx, sy] = options.mm_per_pixel;
    ensure!(
        [sx, sy, options.diameter_mm, options.pitch_mm]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0),
        "tape geometry and camera units per pixel must be finite and positive"
    );
    ensure!(
        [options.lateral_distance_mm, options.lateral_tolerance_mm]
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0),
        "lateral distance and tolerance must be finite and nonnegative"
    );
    let [x, y] = options.expected_px.unwrap_or([
        f64::from(image.width()) / 2.0,
        f64::from(image.height()) / 2.0,
    ]);
    ensure!(
        (0.0..f64::from(image.width())).contains(&x)
            && (0.0..f64::from(image.height())).contains(&y),
        "expected tape position lies outside the image"
    );

    let width_mm = f64::from(image.width()) * sx;
    let height_mm = f64::from(image.height()) * sy;
    let scale = MAX_PIXELS_PER_MM.min(2000.0 / width_mm.max(height_mm));
    let diameter_px = options.diameter_mm * scale;
    ensure!(
        diameter_px.is_finite() && diameter_px >= 8.0,
        "sprocket holes are too small at the current image scale"
    );
    let width = (width_mm * scale).round() as u32;
    let height = (height_mm * scale).round() as u32;
    ensure!(
        width > 0 && height > 0,
        "metric tape image has an empty dimension"
    );

    let stages = CandidateMasks {
        width,
        height,
        diameter_px,
        scale,
    };
    let candidates = stages.detect(image);
    let expected_mm = [x * sx, y * sy];
    Ok(fit_row(&candidates, expected_mm, options))
}

#[derive(Clone, Copy)]
struct Candidate {
    point: Point,
    quality: f64,
}

struct CandidateMasks {
    width: u32,
    height: u32,
    diameter_px: f64,
    scale: f64,
}

impl CandidateMasks {
    fn detect(&self, image: &RgbImage) -> Vec<Candidate> {
        let grayscale = GrayImage::from_fn(image.width(), image.height(), |x, y| {
            let [r, g, b] = image.get_pixel(x, y).0;
            image::Luma([
                ((u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 + 500) / 1000) as u8,
            ])
        });
        let metric = resize(&grayscale, self.width, self.height, FilterType::Triangle);
        let smoothed = blur(&metric, (self.diameter_px * 0.08) as f32);
        let background = blur(&metric, (self.diameter_px * 0.55) as f32);
        let contrast = smoothed
            .iter()
            .zip(background.iter())
            .map(|(a, b)| i16::from(*a) - i16::from(*b))
            .collect::<Vec<_>>();

        let mut candidates = Vec::new();
        let mut mask = Vec::new();
        let mut queue = Vec::new();
        let mut collect = |iterator: &mut dyn Iterator<Item = bool>| {
            mask.clear();
            mask.extend(iterator);
            self.collect(&mut mask, &mut queue, &mut candidates);
        };
        for threshold in [4, 8, 15, 26] {
            collect(&mut contrast.iter().map(|&value| value < -threshold));
            collect(&mut contrast.iter().map(|&value| value > threshold));
        }
        for threshold in [32, 35, 38, 43, 50, 64, 96, 128, 160, 192, 224] {
            collect(&mut smoothed.iter().map(|&value| value < threshold));
            if threshold >= 96 {
                collect(&mut smoothed.iter().map(|&value| value > threshold));
            }
        }
        let green = GrayImage::from_fn(image.width(), image.height(), |x, y| {
            image::Luma([image.get_pixel(x, y)[1]])
        });
        let green = resize(&green, self.width, self.height, FilterType::Triangle);
        let green = blur(&green, (self.diameter_px * 0.08) as f32);
        for threshold in [27, 32, 35, 38, 43] {
            collect(&mut green.iter().map(|&value| value < threshold));
        }

        candidates.sort_by(|a, b| b.quality.total_cmp(&a.quality));
        let mut unique: Vec<Candidate> = Vec::new();
        for candidate in candidates {
            if unique
                .iter()
                .all(|previous| distance(previous.point, candidate.point) >= 0.45)
            {
                unique.push(candidate);
            }
        }
        unique
    }

    fn collect(&self, mask: &mut [bool], queue: &mut Vec<usize>, candidates: &mut Vec<Candidate>) {
        for seed in 0..mask.len() {
            if !mask[seed] {
                continue;
            }
            let component =
                Component::from_mask(mask, queue, self.width as usize, self.height as usize, seed);
            let width = component.width as f64 / self.diameter_px;
            let height = component.height as f64 / self.diameter_px;
            let fill = component.count as f64 / (component.width * component.height) as f64;
            if component.clipped
                || !(0.53..=1.28).contains(&width)
                || !(0.53..=1.28).contains(&height)
                || (width - height).abs() > 0.46
                || !(0.47..=0.89).contains(&fill)
            {
                continue;
            }
            let point = component
                .centroid()
                .map(|coordinate| coordinate / self.scale);
            let quality =
                1.0 - (width - 1.0).abs() - (height - 1.0).abs() - (fill - PI / 4.0).abs();
            candidates.push(Candidate { point, quality });
        }
    }
}

fn fit_row(candidates: &[Candidate], expected: Point, options: TapeSearch) -> Option<SprocketRow> {
    let pitch = options.pitch_mm;
    let mut best = None;
    let mut highest = f64::NEG_INFINITY;
    for (index, a) in candidates.iter().enumerate() {
        for b in &candidates[index + 1..] {
            let distance = distance(a.point, b.point);
            let intervals = (distance / pitch).round();
            if !(1.0..=4.0).contains(&intervals)
                || (distance - intervals * pitch).abs() > GRID_TOLERANCE_MM
            {
                continue;
            }
            let d = [
                (b.point[0] - a.point[0]) / distance,
                (b.point[1] - a.point[1]) / distance,
            ];
            let line = Line {
                origin: a.point,
                direction: d,
            };
            let (along, lateral) = line.project(expected);
            let mut lateral_error = (lateral - options.lateral_distance_mm).abs();
            if options.allow_center_on_row {
                lateral_error = lateral_error.min(lateral);
            }
            if lateral_error > options.lateral_tolerance_mm {
                continue;
            }
            let target = (along / pitch).round() as i32;
            let Some((score, row)) = fit_line(
                candidates,
                line,
                pitch,
                target,
                lateral_error,
                options.allow_center_on_row,
            ) else {
                continue;
            };
            if score > highest {
                highest = score;
                best = Some(row);
            }
        }
    }
    best
}

#[derive(Clone, Copy)]
struct Line {
    origin: Point,
    direction: Point,
}

impl Line {
    fn project(self, point: Point) -> (f64, f64) {
        let x = point[0] - self.origin[0];
        let y = point[1] - self.origin[1];
        let [dx, dy] = self.direction;
        (x * dx + y * dy, (x * dy - y * dx).abs())
    }
}

fn fit_line(
    candidates: &[Candidate],
    line: Line,
    pitch: f64,
    target: i32,
    lateral_error: f64,
    tape_start: bool,
) -> Option<(f64, SprocketRow)> {
    let mut inliers = BTreeMap::new();
    let mut quality = 0.0;
    for candidate in candidates {
        let (along, lateral) = line.project(candidate.point);
        let index = (along / pitch).round() as i32;
        if lateral <= GRID_TOLERANCE_MM
            && (along - f64::from(index) * pitch).abs() <= GRID_TOLERANCE_MM
        {
            if let std::collections::btree_map::Entry::Vacant(slot) = inliers.entry(index) {
                slot.insert(candidate.point);
                quality += candidate.quality;
            }
        }
    }
    if inliers.len() < MIN_HOLES {
        return None;
    }
    let nearest = *inliers.keys().min_by_key(|index| index.abs_diff(target))?;
    let deviation = nearest.abs_diff(target);
    if deviation > 1 {
        return None;
    }

    let mut run = BTreeMap::new();
    for indexes in [
        inliers
            .range(nearest..)
            .map(|(&i, &p)| (i, p))
            .collect::<Vec<_>>(),
        inliers
            .range(..=nearest)
            .rev()
            .map(|(&i, &p)| (i, p))
            .collect::<Vec<_>>(),
    ] {
        let mut previous = nearest;
        for (index, position) in indexes {
            if index.abs_diff(previous) > 2 {
                break;
            }
            run.insert(index, position);
            previous = index;
        }
    }
    if run.len() < MIN_HOLES {
        return None;
    }
    if tape_start
        && run
            .keys()
            .filter(|key| {
                key.checked_add(1)
                    .is_some_and(|next| run.contains_key(&next))
            })
            .count()
            < 2
    {
        return None;
    }
    let score = run.len() as f64 - lateral_error * 2.0 - f64::from(deviation)
        + quality / inliers.len() as f64;
    Some((score, regress(run)))
}

fn regress(run: BTreeMap<i32, Point>) -> SprocketRow {
    let count = run.len() as f64;
    let mean_idx = run.keys().map(|idx| f64::from(*idx)).sum::<f64>() / count;
    let mut mean = [0.0; 2];
    let mut slope = [0.0; 2];
    let mut variance = 0.0;
    for (&index, point) in &run {
        let centered = f64::from(index) - mean_idx;
        variance += centered * centered;
        for axis in 0..2 {
            mean[axis] += point[axis] / count;
            slope[axis] += centered * point[axis];
        }
    }
    let first = *run.first_key_value().unwrap().0;
    let last = *run.last_key_value().unwrap().0;
    let step = slope.map(|axis| axis / variance);
    let first_mm = [
        mean[0] + (f64::from(first) - mean_idx) * step[0],
        mean[1] + (f64::from(first) - mean_idx) * step[1],
    ];
    SprocketRow {
        first_mm,
        step_mm: step,
        last_index: last.saturating_sub(first),
        holes_mm: run.into_values().collect(),
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
