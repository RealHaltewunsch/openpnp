//! Pure-Rust image filters ported from OpenCV operations used by the vision
//! pipeline (`Imgproc.Canny` and `Imgproc.createCLAHE`).

use image::{Rgb, RgbImage};

fn luminance([r, g, b]: [u8; 3]) -> u8 {
    (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b))
        .round()
        .clamp(0.0, 255.0) as u8
}

fn border_index(value: i64, limit: usize) -> usize {
    if limit == 0 {
        0
    } else {
        value.clamp(0, limit as i64 - 1) as usize
    }
}

/// Canny edge detection matching `Imgproc.Canny(mat, mat, threshold1, threshold2)`.
///
/// The image is converted to single-channel luminance, smoothed with the 3x3
/// Sobel operator (replicate border), thinned with non-maximum suppression and
/// linked with 8-connected hysteresis. Edges are white, other pixels black.
pub fn canny(image: &RgbImage, threshold1: f64, threshold2: f64) -> RgbImage {
    let (width, height) = image.dimensions();
    let mut output = RgbImage::new(width, height);
    if width == 0 || height == 0 {
        return output;
    }
    let (w, h) = (width as usize, height as usize);
    let mut low = if threshold1.is_finite() {
        threshold1.max(0.0)
    } else {
        0.0
    };
    let mut high = if threshold2.is_finite() {
        threshold2.max(0.0)
    } else {
        0.0
    };
    if high < low {
        std::mem::swap(&mut low, &mut high);
    }

    let gray: Vec<f64> = image
        .pixels()
        .map(|pixel| f64::from(luminance(pixel.0)))
        .collect();
    let sample = |x: i64, y: i64| -> f64 {
        let sx = border_index(x, w);
        let sy = border_index(y, h);
        gray[sy * w + sx]
    };

    let mut gx = vec![0.0_f64; w * h];
    let mut gy = vec![0.0_f64; w * h];
    let mut magnitude = vec![0.0_f64; w * h];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            let gx_value = -sample(xi - 1, yi - 1) + sample(xi + 1, yi - 1)
                - 2.0 * sample(xi - 1, yi)
                + 2.0 * sample(xi + 1, yi)
                - sample(xi - 1, yi + 1)
                + sample(xi + 1, yi + 1);
            let gy_value =
                -sample(xi - 1, yi - 1) - 2.0 * sample(xi, yi - 1) - sample(xi + 1, yi - 1)
                    + sample(xi - 1, yi + 1)
                    + 2.0 * sample(xi, yi + 1)
                    + sample(xi + 1, yi + 1);
            let index = y * w + x;
            gx[index] = gx_value;
            gy[index] = gy_value;
            // OpenCV's default Canny uses the L1 gradient norm.
            magnitude[index] = gx_value.abs() + gy_value.abs();
        }
    }

    // Non-maximum suppression along the quantized gradient direction.
    let mut suppressed = vec![0.0_f64; w * h];
    for y in 0..h {
        for x in 0..w {
            let index = y * w + x;
            let value = magnitude[index];
            if value <= 0.0 {
                continue;
            }
            let (dx, dy) = (gx[index], gy[index]);
            let (ax, ay) = (dx.abs(), dy.abs());
            let (n1, n2) = if ay <= ax * 0.414_213_562_373_095_1 {
                // Horizontal gradient: compare left and right neighbours.
                (
                    if x > 0 { magnitude[y * w + x - 1] } else { 0.0 },
                    if x + 1 < w {
                        magnitude[y * w + x + 1]
                    } else {
                        0.0
                    },
                )
            } else if ax <= ay * 0.414_213_562_373_095_1 {
                // Vertical gradient: compare top and bottom neighbours.
                (
                    if y > 0 {
                        magnitude[(y - 1) * w + x]
                    } else {
                        0.0
                    },
                    if y + 1 < h {
                        magnitude[(y + 1) * w + x]
                    } else {
                        0.0
                    },
                )
            } else if dx * dy > 0.0 {
                // Down-right / up-left diagonal.
                (
                    if x > 0 && y > 0 {
                        magnitude[(y - 1) * w + x - 1]
                    } else {
                        0.0
                    },
                    if x + 1 < w && y + 1 < h {
                        magnitude[(y + 1) * w + x + 1]
                    } else {
                        0.0
                    },
                )
            } else {
                // Up-right / down-left diagonal.
                (
                    if x + 1 < w && y > 0 {
                        magnitude[(y - 1) * w + x + 1]
                    } else {
                        0.0
                    },
                    if x > 0 && y + 1 < h {
                        magnitude[(y + 1) * w + x - 1]
                    } else {
                        0.0
                    },
                )
            };
            if value >= n1 && value >= n2 {
                suppressed[index] = value;
            }
        }
    }

    // Hysteresis: keep weak edges connected (8-neighbourhood) to strong edges.
    let mut edges = vec![false; w * h];
    let mut queue = std::collections::VecDeque::new();
    for (index, &value) in suppressed.iter().enumerate() {
        if value >= high {
            edges[index] = true;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let x = (index % w) as i64;
        let y = (index / w) as i64;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x + dx;
                let ny = y + dy;
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let neighbor = ny as usize * w + nx as usize;
                if !edges[neighbor] && suppressed[neighbor] >= low && suppressed[neighbor] > 0.0 {
                    edges[neighbor] = true;
                    queue.push_back(neighbor);
                }
            }
        }
    }
    for (index, &edge) in edges.iter().enumerate() {
        if edge {
            let x = (index % w) as u32;
            let y = (index / w) as u32;
            *output.get_pixel_mut(x, y) = Rgb([255, 255, 255]);
        }
    }
    output
}

