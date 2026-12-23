//! Pure-Rust port of the core circular symmetry search from
//! `org.openpnp.vision.pipeline.stages.DetectCircularSymmetry`.
//!
//! The port works on a luminance image derived from an RGB frame and keeps the
//! Java algorithm: a coarse sub-sampled search over candidate centers, local
//! refinement with finer sampling, optional super-sampling for sub-pixel
//! precision and the three symmetry score modes. Diagnostics overlays, heat
//! maps and pipeline property overrides are intentionally left to the caller.

use image::RgbImage;

/// Symmetry score calculation method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymmetryScore {
    OverallVarianceVsRingVarianceSum,
    /// Java spelling (including the typo) is kept for XML compatibility.
    RingAvgeragesVarianceVsRingVarianceSum,
    RingMedianVarianceVsRingVarianceSum,
}

impl SymmetryScore {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "OverallVarianceVsRingVarianceSum" => Ok(Self::OverallVarianceVsRingVarianceSum),
            "RingAvgeragesVarianceVsRingVarianceSum" => {
                Ok(Self::RingAvgeragesVarianceVsRingVarianceSum)
            }
            "RingMedianVarianceVsRingVarianceSum" => Ok(Self::RingMedianVarianceVsRingVarianceSum),
            other => Err(format!("unknown symmetryScore {other:?}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OverallVarianceVsRingVarianceSum => "OverallVarianceVsRingVarianceSum",
            Self::RingAvgeragesVarianceVsRingVarianceSum => {
                "RingAvgeragesVarianceVsRingVarianceSum"
            }
            Self::RingMedianVarianceVsRingVarianceSum => "RingMedianVarianceVsRingVarianceSum",
        }
    }

    pub fn angular_bins(self) -> usize {
        match self {
            Self::RingMedianVarianceVsRingVarianceSum => 16,
            Self::OverallVarianceVsRingVarianceSum
            | Self::RingAvgeragesVarianceVsRingVarianceSum => 1,
        }
    }
}

/// Resolved options for one circular symmetry search. Defaults match the Java
/// stage attributes.
#[derive(Clone, Debug)]
pub struct CircularSymmetryOptions {
    pub min_diameter: i32,
    pub max_diameter: i32,
    pub max_distance: i32,
    pub search_width: i32,
    pub search_height: i32,
    pub max_target_count: i32,
    pub min_symmetry: f64,
    pub corr_symmetry: f64,
    pub sub_sampling: i32,
    pub super_sampling: i32,
    pub symmetry_score: SymmetryScore,
    /// Nominal search center in image coordinates. `None` uses the image
    /// center.
    pub center: Option<(f64, f64)>,
}

impl Default for CircularSymmetryOptions {
    fn default() -> Self {
        Self {
            min_diameter: 10,
            max_diameter: 100,
            max_distance: 100,
            search_width: 0,
            search_height: 0,
            max_target_count: 1,
            min_symmetry: 1.2,
            corr_symmetry: 0.0,
            sub_sampling: 8,
            super_sampling: 1,
            symmetry_score: SymmetryScore::OverallVarianceVsRingVarianceSum,
            center: None,
        }
    }
}

/// One detected circle with the same OpenCV-style center coordinates and
/// diameter as `Result.Circle`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircularSymmetryMatch {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
    pub score: f64,
}

const ITERATION_RADIUS: i32 = 2;
const ITERATION_DIVISION: i32 = 4;
const ABSOLUTE_MIN_SYMMETRY: f64 = 0.1;
const ITERATION_TARGETS_FACTOR: i32 = 2;
const DIV0_GUARD: f64 = 0.1;
const MAX_PARAMETER: i32 = 1_000_000;

#[derive(Clone, Copy)]
struct SearchConfig {
    x_center: i32,
    y_center: i32,
    min_diameter: i32,
    max_diameter: i32,
    search_diameter: i32,
    search_width: i32,
    search_height: i32,
    max_target_count: i32,
    min_symmetry: f64,
    corr_symmetry: f64,
    sub_sampling: i32,
    super_sampling: i32,
    symmetry_score: SymmetryScore,
}

