//! Contrast-normalized suction bore focus measurement for captured camera frames.

use std::{
    f64::consts::{PI, TAU},
    path::Path,
};

use anyhow::{Context, Result};
use image::{ImageReader, RgbImage};
use serde::Serialize;

#[derive(Clone, Copy, Debug)]
pub struct BoreSearch {
    pub center_px: Option<[f64; 2]>,
    pub radius_px: f64,
    pub expected_diameter_px: Option<f64>,
}

impl Default for BoreSearch {
    fn default() -> Self {
        Self {
            center_px: None,
            radius_px: 60.0,
            expected_diameter_px: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoreStatus {
    Accepted,
    InvalidSearchCenter,
    EmptyDiameterRange,
    NoSupportedBoreCandidate,
    EdgeSamplingSpanTooSmall,
    EdgeWindowClipped,
    InsufficientContrastRays,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct BoreInspection {
    pub status: BoreStatus,
    pub measurement: Option<BoreMeasurement>,
    pub contrast_rays: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct BoreMeasurement {
    pub x_px: f64,
    pub y_px: f64,
    pub diameter_px: f64,
    pub sharpness: f64,
}

pub fn inspect_file(
    path: impl AsRef<Path>,
    tip_label: &str,
    search: BoreSearch,
) -> Result<BoreInspection> {
    let path = path.as_ref();
    let mut reader = ImageReader::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("identifying {}", path.display()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let frame = reader
        .decode()
        .with_context(|| format!("decoding {}", path.display()))?;
    Ok(inspect_bore(&frame.to_rgb8(), tip_label, search))
}

pub fn inspect_bore(frame: &RgbImage, tip_label: &str, search: BoreSearch) -> BoreInspection {
    let [x, y] = search.center_px.unwrap_or([
        f64::from(frame.width()) / 2.0,
        f64::from(frame.height()) / 2.0,
    ]);
    if !(0.0..f64::from(frame.width())).contains(&x)
        || !(0.0..f64::from(frame.height())).contains(&y)
        || !search.radius_px.is_finite()
        || search.radius_px < 0.0
    {
        return rejected(BoreStatus::InvalidSearchCenter, 0);
    }

    let tip = tip_label
        .trim()
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let (mut min, mut max) = match tip.as_str() {
        "N045" => (8, 35),
        "N08" => (20, 67),
        "N24" => (42, 178),
        _ => (42, 130),
    };
    if let Some(size) = search
        .expected_diameter_px
        .filter(|n| n.is_finite() && *n > 0.0)
    {
        min = min.max((size * 0.7).floor() as u32);
        max = max.min((size * 1.3).ceil() as u32);
    }
    if min > max {
        return rejected(BoreStatus::EmptyDiameterRange, 0);
    }

    let pad = (search.radius_px.ceil() as u32).saturating_add(max / 2 + 8);
    let left = (x as u32).saturating_sub(pad);
    let top = (y as u32).saturating_sub(pad);
    let right = (x as u32)
        .saturating_add(pad)
        .saturating_add(1)
        .min(frame.width());
    let bottom = (y as u32)
        .saturating_add(pad)
        .saturating_add(1)
        .min(frame.height());
    let pixels = Plane::crop(frame, left, top, right - left, bottom - top);
    let Some(ellipse) = locate_bore(
        &pixels,
        [x, y],
        search.radius_px,
        f64::from(min),
        f64::from(max),
    ) else {
        return rejected(BoreStatus::NoSupportedBoreCandidate, 0);
    };

    let span = 10.0_f64.min(ellipse.minor.min(ellipse.major) * 0.6);
    if span < 3.0 {
        return rejected(BoreStatus::EdgeSamplingSpanTooSmall, 0);
    }
    let radius = (ellipse.major.max(ellipse.minor) + span + 2.0).ceil() as i64;
    let left = ellipse.x.floor() as i64 - radius;
    let top = ellipse.y.floor() as i64 - radius;
    let size = 2 * radius + 1;
    if left < 0
        || top < 0
        || left + size > i64::from(frame.width())
        || top + size > i64::from(frame.height())
    {
        return rejected(BoreStatus::EdgeWindowClipped, 0);
    }
    let window = Plane::crop(frame, left as u32, top as u32, size as u32, size as u32);
    let mut scores = Vec::new();
    for index in 0..96 {
        let ray = ellipse.ray(index, 96);
        let wide = [span, span - 0.5, span - 1.0]
            .into_iter()
            .map(|distance| window.contrast(ray, 0.0, distance) / 3.0)
            .sum::<f64>();
        if wide < 15.0 {
            continue;
        }
        let edge_search = 4.0_f64.min(span - 2.0);
        let narrow = (0..=((4.0 * edge_search).floor() as u32))
            .map(|step| window.contrast(ray, -edge_search + f64::from(step) / 2.0, 1.0))
            .fold(0.0, f64::max);
        scores.push((narrow / wide).min(1.5));
    }
    if scores.len() < 65 {
        return rejected(BoreStatus::InsufficientContrastRays, scores.len());
    }
    scores.sort_unstable_by(f64::total_cmp);
    let mid = scores.len() / 2;
    let sharpness = (scores[(scores.len() - 1) / 2] + scores[mid]) / 2.0;
    BoreInspection {
        status: BoreStatus::Accepted,
        measurement: Some(BoreMeasurement {
            x_px: ellipse.x,
            y_px: ellipse.y,
            diameter_px: ellipse.major + ellipse.minor,
            sharpness,
        }),
        contrast_rays: scores.len(),
    }
}

fn rejected(status: BoreStatus, contrast_rays: usize) -> BoreInspection {
    BoreInspection {
        status,
        measurement: None,
        contrast_rays,
    }
}

fn locate_bore(
    pixels: &Plane,
    center: [f64; 2],
    search: f64,
    min: f64,
    max: f64,
) -> Option<Ellipse> {
    let mut highest = f64::NEG_INFINITY;
    let mut best = None;
    let mut queue = Vec::new();
    let mut dark = Vec::new();
    for threshold in (85..=205).step_by(15) {
        dark.clear();
        dark.extend(pixels.green.iter().map(|pixel| *pixel <= threshold));
        for seed in 0..dark.len() {
            if !dark[seed] {
                continue;
            }
            let region = pixels.component(&mut dark, &mut queue, seed);
            let area = queue.len() as f64;
            if region.clipped || area < PI * min * min / 8.0 || area > PI * max * max / 3.0 {
                continue;
            }
            let Some(ellipse) = region.ellipse(pixels, area) else {
                continue;
            };
            let distance = (ellipse.x - center[0]).hypot(ellipse.y - center[1]);
            let diameter = ellipse.major + ellipse.minor;
            if distance > search
                || !(min..=max).contains(&diameter)
                || ellipse.minor < ellipse.major * 0.78
                || (area - PI * ellipse.major * ellipse.minor).abs() > area * 0.22
            {
                continue;
            }

            let step = (ellipse.minor * 0.36).clamp(2.0, 5.0);
            let mut strength = 0.0;
            let mut supported = 0;
            for index in 0..32 {
                let ray = ellipse.ray(index, 32);
                if !pixels.contains(ray.x, ray.y, step) {
                    continue;
                }
                let delta = pixels.contrast(ray, 0.0, step);
                supported += usize::from(delta > 4.0);
                strength += delta.clamp(0.0, 42.0);
            }
            let score = strength / 32.0 - distance * 0.25 - diameter * 0.17;
            if supported >= 23 && score > highest {
                highest = score;
                best = Some(ellipse);
            }
        }
    }
    best
}

#[derive(Clone, Copy)]
struct Ellipse {
    x: f64,
    y: f64,
    major: f64,
    minor: f64,
    sin: f64,
    cos: f64,
}

#[derive(Clone, Copy)]
struct Ray {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
}

impl Ellipse {
    fn ray(self, index: usize, total: usize) -> Ray {
        let (v, u) = (index as f64 * TAU / total as f64).sin_cos();
        Ray {
            x: self.x + self.cos * self.major * u - self.sin * self.minor * v,
            y: self.y + self.sin * self.major * u + self.cos * self.minor * v,
            dx: self.cos * u - self.sin * v,
            dy: self.sin * u + self.cos * v,
        }
    }
}

struct Plane {
    left: f64,
    top: f64,
    width: usize,
    height: usize,
    green: Vec<u8>,
}

impl Plane {
    fn crop(frame: &RgbImage, left: u32, top: u32, width: u32, height: u32) -> Self {
        let green = (top..top + height)
            .flat_map(|y| (left..left + width).map(move |x| frame.get_pixel(x, y)[1]))
            .collect();
        Self {
            left: left.into(),
            top: top.into(),
            width: width as usize,
            height: height as usize,
            green,
        }
    }

    fn component(&self, dark: &mut [bool], queue: &mut Vec<usize>, seed: usize) -> Region {
        queue.clear();
        enqueue(seed, dark, queue);
        let mut region = Region::default();
        let mut index = 0;
        while let Some(&position) = queue.get(index) {
            index += 1;
            let x = position % self.width;
            let y = position / self.width;
            region.clipped |= x == 0 || y == 0 || x + 1 == self.width || y + 1 == self.height;
            if x > 0 {
                enqueue(position - 1, dark, queue);
            }
            if x + 1 < self.width {
                enqueue(position + 1, dark, queue);
            }
            if y > 0 {
                enqueue(position - self.width, dark, queue);
            }
            if y + 1 < self.height {
                enqueue(position + self.width, dark, queue);
            }
            let (x, y) = (x as f64, y as f64);
            region.x += x;
            region.y += y;
            region.xx += x * x;
            region.yy += y * y;
            region.xy += x * y;
        }
        region
    }

    fn contains(&self, x: f64, y: f64, margin: f64) -> bool {
        (margin..self.width as f64 - margin - 1.0).contains(&(x - self.left))
            && (margin..self.height as f64 - margin - 1.0).contains(&(y - self.top))
    }

    fn contrast(&self, ray: Ray, offset: f64, step: f64) -> f64 {
        let sample = |d| self.sample(ray.x + ray.dx * d, ray.y + ray.dy * d);
        sample(offset + step) - sample(offset - step)
    }

    fn sample(&self, x: f64, y: f64) -> f64 {
        let x = x - self.left;
        let y = y - self.top;
        let ix = x as usize;
        let iy = y as usize;
        let fx = x - ix as f64;
        let fy = y - iy as f64;
        let index = iy * self.width + ix;
        let value = |i| f64::from(self.green[i]);
        (1.0 - fy) * ((1.0 - fx) * value(index) + fx * value(index + 1))
            + fy * ((1.0 - fx) * value(index + self.width) + fx * value(index + self.width + 1))
    }
}

fn enqueue(position: usize, dark: &mut [bool], queue: &mut Vec<usize>) {
    if std::mem::take(&mut dark[position]) {
        queue.push(position);
    }
}

#[derive(Default)]
struct Region {
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
    clipped: bool,
}

impl Region {
    fn ellipse(&self, plane: &Plane, area: f64) -> Option<Ellipse> {
        let x = self.x / area;
        let y = self.y / area;
        let vx = self.xx / area - x * x;
        let vy = self.yy / area - y * y;
        let cross = self.xy / area - x * y;
        let spread = (vx - vy).hypot(2.0 * cross);
        let major = (2.0 * (vx + vy + spread)).sqrt();
        let minor = (2.0 * (vx + vy - spread)).sqrt();
        if !major.is_finite() || !minor.is_finite() {
            return None;
        }
        let (sin, cos) = (0.5 * (2.0 * cross).atan2(vx - vy)).sin_cos();
        Some(Ellipse {
            x: x + plane.left,
            y: y + plane.top,
            major,
            minor,
            sin,
            cos,
        })
    }
}
