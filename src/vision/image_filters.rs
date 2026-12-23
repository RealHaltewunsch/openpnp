//! Pure-Rust image filters ported from OpenCV operations used by the vision
//! pipeline (`Imgproc.Canny` and `Imgproc.createCLAHE`).

use image::{Rgb, RgbImage};

fn luminance([r, g, b]: [u8; 3]) -> u8 {
    // OpenCV 4.5.5 COLOR_BGR2GRAY coefficients at 15-bit precision.
    ((i32::from(r) * 9798 + i32::from(g) * 19235 + i32::from(b) * 3735 + 16384) >> 15).clamp(0, 255)
        as u8
}

fn border_index(value: i64, limit: usize) -> usize {
    if limit == 0 {
        0
    } else {
        value.clamp(0, limit as i64 - 1) as usize
    }
}

fn reflect101_index(value: i64, limit: usize) -> usize {
    if limit <= 1 {
        return 0;
    }
    let limit = limit as i64;
    let period = 2 * (limit - 1);
    let mut reflected = value.rem_euclid(period);
    if reflected >= limit {
        reflected = period - reflected;
    }
    reflected as usize
}

/// Canny edge detection matching `Imgproc.Canny(mat, mat, threshold1, threshold2)`.
///
/// The image is converted to single-channel luminance, differentiated with the
/// 3x3 Sobel operator (replicate border), thinned with OpenCV's integer
/// non-maximum suppression and linked with 8-connected hysteresis. Edges are
/// white, other pixels black.
pub fn canny(image: &RgbImage, threshold1: f64, threshold2: f64) -> RgbImage {
    let (width, height) = image.dimensions();
    let mut output = RgbImage::new(width, height);
    if width == 0 || height == 0 {
        return output;
    }
    let (w, h) = (width as usize, height as usize);
    let finite = |value: f64| if value.is_finite() { value } else { 0.0 };
    let mut low_threshold = finite(threshold1);
    let mut high_threshold = finite(threshold2);
    if low_threshold > high_threshold {
        std::mem::swap(&mut low_threshold, &mut high_threshold);
    }
    let low = low_threshold.floor() as i64;
    let high = high_threshold.floor() as i64;

    let gray: Vec<i32> = image
        .pixels()
        .map(|pixel| i32::from(luminance(pixel.0)))
        .collect();
    let sample = |x: i64, y: i64| -> i32 {
        let sx = border_index(x, w);
        let sy = border_index(y, h);
        gray[sy * w + sx]
    };

    let mut gx = vec![0i32; w * h];
    let mut gy = vec![0i32; w * h];
    let mut magnitude = vec![0i32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            let gx_value = -sample(xi - 1, yi - 1) + sample(xi + 1, yi - 1)
                - 2 * sample(xi - 1, yi)
                + 2 * sample(xi + 1, yi)
                - sample(xi - 1, yi + 1)
                + sample(xi + 1, yi + 1);
            let gy_value =
                -sample(xi - 1, yi - 1) - 2 * sample(xi, yi - 1) - sample(xi + 1, yi - 1)
                    + sample(xi - 1, yi + 1)
                    + 2 * sample(xi, yi + 1)
                    + sample(xi + 1, yi + 1);
            let index = y * w + x;
            gx[index] = gx_value;
            gy[index] = gy_value;
            // OpenCV's default Canny uses the L1 gradient norm.
            magnitude[index] = gx_value.abs() + gy_value.abs();
        }
    }

    let magnitude_at = |x: i64, y: i64| -> i32 {
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
            0
        } else {
            magnitude[y as usize * w + x as usize]
        }
    };

    // Non-maximum suppression with OpenCV's exact sector tests (TG22).
    const TG22: i64 = 13573;
    let mut strong = vec![false; w * h];
    let mut weak = vec![false; w * h];
    let mut stack = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let index = y * w + x;
            let m = i64::from(magnitude[index]);
            if m <= low {
                continue;
            }
            let xs = gx[index] as i64;
            let ys = gy[index] as i64;
            let ax = xs.abs();
            let ay = ys.abs() << 15;
            let tg22x = ax * TG22;
            let (xi, yi) = (x as i64, y as i64);
            let passed = if ay < tg22x {
                m > i64::from(magnitude_at(xi - 1, yi)) && m >= i64::from(magnitude_at(xi + 1, yi))
            } else {
                let tg67x = tg22x + (ax << 16);
                if ay > tg67x {
                    m > i64::from(magnitude_at(xi, yi - 1))
                        && m >= i64::from(magnitude_at(xi, yi + 1))
                } else {
                    let s = if (xs ^ ys) < 0 { -1 } else { 1 };
                    m > i64::from(magnitude_at(xi - s, yi - 1))
                        && m > i64::from(magnitude_at(xi + s, yi + 1))
                }
            };
            if passed {
                if m > high {
                    strong[index] = true;
                    stack.push(index);
                } else {
                    weak[index] = true;
                }
            }
        }
    }

    // Hysteresis: 8-connected weak edges are kept when linked to strong edges.
    while let Some(index) = stack.pop() {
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
                if weak[neighbor] && !strong[neighbor] {
                    strong[neighbor] = true;
                    stack.push(neighbor);
                }
            }
        }
    }
    for (index, &edge) in strong.iter().enumerate() {
        if edge {
            let x = (index % w) as u32;
            let y = (index / w) as u32;
            *output.get_pixel_mut(x, y) = Rgb([255, 255, 255]);
        }
    }
    output
}