#[derive(Clone, Copy)]
struct InternalCircle {
    x: f64,
    y: f64,
    diameter: f64,
    score: f64,
}

struct Sample {
    dx: i32,
    dy: i32,
    histogram: usize,
}

/// Find circles with the greatest circular symmetry in the luminance image.
pub fn find_circular_symmetry(
    image: &RgbImage,
    options: &CircularSymmetryOptions,
) -> Vec<CircularSymmetryMatch> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Vec::new();
    }
    let pixels: Vec<u8> = image
        .pixels()
        .map(|pixel| {
            let [r, g, b] = pixel.0;
            (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b))
                .round()
                .clamp(0.0, 255.0) as u8
        })
        .collect();
    let max_distance = options.max_distance.clamp(0, MAX_PARAMETER);
    let search_width = if options.search_width <= 0 {
        max_distance.saturating_mul(2)
    } else {
        options.search_width.clamp(0, MAX_PARAMETER)
    };
    let search_height = if options.search_height <= 0 {
        max_distance.saturating_mul(2)
    } else {
        options.search_height.clamp(0, MAX_PARAMETER)
    };
    let center = options
        .center
        .unwrap_or((f64::from(width) * 0.5, f64::from(height) * 0.5));
    let config = SearchConfig {
        x_center: center.0 as i32,
        y_center: center.1 as i32,
        min_diameter: options.min_diameter.clamp(-MAX_PARAMETER, MAX_PARAMETER),
        max_diameter: options.max_diameter.clamp(-MAX_PARAMETER, MAX_PARAMETER),
        search_diameter: max_distance.saturating_mul(2),
        search_width,
        search_height,
        max_target_count: options.max_target_count.clamp(-1, MAX_PARAMETER),
        min_symmetry: options.min_symmetry,
        corr_symmetry: options.corr_symmetry,
        sub_sampling: options.sub_sampling.clamp(0, MAX_PARAMETER),
        super_sampling: options.super_sampling.clamp(0, 16),
        symmetry_score: options.symmetry_score,
    };
    find_impl(&pixels, width as i32, height as i32, &config)
        .into_iter()
        .map(|circle| CircularSymmetryMatch {
            x: circle.x,
            y: circle.y,
            diameter: circle.diameter,
            score: circle.score,
        })
        .collect()
}

/// Java `Math.round`: round half up (towards positive infinity for ties).
fn java_round(value: f64) -> i32 {
    (value + 0.5).floor() as i32
}