fn tile_bounds(index: usize, tiles: usize, size: u32) -> (u32, u32) {
    let start = (index as u64 * u64::from(size) / tiles as u64) as u32;
    let end = ((index as u64 + 1) * u64::from(size) / tiles as u64) as u32;
    (start, end)
}

fn clahe_tile_lut(
    image: &RgbImage,
    channel: usize,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
    clip_limit: f64,
) -> [u8; 256] {
    let area = u64::from(x1.saturating_sub(x0)) * u64::from(y1.saturating_sub(y0));
    if area == 0 {
        return std::array::from_fn(|value| value as u8);
    }
    let mut histogram = [0u64; 256];
    for y in y0..y1 {
        for x in x0..x1 {
            histogram[usize::from(image.get_pixel(x, y).0[channel])] += 1;
        }
    }
    let requested = if clip_limit.is_finite() && clip_limit > 0.0 {
        clip_limit
    } else {
        1.0
    };
    let clip = ((requested * area as f64 / 256.0).round() as u64).max(1);
    let mut excess = 0u64;
    for count in &mut histogram {
        if *count > clip {
            excess += *count - clip;
            *count = clip;
        }
    }
    if excess > 0 {
        let share = excess / 256;
        let remainder = excess % 256;
        for (value, count) in histogram.iter_mut().enumerate() {
            *count += share + if (value as u64) < remainder { 1 } else { 0 };
        }
    }
    let mut running = 0u64;
    let scale = 255.0 / area as f64;
    std::array::from_fn(|value| {
        running += histogram[value];
        ((running as f64 * scale).round()).clamp(0.0, 255.0) as u8
    })
}

