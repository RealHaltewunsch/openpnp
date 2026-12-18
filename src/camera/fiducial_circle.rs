//! Find an isolated circular fiducial pad in a calibrated, prepared frame.

use anyhow::{Result, ensure};
use image::RgbImage;

use super::CameraFrame;

/// Detect a single solid circular pad with sufficient contrast against its surround.
/// The expected pixel selects the search window, and the calibrated diameter distinguishes
/// target-size pads from nearby features. Clipped, low-contrast, and ambiguous inputs fail.
pub fn detect(
    image: &RgbImage,
    frame: CameraFrame,
    expected_px: [f64; 2],
    diameter_mm: f64,
    search_radius_mm: f64,
) -> Result<[f64; 2]> {
    let frame = CameraFrame::new(frame.image_size_px, frame.scale_mm_per_px)?;
    ensure!(
        frame.image_size_px == [image.width(), image.height()]
            && diameter_mm.is_finite()
            && diameter_mm > 0.0
            && search_radius_mm.is_finite()
            && search_radius_mm > diameter_mm / 2.0,
        "invalid fiducial image or search dimensions"
    );
    let [sx, sy] = frame.scale_mm_per_px;
    ensure!(
        diameter_mm / sx.max(sy) >= 6.0,
        "fiducial diameter must span at least six pixels"
    );
    let bounds = |center: f64, scale: f64, limit: u32| -> Result<(u32, u32)> {
        ensure!(
            (0.0..f64::from(limit)).contains(&center),
            "expected fiducial falls outside image"
        );
        let extent = (search_radius_mm + diameter_mm / 2.0) / scale;
        Ok((
            (center - extent).floor().max(0.0) as u32,
            (center + extent + 1.0).ceil().min(f64::from(limit)) as u32,
        ))
    };
    let (left, right) = bounds(expected_px[0], sx, image.width())?;
    let (top, bottom) = bounds(expected_px[1], sy, image.height())?;
    let width = (right - left) as usize;
    let height = (bottom - top) as usize;
    ensure!(
        width.saturating_mul(height) <= 4_000_000,
        "fiducial search window is too large"
    );
    let gray: Vec<_> = (top..bottom)
        .flat_map(|y| {
            (left..right).map(move |x| {
                let [r, g, b] = image.get_pixel(x, y).0.map(u32::from);
                (77 * r + 150 * g + 29 * b) / 256
            })
        })
        .collect();
    let mut histogram = [0_u32; 256];
    for &pixel in &gray {
        histogram[pixel as usize] += 1;
    }
    let low = histogram.iter().position(|&n| n != 0).unwrap();
    let high = histogram.iter().rposition(|&n| n != 0).unwrap();
    ensure!(
        high - low >= 24,
        "no circular fiducial found in search window"
    );
    let threshold = otsu(&histogram, gray.len());
    let mut visited = vec![false; gray.len()];
    let mut candidates = Vec::new();
    for seed in 0..gray.len() {
        if visited[seed] {
            continue;
        }
        let bright = gray[seed] > threshold;
        let mut stack = vec![seed];
        visited[seed] = true;
        let (mut count, mut sum_x, mut sum_y) = (0_u32, 0_usize, 0_usize);
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (width, 0, height, 0);
        let mut perimeter = 0_u32;
        while let Some(index) = stack.pop() {
            let (x, y) = (index % width, index / width);
            count += 1;
            sum_x += x;
            sum_y += y;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
                if nx >= width || ny >= height || (gray[ny * width + nx] > threshold) != bright {
                    perimeter += 1;
                } else {
                    let neighbor = ny * width + nx;
                    if !visited[neighbor] {
                        visited[neighbor] = true;
                        stack.push(neighbor);
                    }
                }
            }
        }
        let w = (max_x - min_x + 1) as f64 * sx;
        let h = (max_y - min_y + 1) as f64 * sy;
        let area = f64::from(count) * sx * sy;
        let fill = area / (w * h);
        let center = [
            sum_x as f64 / f64::from(count) + f64::from(left),
            sum_y as f64 / f64::from(count) + f64::from(top),
        ];
        let distance = ((center[0] - expected_px[0]) * sx).hypot((center[1] - expected_px[1]) * sy);
        if min_x > 0
            && min_y > 0
            && max_x + 1 < width
            && max_y + 1 < height
            && (0.75..=1.25).contains(&(w / diameter_mm))
            && (0.75..=1.25).contains(&(h / diameter_mm))
            && (0.85..=1.18).contains(&(w / h))
            && (0.64..=0.89).contains(&fill)
            && f64::from(perimeter) <= 2.4 * (w / sx + h / sy)
            && distance <= search_radius_mm
        {
            candidates.push(center);
        }
    }
    ensure!(
        !candidates.is_empty(),
        "no circular fiducial found in search window"
    );
    ensure!(
        candidates.len() == 1,
        "ambiguous circular fiducials in search window"
    );
    Ok(candidates[0])
}

fn otsu(histogram: &[u32; 256], pixels: usize) -> u32 {
    let total: f64 = histogram
        .iter()
        .enumerate()
        .map(|(i, n)| i as f64 * f64::from(*n))
        .sum();
    let (mut left_count, mut left_sum, mut best, mut threshold) = (0.0, 0.0, 0.0, 0);
    for (i, &n) in histogram.iter().enumerate() {
        left_count += f64::from(n);
        left_sum += i as f64 * f64::from(n);
        let right_count = pixels as f64 - left_count;
        if left_count == 0.0 || right_count == 0.0 {
            continue;
        }
        let difference = left_sum / left_count - (total - left_sum) / right_count;
        let variance = left_count * right_count * difference * difference;
        if variance > best {
            best = variance;
            threshold = i as u32;
        }
    }
    threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn finds_one_circular_pad_in_either_polarity_and_rejects_ambiguous_or_missing_pad() {
        let frame = CameraFrame::new([96, 80], [0.05, 0.05]).unwrap();
        for (centers, expected) in [
            (vec![(52.0, 37.0)], Some([52.0, 37.0])),
            (vec![(37.0, 40.0), (63.0, 40.0)], None),
            (vec![], None),
        ] {
            for invert in [false, true] {
                let image = RgbImage::from_fn(96, 80, |x, y| {
                    let pad = centers
                        .iter()
                        .any(|&(cx, cy)| (f64::from(x) - cx).hypot(f64::from(y) - cy) <= 8.0);
                    Rgb([if pad != invert { 220 } else { 40 }; 3])
                });
                let result = detect(&image, frame, [48.0, 40.0], 0.8, 1.3);
                if let Some(expected) = expected {
                    assert_eq!(result.unwrap(), expected);
                } else {
                    let error = result.unwrap_err().to_string();
                    assert!(
                        error.contains(if centers.is_empty() {
                            "no circular"
                        } else {
                            "ambiguous"
                        }),
                        "{error}"
                    );
                }
            }
        }
    }
}