fn find_impl(pixels: &[u8], width: i32, height: i32, config: &SearchConfig) -> Vec<InternalCircle> {
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    if pixels.len() < width_usize.saturating_mul(height_usize) {
        return Vec::new();
    }

    let min_diameter = (config.min_diameter | 1).max(3);
    let max_diameter = (config.max_diameter | 1).max(min_diameter.saturating_add(4));
    let super_sampling = config.super_sampling.clamp(0, 16);
    let ring_step_limit = ((max_diameter - min_diameter) / 4).min(min_diameter / 2);
    let sub_sampling_eff = config.sub_sampling.min(ring_step_limit).max(1);

    let r = max_diameter / 2;
    let r0 = min_diameter / 2 - 1;
    let r_dim_i = (r - r0 + 1) / sub_sampling_eff;
    if r_dim_i <= 0 {
        return Vec::new();
    }
    let r_dim = r_dim_i as usize;

    // Constrain the search range to the image using Java's truncating integer
    // division. i64 keeps extreme parameters from overflowing.
    let s64 = i64::from(sub_sampling_eff);
    let r64 = i64::from(r);
    let x_center = i64::from(config.x_center);
    let y_center = i64::from(config.y_center);
    let search_width = i64::from(config.search_width.max(0));
    let search_height = i64::from(config.search_height.max(0));
    let width64 = i64::from(width);
    let height64 = i64::from(height);
    let max_diameter64 = i64::from(max_diameter);
    let x0 = ((x_center - r64 - search_width / 2) / s64).max(0) * s64;
    let y0 = ((y_center - r64 - search_height / 2) / s64).max(0) * s64;
    let x1 = ((x_center - r64 + search_width / 2 + s64 / 2) / s64)
        .min((width64 - max_diameter64) / s64)
        * s64;
    let y1 = ((y_center - r64 + search_height / 2 + s64 / 2) / s64)
        .min((height64 - max_diameter64) / s64)
        * s64;
    let w_search_range_i = x1 - x0;
    let h_search_range_i = y1 - y0;
    if w_search_range_i < 1
        || h_search_range_i < 1
        || w_search_range_i > width64
        || h_search_range_i > height64
    {
        return Vec::new();
    }
    let w_search_range = w_search_range_i as i32;
    let h_search_range = h_search_range_i as i32;
    let x0i = x0 as i32;
    let y0i = y0 as i32;
    let x_search = x_center - r64 - x0;
    let y_search = y_center - r64 - y0;
    let r_search = i64::from(config.search_diameter) / 2 + 1;
    let r_search_sq = r_search * r_search;

    let final_sampling_pass = sub_sampling_eff == 1
        && (config.search_diameter <= ITERATION_RADIUS || super_sampling <= 1);
    let offsets: Vec<f64> = if final_sampling_pass && super_sampling > 1 {
        (0..super_sampling)
            .map(|index| f64::from(index) / f64::from(super_sampling) - 0.5)
            .collect()
    } else {
        vec![0.0]
    };

    let w_map = (w_search_range / sub_sampling_eff) as usize;
    let h_map = (h_search_range / sub_sampling_eff) as usize;
    let map_len = w_map.saturating_mul(h_map);
    let use_score_map = config.max_target_count > 1;
    let (mut score_map, mut radius_map, mut x_offset_map, mut y_offset_map) = if use_score_map {
        (
            vec![f64::NEG_INFINITY; map_len],
            vec![0i32; map_len],
            vec![0.0f64; map_len],
            vec![0.0f64; map_len],
        )
    } else {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    };

    let ring_radii: Vec<i32> = (0..r_dim)
        .map(|index| r0 + (index as i32) * sub_sampling_eff)
        .collect();
    let angle_dim = config.symmetry_score.angular_bins();
    let angle_mask = (angle_dim - 1) as i32;
    let fa = angle_dim as f64 / (std::f64::consts::PI * 2.0);
    let histogram_dim = angle_dim * r_dim;

    let mut samples: Vec<Sample> = Vec::new();
    let mut histogram_n: Vec<i32> = vec![0; histogram_dim];
    let mut histogram_factor: Vec<f64> = vec![0.0; histogram_dim];
    let mut histogram_sum: Vec<i64> = vec![0; histogram_dim];
    let mut histogram_sum_sq: Vec<i64> = vec![0; histogram_dim];
    let mut segment_values: Vec<f64> = Vec::with_capacity(angle_dim);

    let mut score_best = f64::NEG_INFINITY;
    let mut x_best = 0.0f64;
    let mut y_best = 0.0f64;
    let mut r_contrast_best = 0i32;

    for &x_offset in &offsets {
        for &y_offset in &offsets {
            // Map concentric rings of circular symmetry to a radial/angular
            // histogram.
            histogram_n.fill(0);
            samples.clear();
            let mut y = -r;
            while y <= r {
                let mut x = -r;
                while x <= r {
                    let dx = f64::from(x) - x_offset;
                    let dy = f64::from(y) - y_offset;
                    let distance = dx.hypot(dy);
                    let idx_r = (-r0 + java_round(distance)) / sub_sampling_eff;
                    if (0..r_dim_i).contains(&idx_r) {
                        let idx_angle = if angle_mask == 0 {
                            0
                        } else {
                            let angle = dy.atan2(dx);
                            java_round(angle * fa) & angle_mask
                        };
                        let histogram = idx_r as usize * angle_dim + idx_angle as usize;
                        samples.push(Sample {
                            dx: x + r,
                            dy: y + r,
                            histogram,
                        });
                        histogram_n[histogram] += 1;
                    }
                    x += sub_sampling_eff;
                }
                y += sub_sampling_eff;
            }
            for (factor, &count) in histogram_factor.iter_mut().zip(histogram_n.iter()) {
                *factor = if count > 0 {
                    1.0 / f64::from(count)
                } else {
                    0.0
                };
            }

            // Iterate through all candidate centers inside the search disc.
            let mut yi = 0i32;
            while yi < h_search_range {
                let mut xi = 0i32;
                while xi < w_search_range {
                    let dx_search = i64::from(xi) - x_search;
                    let dy_search = i64::from(yi) - y_search;
                    if dx_search * dx_search + dy_search * dy_search <= r_search_sq {
                        histogram_sum.fill(0);
                        histogram_sum_sq.fill(0);
                        let origin = (y0i as usize + yi as usize) * width_usize
                            + (x0i as usize + xi as usize);
                        for sample in &samples {
                            let pixel_index =
                                origin + sample.dy as usize * width_usize + sample.dx as usize;
                            if let Some(&value) = pixels.get(pixel_index) {
                                let value = i64::from(value);
                                histogram_sum[sample.histogram] += value;
                                histogram_sum_sq[sample.histogram] += value * value;
                            }
                        }

                        // Ratio of overall variance to the sum of ring
                        // variances. Variances are weighted by pixel count.
                        let mut contrast_best = f64::NEG_INFINITY;
                        let mut ri_contrast_best = 0i32;
                        let mut variance_ring = 0.0f64;
                        let mut sum_across = 0.0f64;
                        let mut sum_sq_across = 0.0f64;
                        let mut last_avg = 0.0f64;
                        let mut n_across = 0i64;
                        for (idx_r, &ring_radius) in ring_radii.iter().enumerate() {
                            let ring_base = idx_r * angle_dim;
                            let mut sum_ring = 0.0f64;
                            let mut sum_sq_ring = 0.0f64;
                            let mut n_ring = 0i64;
                            match config.symmetry_score {
                                SymmetryScore::OverallVarianceVsRingVarianceSum => {
                                    n_ring = i64::from(histogram_n[ring_base]);
                                    sum_ring = histogram_sum[ring_base] as f64;
                                    sum_sq_ring = histogram_sum_sq[ring_base] as f64;
                                    if n_ring > 0 {
                                        variance_ring +=
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                    }
                                    sum_across += sum_ring;
                                    sum_sq_across += sum_sq_ring;
                                }
                                SymmetryScore::RingAvgeragesVarianceVsRingVarianceSum => {
                                    for idx_angle in 0..angle_dim {
                                        let histogram = ring_base + idx_angle;
                                        let n = i64::from(histogram_n[histogram]);
                                        let segment_avg = histogram_sum[histogram] as f64
                                            * histogram_factor[histogram];
                                        sum_ring += histogram_sum[histogram] as f64;
                                        sum_sq_ring += histogram_sum_sq[histogram] as f64;
                                        sum_sq_across += segment_avg * segment_avg * n as f64;
                                        n_ring += n;
                                    }
                                    sum_across += sum_ring;
                                    if n_ring > 0 {
                                        variance_ring +=
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                    }
                                }
                                SymmetryScore::RingMedianVarianceVsRingVarianceSum => {
                                    segment_values.clear();
                                    for idx_angle in 0..angle_dim {
                                        let histogram = ring_base + idx_angle;
                                        let n = histogram_n[histogram];
                                        if n > 0 {
                                            segment_values.push(
                                                histogram_sum[histogram] as f64
                                                    * histogram_factor[histogram],
                                            );
                                            sum_ring += histogram_sum[histogram] as f64;
                                            sum_sq_ring += histogram_sum_sq[histogram] as f64;
                                            n_ring += i64::from(n);
                                        }
                                    }
                                    segment_values.sort_by(f64::total_cmp);
                                    let median = if segment_values.is_empty() {
                                        0.0
                                    } else {
                                        let slot = segment_values.len();
                                        let lower = (slot / 2).saturating_sub(1);
                                        (segment_values[lower] + segment_values[slot / 2]) * 0.5
                                    };
                                    sum_across += median * n_ring as f64;
                                    sum_sq_across += median * median * n_ring as f64;
                                    if n_ring > 0 {
                                        variance_ring +=
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                    }
                                }
                            }
                            n_across += n_ring;
                            let avg = if n_ring > 0 {
                                sum_ring / n_ring as f64
                            } else {
                                0.0
                            };
                            let difference = last_avg - avg;
                            let contrast = difference * difference;
                            last_avg = avg;
                            if i64::from(ring_radius) * 2 >= i64::from(min_diameter)
                                && contrast_best < contrast
                            {
                                contrast_best = contrast;
                                ri_contrast_best = ring_radius;
                            }
                        }
                        let variance_across = if n_across > 0 {
                            sum_sq_across - sum_across * sum_across / n_across as f64
                        } else {
                            0.0
                        };
                        let score = (variance_across + DIV0_GUARD) / (variance_ring + DIV0_GUARD);
                        if score_best < score {
                            score_best = score;
                            x_best = f64::from(xi + x0i + r) + 0.5 + x_offset;
                            y_best = f64::from(yi + y0i + r) + 0.5 + y_offset;
                            r_contrast_best = ri_contrast_best;
                        }
                        if use_score_map {
                            let map_index = (yi / sub_sampling_eff) as usize * w_map
                                + (xi / sub_sampling_eff) as usize;
                            if map_index < score_map.len() && score_map[map_index] < score {
                                score_map[map_index] = score;
                                radius_map[map_index] = ri_contrast_best;
                                x_offset_map[map_index] = x_offset;
                                y_offset_map[map_index] = y_offset;
                            }
                        }
                    }
                    xi += sub_sampling_eff;
                }
                yi += sub_sampling_eff;
            }
        }
    }

    // Process the search results.
    let mut circles: Vec<InternalCircle> = Vec::new();
    if config.max_target_count > 1 {
        let min_symmetry_eff = if sub_sampling_eff == 1 {
            config.min_symmetry
        } else {
            ABSOLUTE_MIN_SYMMETRY
        };
        if score_best > min_symmetry_eff {
            let mut maxima: Vec<InternalCircle> = Vec::new();
            if w_map >= 3 && h_map >= 3 {
                for yis in 1..h_map - 1 {
                    for xis in 1..w_map - 1 {
                        let map_index = yis * w_map + xis;
                        let score = score_map[map_index];
                        if score > min_symmetry_eff
                            && score_map[map_index - 1] < score
                            && score_map[map_index + 1] < score
                            && score_map[map_index - w_map - 1] < score
                            && score_map[map_index - w_map] < score
                            && score_map[map_index - w_map + 1] < score
                            && score_map[map_index + w_map - 1] < score
                            && score_map[map_index + w_map] < score
                            && score_map[map_index + w_map + 1] < score
                        {
                            maxima.push(InternalCircle {
                                x: f64::from(xis as i32 * sub_sampling_eff + x0i + r)
                                    + 0.5
                                    + x_offset_map[map_index],
                                y: f64::from(yis as i32 * sub_sampling_eff + y0i + r)
                                    + 0.5
                                    + y_offset_map[map_index],
                                diameter: f64::from(radius_map[map_index] * 2),
                                score,
                            });
                        }
                    }
                }
            }
            if maxima.is_empty() {
                // Perfectly uniform synthetic images can have no strict local
                // maximum; keep the single best result as the Java code does.
                maxima.push(InternalCircle {
                    x: x_best,
                    y: y_best,
                    diameter: f64::from(r_contrast_best * 2),
                    score: score_best,
                });
            }
            let sq_min_distance = f64::from(max_diameter) * f64::from(max_diameter);
            let maxima_filtered: Vec<InternalCircle> = maxima
                .iter()
                .copied()
                .filter(|candidate| {
                    maxima.iter().all(|other| {
                        other.score <= candidate.score || {
                            let dx = candidate.x - other.x;
                            let dy = candidate.y - other.y;
                            dx * dx + dy * dy >= sq_min_distance
                        }
                    })
                })
                .collect();
            let maxima_filtered = sort_and_limit(
                maxima_filtered,
                config
                    .max_target_count
                    .saturating_mul(ITERATION_TARGETS_FACTOR),
                config.corr_symmetry,
            );
            let sampling_filtered: Vec<InternalCircle> = if final_sampling_pass {
                maxima_filtered
            } else {
                let mut filtered = Vec::new();
                let local_search_range = sub_sampling_eff.saturating_mul(ITERATION_RADIUS);
                for local_best in &maxima_filtered {
                    let local = SearchConfig {
                        x_center: local_best.x as i32,
                        y_center: local_best.y as i32,
                        search_diameter: local_search_range,
                        search_width: local_search_range,
                        search_height: local_search_range,
                        max_target_count: 1,
                        sub_sampling: sub_sampling_eff / ITERATION_DIVISION,
                        ..*config
                    };
                    if let Some(&first) = find_impl(pixels, width, height, &local).first() {
                        filtered.push(first);
                    }
                }
                filtered
            };
            circles = sort_and_limit(
                sampling_filtered,
                config.max_target_count,
                config.corr_symmetry,
            );
        }
    } else if final_sampling_pass {
        if score_best > config.min_symmetry {
            circles.push(InternalCircle {
                x: x_best,
                y: y_best,
                diameter: f64::from(r_contrast_best * 2),
                score: score_best,
            });
        }
    } else {
        // Recurse into a local search with finer sampling around the best
        // preliminary center.
        let local_search_range = sub_sampling_eff.saturating_mul(ITERATION_RADIUS);
        let local = SearchConfig {
            x_center: x_best as i32,
            y_center: y_best as i32,
            search_diameter: local_search_range,
            search_width: local_search_range,
            search_height: local_search_range,
            max_target_count: 1,
            sub_sampling: sub_sampling_eff / ITERATION_DIVISION,
            ..*config
        };
        circles = find_impl(pixels, width, height, &local);
    }
    circles
}