/// Contrast limited adaptive histogram equalization matching
/// `Imgproc.createCLAHE(clipLimit, new Size(numberOfTileRows, numberOfTileCols))`.
///
/// `channels` is a bit mask where bit 0 selects the red channel, bit 1 the
/// green channel and bit 2 the blue channel. As in the Java stage, OpenCV's
/// `Size(width, height)` argument order means `grid_width_tiles` is the number
/// of tiles along X and `grid_height_tiles` the number along Y.
pub fn clahe(
    image: &RgbImage,
    channels: u8,
    clip_limit: f64,
    grid_width_tiles: usize,
    grid_height_tiles: usize,
) -> RgbImage {
    let mut output = image.clone();
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || channels & 0b111 == 0 {
        return output;
    }
    let tiles_x = grid_width_tiles.max(1).min(width as usize);
    let tiles_y = grid_height_tiles.max(1).min(height as usize);

    for channel in 0..3 {
        if channels & (1 << channel) == 0 {
            continue;
        }
        let mut lookups: Vec<[u8; 256]> = Vec::with_capacity(tiles_x * tiles_y);
        for ty in 0..tiles_y {
            let (y0, y1) = tile_bounds(ty, tiles_y, height);
            for tx in 0..tiles_x {
                let (x0, x1) = tile_bounds(tx, tiles_x, width);
                lookups.push(clahe_tile_lut(image, channel, x0, x1, y0, y1, clip_limit));
            }
        }
        for y in 0..height {
            let fy_pos = ((f64::from(y) + 0.5) * tiles_y as f64 / f64::from(height) - 0.5)
                .clamp(0.0, (tiles_y - 1) as f64);
            let ty0 = fy_pos.floor() as usize;
            let ty1 = (ty0 + 1).min(tiles_y - 1);
            let fy = fy_pos - ty0 as f64;
            for x in 0..width {
                let fx_pos = ((f64::from(x) + 0.5) * tiles_x as f64 / f64::from(width) - 0.5)
                    .clamp(0.0, (tiles_x - 1) as f64);
                let tx0 = fx_pos.floor() as usize;
                let tx1 = (tx0 + 1).min(tiles_x - 1);
                let fx = fx_pos - tx0 as f64;
                let value = usize::from(image.get_pixel(x, y).0[channel]);
                let top_left = f64::from(lookups[ty0 * tiles_x + tx0][value]);
                let top_right = f64::from(lookups[ty0 * tiles_x + tx1][value]);
                let bottom_left = f64::from(lookups[ty1 * tiles_x + tx0][value]);
                let bottom_right = f64::from(lookups[ty1 * tiles_x + tx1][value]);
                let top = top_left + (top_right - top_left) * fx;
                let bottom = bottom_left + (bottom_right - bottom_left) * fx;
                let mapped = (top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8;
                output.get_pixel_mut(x, y).0[channel] = mapped;
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white_square() -> RgbImage {
        RgbImage::from_fn(16, 16, |x, y| {
            if (4..12).contains(&x) && (4..12).contains(&y) {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        })
    }

    #[test]
    fn canny_finds_square_border_and_is_empty_on_solid_image() {
        let edges = canny(&white_square(), 40.0, 180.0);
        assert_eq!(edges.get_pixel(4, 8).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(11, 8).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(8, 4).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(8, 11).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(8, 8).0, [0, 0, 0]);
        assert_eq!(edges.get_pixel(1, 1).0, [0, 0, 0]);
        assert_eq!(edges.get_pixel(14, 14).0, [0, 0, 0]);

        let solid = RgbImage::from_pixel(8, 8, Rgb([123, 123, 123]));
        assert!(
            canny(&solid, 40.0, 180.0)
                .pixels()
                .all(|pixel| pixel.0 == [0, 0, 0])
        );

        let tiny = RgbImage::from_pixel(1, 1, Rgb([255, 255, 255]));
        assert_eq!(canny(&tiny, 40.0, 180.0).dimensions(), (1, 1));
    }

    #[test]
    fn canny_swapped_thresholds_match_normal_order() {
        let image = white_square();
        let normal = canny(&image, 40.0, 180.0);
        let swapped = canny(&image, 180.0, 40.0);
        assert_eq!(normal.as_raw(), swapped.as_raw());
        let high = canny(&image, 2000.0, 3000.0);
        assert!(high.pixels().all(|pixel| pixel.0 == [0, 0, 0]));
    }

    #[test]
    fn clahe_increases_contrast_and_keeps_uniform_image_uniform() {
        let gradient = RgbImage::from_fn(32, 32, |x, y| {
            let value = 110 + ((x + y) % 16) as u8;
            Rgb([value, value, value])
        });
        let out = clahe(&gradient, 0b111, 2.0, 4, 4);
        let before = gradient
            .pixels()
            .map(|pixel| pixel.0[0])
            .fold((255u8, 0u8), |(lo, hi), value| {
                (lo.min(value), hi.max(value))
            });
        let after = out
            .pixels()
            .map(|pixel| pixel.0[0])
            .fold((255u8, 0u8), |(lo, hi), value| {
                (lo.min(value), hi.max(value))
            });
        assert!(
            (u16::from(after.1) - u16::from(after.0))
                > (u16::from(before.1) - u16::from(before.0)) * 2,
            "before {before:?} after {after:?}"
        );

        let uniform = RgbImage::from_pixel(16, 16, Rgb([50, 60, 70]));
        let out = clahe(&uniform, 0b111, 2.0, 4, 4);
        let first = out.get_pixel(0, 0).0;
        assert!(out.pixels().all(|pixel| pixel.0 == first));

        let tiny = RgbImage::from_pixel(1, 1, Rgb([50, 60, 70]));
        let out = clahe(&tiny, 0b111, 2.0, 0, 0);
        assert_eq!(out.dimensions(), (1, 1));
        let out = clahe(&uniform, 0b111, 0.0, 4, 4);
        assert_eq!(out.dimensions(), (16, 16));
    }

    #[test]
    fn clahe_selective_channel_mask_only_changes_selected_channels() {
        let image = RgbImage::from_fn(32, 32, |x, y| {
            let value = 110 + ((x + y) % 16) as u8;
            Rgb([value, value, value])
        });
        let out = clahe(&image, 0b001, 2.0, 4, 4);
        assert!(
            out.pixels()
                .zip(image.pixels())
                .any(|(after, before)| after.0[0] != before.0[0])
        );
        assert!(
            out.pixels()
                .zip(image.pixels())
                .all(|(after, before)| { after.0[1] == before.0[1] && after.0[2] == before.0[2] })
        );

        let ignored = clahe(&image, 0b1000, 2.0, 4, 4);
        assert_eq!(ignored.as_raw(), image.as_raw());
    }
}