#[allow(clippy::too_many_arguments)]
fn clahe_tile_lut(
    image: &RgbImage,
    channel: usize,
    tile_x: usize,
    tile_y: usize,
    tile_width: usize,
    tile_height: usize,
    right_pad: usize,
    bottom_pad: usize,
    clip_limit: f64,
) -> [u8; 256] {
    let (width, height) = image.dimensions();
    let padded_width = width as usize + right_pad;
    let padded_height = height as usize + bottom_pad;
    let x0 = tile_x * tile_width;
    let y0 = tile_y * tile_height;
    let mut histogram = [0i32; 256];
    for y in y0..(y0 + tile_height) {
        let py = if y < height as usize {
            y
        } else {
            reflect101_index(y as i64, height as usize)
        };
        for x in x0..(x0 + tile_width) {
            let px = if x < width as usize {
                x
            } else {
                reflect101_index(x as i64, width as usize)
            };
            let _ = (padded_width, padded_height);
            histogram[usize::from(image.get_pixel(px as u32, py as u32).0[channel])] += 1;
        }
    }
    let tile_area = (tile_width * tile_height) as i32;
    if clip_limit > 0.0 {
        let clip = ((clip_limit * f64::from(tile_area) / 256.0) as i32).max(1);
        let mut clipped = 0i32;
        for count in &mut histogram {
            if *count > clip {
                clipped += *count - clip;
                *count = clip;
            }
        }
        let redist_batch = clipped / 256;
        let mut residual = clipped - redist_batch * 256;
        for count in &mut histogram {
            *count += redist_batch;
        }
        if residual != 0 {
            let residual_step = (256 / residual).max(1) as usize;
            let mut index = 0usize;
            while index < 256 && residual > 0 {
                histogram[index] += 1;
                index += residual_step;
                residual -= 1;
            }
        }
    }
    let lut_scale = 255.0f32 / tile_area as f32;
    let mut sum = 0i32;
    std::array::from_fn(|value| {
        sum += histogram[value];
        (sum as f32 * lut_scale).round_ties_even().clamp(0.0, 255.0) as u8
    })
}

/// Contrast limited adaptive histogram equalization matching
/// `Imgproc.createCLAHE(clipLimit, new Size(gridWidthTiles, gridHeightTiles))`.
///
/// `channels` is a bit mask where bit 0 selects pixel channel 0 (red in
/// `RgbImage`), bit 1 selects green and bit 2 selects blue. OpenCV pads the
/// image with `BORDER_REFLECT_101` to a whole number of tiles when either
/// dimension is not divisible, truncates the clip limit and LUT values, and
/// bilinearly interpolates between tile LUTs. This port follows those steps so
/// results match OpenCV, including for tile grids that do not divide the image.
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
    let (right_pad, bottom_pad) = if width as usize % tiles_x == 0 && height as usize % tiles_y == 0
    {
        (0, 0)
    } else {
        (
            tiles_x - width as usize % tiles_x,
            tiles_y - height as usize % tiles_y,
        )
    };
    let tile_width = (width as usize + right_pad) / tiles_x;
    let tile_height = (height as usize + bottom_pad) / tiles_y;
    let clip_limit = if clip_limit.is_finite() {
        clip_limit
    } else {
        0.0
    };

    for channel in 0..3 {
        if channels & (1 << channel) == 0 {
            continue;
        }
        let mut lookups: Vec<[u8; 256]> = Vec::with_capacity(tiles_x * tiles_y);
        for ty in 0..tiles_y {
            for tx in 0..tiles_x {
                lookups.push(clahe_tile_lut(
                    image,
                    channel,
                    tx,
                    ty,
                    tile_width,
                    tile_height,
                    right_pad,
                    bottom_pad,
                    clip_limit,
                ));
            }
        }
        let inv_tw = 1.0f32 / tile_width as f32;
        let inv_th = 1.0f32 / tile_height as f32;
        for y in 0..height {
            let tyf = y as f32 * inv_th - 0.5f32;
            let ty1_raw = tyf.floor() as i32;
            let ty1 = ty1_raw.max(0) as usize;
            let ty2 = (ty1_raw + 1).clamp(0, tiles_y as i32 - 1) as usize;
            let ya = tyf - ty1_raw as f32;
            let ya1 = 1.0f32 - ya;
            for x in 0..width {
                let txf = x as f32 * inv_tw - 0.5f32;
                let tx1_raw = txf.floor() as i32;
                let tx1 = tx1_raw.max(0) as usize;
                let tx2 = (tx1_raw + 1).clamp(0, tiles_x as i32 - 1) as usize;
                let xa = txf - tx1_raw as f32;
                let xa1 = 1.0f32 - xa;
                let value = usize::from(image.get_pixel(x, y).0[channel]);
                let top_left = f32::from(lookups[ty1 * tiles_x + tx1][value]);
                let top_right = f32::from(lookups[ty1 * tiles_x + tx2][value]);
                let bottom_left = f32::from(lookups[ty2 * tiles_x + tx1][value]);
                let bottom_right = f32::from(lookups[ty2 * tiles_x + tx2][value]);
                let mapped = ((top_left * xa1 + top_right * xa) * ya1
                    + (bottom_left * xa1 + bottom_right * xa) * ya)
                    .round_ties_even()
                    .clamp(0.0, 255.0) as u8;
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
        // OpenCV Canny keeps the outer side on the left/top edges and the
        // inner side on the right/bottom edges of this 8x8 square.
        assert_eq!(edges.get_pixel(3, 8).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(11, 8).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(8, 3).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(8, 11).0, [255, 255, 255]);
        assert_eq!(edges.get_pixel(4, 8).0, [0, 0, 0]);
        assert_eq!(edges.get_pixel(8, 4).0, [0, 0, 0]);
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