fn sort_and_limit(
    mut circles: Vec<InternalCircle>,
    max_target_count: i32,
    corr_symmetry: f64,
) -> Vec<InternalCircle> {
    circles.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut result = Vec::new();
    if let Some(first) = circles.first() {
        let min_score = first.score * corr_symmetry;
        for circle in circles {
            if circle.score < min_score {
                break;
            }
            result.push(circle);
            if result.len() as i32 >= max_target_count {
                break;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn disks_image(width: u32, height: u32, disks: &[(f64, f64, f64)]) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            let inside = disks
                .iter()
                .any(|&(cx, cy, radius)| (f64::from(x) - cx).hypot(f64::from(y) - cy) <= radius);
            if inside {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        })
    }

    #[test]
    fn detects_a_centered_disk() {
        let image = disks_image(129, 129, &[(64.0, 64.0, 20.0)]);
        let options = CircularSymmetryOptions {
            min_diameter: 10,
            max_diameter: 60,
            max_distance: 6,
            sub_sampling: 4,
            ..Default::default()
        };
        let matches = find_circular_symmetry(&image, &options);
        assert_eq!(matches.len(), 1, "{matches:?}");
        let found = matches[0];
        assert!((found.x - 64.5).abs() <= 2.0, "{found:?}");
        assert!((found.y - 64.5).abs() <= 2.0, "{found:?}");
        assert!(
            (34.0..=46.0).contains(&found.diameter),
            "expected diameter near 40, got {found:?}"
        );
        assert!(found.score > 1.2, "{found:?}");
    }

    #[test]
    fn finds_two_separated_disks_when_multiple_targets_are_requested() {
        let image = disks_image(161, 161, &[(44.0, 80.0, 14.0), (116.0, 80.0, 14.0)]);
        let options = CircularSymmetryOptions {
            min_diameter: 8,
            max_diameter: 48,
            max_distance: 55,
            max_target_count: 2,
            sub_sampling: 4,
            corr_symmetry: 0.0,
            ..Default::default()
        };
        let matches = find_circular_symmetry(&image, &options);
        assert_eq!(matches.len(), 2, "{matches:?}");
        for expected_x in [44.5_f64, 116.5] {
            let found = matches
                .iter()
                .find(|m| (m.x - expected_x).abs() <= 2.0 && (m.y - 80.5).abs() <= 2.0)
                .unwrap_or_else(|| panic!("missing disk near x={expected_x}: {matches:?}"));
            assert!(
                (24.0..=34.0).contains(&found.diameter),
                "expected diameter near 28, got {found:?}"
            );
            assert!(found.score > 1.2, "{found:?}");
        }
    }

    #[test]
    fn uniform_tiny_and_empty_images_return_no_matches() {
        let uniform = RgbImage::from_pixel(64, 64, Rgb([123, 123, 123]));
        let options = CircularSymmetryOptions {
            min_diameter: 10,
            max_diameter: 40,
            max_distance: 10,
            sub_sampling: 4,
            ..Default::default()
        };
        assert!(find_circular_symmetry(&uniform, &options).is_empty());

        let empty = RgbImage::new(0, 0);
        assert!(find_circular_symmetry(&empty, &CircularSymmetryOptions::default()).is_empty());

        let tiny = RgbImage::from_pixel(1, 1, Rgb([0, 0, 0]));
        assert!(find_circular_symmetry(&tiny, &CircularSymmetryOptions::default()).is_empty());

        let degenerate = CircularSymmetryOptions {
            min_diameter: 80,
            max_diameter: -20,
            max_distance: -5,
            max_target_count: 0,
            sub_sampling: -1,
            super_sampling: -3,
            ..Default::default()
        };
        assert!(find_circular_symmetry(&tiny, &degenerate).is_empty());
    }

    #[test]
    fn all_symmetry_score_modes_execute_and_round_trip() {
        let scores = [
            SymmetryScore::OverallVarianceVsRingVarianceSum,
            SymmetryScore::RingAvgeragesVarianceVsRingVarianceSum,
            SymmetryScore::RingMedianVarianceVsRingVarianceSum,
        ];
        for score in scores {
            assert_eq!(SymmetryScore::parse(score.as_str()), Ok(score));
        }
        assert_eq!(
            SymmetryScore::RingMedianVarianceVsRingVarianceSum.angular_bins(),
            16
        );
        assert_eq!(
            SymmetryScore::OverallVarianceVsRingVarianceSum.angular_bins(),
            1
        );
        assert_eq!(
            SymmetryScore::RingAvgeragesVarianceVsRingVarianceSum.angular_bins(),
            1
        );
        assert!(SymmetryScore::parse("bogus").is_err());

        let image = disks_image(129, 129, &[(64.0, 64.0, 20.0)]);
        for symmetry_score in scores {
            let options = CircularSymmetryOptions {
                min_diameter: 10,
                max_diameter: 60,
                max_distance: 6,
                sub_sampling: 4,
                symmetry_score,
                ..Default::default()
            };
            let matches = find_circular_symmetry(&image, &options);
            assert_eq!(matches.len(), 1, "{symmetry_score:?}: {matches:?}");
            let found = matches[0];
            assert!(found.x.is_finite() && found.y.is_finite() && found.diameter.is_finite());
            assert!(
                (found.x - 64.5).abs() <= 2.0,
                "{symmetry_score:?}: {found:?}"
            );
            assert!(
                (found.y - 64.5).abs() <= 2.0,
                "{symmetry_score:?}: {found:?}"
            );
        }
    }
}
