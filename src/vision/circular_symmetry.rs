//! Pure-Rust port of the circular symmetry search from
//! `org.openpnp.vision.pipeline.stages.DetectCircularSymmetry`.
//!
//! The port keeps the Java algorithm: a coarse sub-sampled search over
//! candidate centers, local refinement with finer sampling, optional
//! super-sampling for sub-pixel precision, the three symmetry score modes,
//! score-range tracking, diagnostics and heat-map overlays.

use image::{Rgb, RgbImage};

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
    /// Draw diagnostic indicators (cross-hairs and diameter outlines).
    pub diagnostics: bool,
    /// Overlay the local symmetry score as a heat map.
    pub heat_map: bool,
    /// Process the image like a Java 1-channel grayscale `Mat` instead of a
    /// 3-channel BGR/RGB `Mat`.
    pub grayscale: bool,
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
            diagnostics: false,
            heat_map: false,
            grayscale: false,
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

/// Score statistics matching Java `DetectCircularSymmetry.ScoreRange`.
///
/// Scores are accumulated for every evaluated candidate center across the
/// complete search (including recursive local refinement passes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScoreRange {
    pub min_score: f64,
    pub max_score: f64,
    pub final_score: f64,
    sum_score: f64,
    n: usize,
}

impl Default for ScoreRange {
    fn default() -> Self {
        Self::new()
    }
}

impl ScoreRange {
    pub fn new() -> Self {
        Self {
            min_score: f64::INFINITY,
            max_score: f64::NEG_INFINITY,
            final_score: f64::NEG_INFINITY,
            sum_score: 0.0,
            n: 0,
        }
    }

    /// Add a candidate score. Scores at or below the Java `scoreFloor` (0)
    /// are ignored.
    pub fn add(&mut self, score: f64) {
        if score > 0.0 {
            self.min_score = self.min_score.min(score);
            self.max_score = self.max_score.max(score);
            self.final_score = self.final_score.max(score);
            self.sum_score += score;
            self.n += 1;
        }
    }

    pub fn count(&self) -> usize {
        self.n
    }

    /// Normalized heat value used by the diagnostic overlay.
    pub fn score_heat(&self, score: f64) -> f64 {
        if self.n == 0 {
            return f64::NAN;
        }
        let range = self.max_score - self.min_score;
        let avg = (self.sum_score / self.n as f64 - self.min_score) / range;
        let s = (score - self.min_score) / range;
        let exp = 0.71_f64.ln() / avg.ln();
        s.powf(exp)
    }
}

/// Result of a full circular symmetry search including the score range.
#[derive(Clone, Debug, PartialEq)]
pub struct CircularSymmetryOutput {
    pub matches: Vec<CircularSymmetryMatch>,
    pub score_range: ScoreRange,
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
    diagnostics: bool,
    heat_map: bool,
    grayscale: bool,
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
    channel: usize,
    histogram: usize,
}

/// Java `Math.round`: round half up (towards positive infinity for ties).
fn java_round(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let rounded = (value + 0.5).floor();
    if rounded >= i32::MAX as f64 {
        i32::MAX
    } else if rounded <= i32::MIN as f64 {
        i32::MIN
    } else {
        rounded as i32
    }
}

/// Java `(int) double`: truncate toward zero, NaN -> 0 and saturated at the
/// integer limits.
fn java_to_int(value: f64) -> i32 {
    if value.is_nan() {
        0
    } else if value >= i32::MAX as f64 {
        i32::MAX
    } else if value <= i32::MIN as f64 {
        i32::MIN
    } else {
        value.trunc() as i32
    }
}

/// Java `(byte) double`: double -> int -> low 8 bits.
fn java_byte(value: f64) -> u8 {
    java_to_int(value) as u8
}

fn empty_output() -> CircularSymmetryOutput {
    CircularSymmetryOutput {
        matches: Vec::new(),
        score_range: ScoreRange::new(),
    }
}

/// Find circles with the greatest circular symmetry and return diagnostics
/// including the `ScoreRange`, modifying `image` when diagnostics or the heat
/// map are enabled.
pub fn find_circular_symmetry_in_place(
    image: &mut RgbImage,
    options: &CircularSymmetryOptions,
) -> CircularSymmetryOutput {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return empty_output();
    }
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
        x_center: java_to_int(center.0),
        y_center: java_to_int(center.1),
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
        diagnostics: options.diagnostics,
        heat_map: options.heat_map,
        grayscale: options.grayscale,
    };
    let mut score_range = ScoreRange::new();
    let circles = find_impl(image, &config, &mut score_range);
    CircularSymmetryOutput {
        matches: circles
            .into_iter()
            .map(|circle| CircularSymmetryMatch {
                x: circle.x,
                y: circle.y,
                diameter: circle.diameter,
                score: circle.score,
            })
            .collect(),
        score_range,
    }
}

/// Find circles with the greatest circular symmetry in the luminance image.
///
/// This compatibility wrapper leaves the source image unchanged. Use
/// [`find_circular_symmetry_in_place`] when diagnostics or a heat map are
/// requested or when the [`ScoreRange`] is needed.
pub fn find_circular_symmetry(
    image: &RgbImage,
    options: &CircularSymmetryOptions,
) -> Vec<CircularSymmetryMatch> {
    let mut copy = image.clone();
    find_circular_symmetry_in_place(&mut copy, options).matches
}

fn find_impl(
    image: &mut RgbImage,
    config: &SearchConfig,
    score_range: &mut ScoreRange,
) -> Vec<InternalCircle> {
    let (width_u32, height_u32) = image.dimensions();
    if width_u32 == 0 || height_u32 == 0 {
        return Vec::new();
    }
    let width = width_u32 as i32;
    let height = height_u32 as i32;
    let width_usize = width as usize;
    let channels = if config.grayscale { 1usize } else { 3usize };

    let outermost = !score_range.final_score.is_finite();

    let min_diameter = (config.min_diameter | 1).max(3);
    let max_diameter = (config.max_diameter | 1).max(min_diameter.saturating_add(4));
    let super_sampling = config.super_sampling.clamp(0, 16);
    let ring_step_limit = ((max_diameter - min_diameter) / 4).min(min_diameter / 2);
    let sub_sampling_eff = config.sub_sampling.min(ring_step_limit).max(1);

    let r_search = config.search_diameter / 2 + 1;
    let r_search_sq = i64::from(r_search) * i64::from(r_search);
    let r = max_diameter / 2;
    let r0 = min_diameter / 2 - 1;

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
    let show_diagnostics = (config.diagnostics || config.heat_map) && offsets.len() == 1;
    let mut score_map = Vec::new();
    let mut radius_map = Vec::new();
    let mut x_offset_map = Vec::new();
    let mut y_offset_map = Vec::new();
    if show_diagnostics || config.max_target_count > 1 {
        score_map = vec![f64::NEG_INFINITY; map_len];
        radius_map = vec![0i32; map_len];
        x_offset_map = vec![0.0f64; map_len];
        y_offset_map = vec![0.0f64; map_len];
        // Java resets the final score so it reflects the last pass' maximum.
        score_range.final_score = 0.0;
    }

    let r_dim_i = (r - r0 + 1) / sub_sampling_eff;
    if r_dim_i <= 0 {
        return Vec::new();
    }
    let r_dim = r_dim_i as usize;
    let angle_dim = config.symmetry_score.angular_bins();
    let angle_mask = (angle_dim - 1) as i32;
    let fa = angle_dim as f64 / (std::f64::consts::PI * 2.0);
    let histogram_dim = angle_dim * r_dim * channels;

    // Snapshot the current image pixels, like Java does for each recursive
    // invocation (diagnostic overlays from deeper calls may be visible here).
    let mut pixels: Vec<u8> = Vec::with_capacity(width_usize * height as usize * channels);
    if channels == 3 {
        for pixel in image.pixels() {
            let [red, green, blue] = pixel.0;
            // Java/OpenCV channel order is BGR.
            pixels.push(blue);
            pixels.push(green);
            pixels.push(red);
        }
    } else {
        for pixel in image.pixels() {
            pixels.push(pixel.0[0]);
        }
    }

    let ring_radii: Vec<i32> = (0..r_dim)
        .map(|index| r0 + (index as i32) * sub_sampling_eff)
        .collect();

    let mut samples: Vec<Sample> = Vec::new();
    let mut histogram_n: Vec<i64> = vec![0; histogram_dim];
    let mut histogram_factor: Vec<f64> = vec![0.0; histogram_dim];
    let mut histogram_sum: Vec<i64> = vec![0; histogram_dim];
    let mut histogram_sum_sq: Vec<i64> = vec![0; histogram_dim];
    let mut segment_values = [0.0f64; 16];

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
                    if idx_r >= 0 && idx_r < r_dim_i {
                        let idx_angle = if angle_mask == 0 {
                            0
                        } else {
                            let angle = dy.atan2(dx);
                            java_round(angle * fa) & angle_mask
                        };
                        let histogram_base = (idx_r as usize * angle_dim
                            + (idx_angle & angle_mask) as usize)
                            * channels;
                        for channel in 0..channels {
                            let histogram = histogram_base + channel;
                            histogram_n[histogram] += 1;
                            samples.push(Sample {
                                dx: x + r,
                                dy: y + r,
                                channel,
                                histogram,
                            });
                        }
                    }
                    x += sub_sampling_eff;
                }
                y += sub_sampling_eff;
            }
            for (factor, &count) in histogram_factor.iter_mut().zip(histogram_n.iter()) {
                *factor = if count > 0 { 1.0 / count as f64 } else { 0.0 };
            }

            // Iterate through all candidate centers inside the search disc.
            let mut yi = 0i32;
            while yi < h_search_range {
                let yis = (yi / sub_sampling_eff) as usize;
                let mut xi = 0i32;
                while xi < w_search_range {
                    let dx_search = i64::from(xi) - x_search;
                    let dy_search = i64::from(yi) - y_search;
                    if dx_search * dx_search + dy_search * dy_search <= r_search_sq {
                        histogram_sum.fill(0);
                        histogram_sum_sq.fill(0);
                        let origin =
                            ((y0i + yi) as usize * width_usize + (x0i + xi) as usize) * channels;
                        for sample in &samples {
                            let pixel_index = origin
                                + sample.dy as usize * width_usize * channels
                                + sample.dx as usize * channels
                                + sample.channel;
                            if let Some(&value) = pixels.get(pixel_index) {
                                let value = i64::from(value);
                                histogram_sum[sample.histogram] += value;
                                histogram_sum_sq[sample.histogram] += value * value;
                            }
                        }

                        let mut contrast_best = f64::NEG_INFINITY;
                        let mut ri_contrast_best = 0i32;
                        let mut variance_ring = 0.0f64;
                        let mut sum_across = [0.0f64; 3];
                        let mut sum_sq_across = [0.0f64; 3];
                        let mut last_avg = [0.0f64; 3];
                        let mut n_across = [0i64; 3];
                        for (idx_r, &ring_radius) in ring_radii.iter().enumerate() {
                            let mut contrast = 0.0f64;
                            for channel in 0..channels {
                                let mut sum_ring = 0.0f64;
                                let mut sum_sq_ring = 0.0f64;
                                let mut n_ring = 0i64;
                                match config.symmetry_score {
                                    SymmetryScore::OverallVarianceVsRingVarianceSum => {
                                        let histogram = (idx_r * angle_dim) * channels + channel;
                                        sum_ring = histogram_sum[histogram] as f64;
                                        sum_sq_ring = histogram_sum_sq[histogram] as f64;
                                        n_ring = histogram_n[histogram];
                                        let variance =
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                        variance_ring += variance;
                                        sum_across[channel] += sum_ring;
                                        sum_sq_across[channel] += sum_sq_ring;
                                    }
                                    SymmetryScore::RingAvgeragesVarianceVsRingVarianceSum => {
                                        for idx_angle in 0..angle_dim {
                                            let histogram = (idx_r * angle_dim + idx_angle)
                                                * channels
                                                + channel;
                                            let n = histogram_n[histogram] as f64;
                                            let segment_avg = histogram_sum[histogram] as f64
                                                * histogram_factor[histogram];
                                            let segment_avg_sq = segment_avg * segment_avg;
                                            sum_ring += histogram_sum[histogram] as f64;
                                            sum_sq_ring += histogram_sum_sq[histogram] as f64;
                                            sum_sq_across[channel] += segment_avg_sq * n;
                                            n_ring += histogram_n[histogram];
                                        }
                                        sum_across[channel] += sum_ring;
                                        let variance =
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                        variance_ring += variance;
                                    }
                                    SymmetryScore::RingMedianVarianceVsRingVarianceSum => {
                                        let mut slot_angle = 0usize;
                                        for idx_angle in 0..angle_dim {
                                            let histogram = (idx_r * angle_dim + idx_angle)
                                                * channels
                                                + channel;
                                            let n = histogram_n[histogram];
                                            if n > 0 {
                                                let segment_avg = histogram_sum[histogram] as f64
                                                    * histogram_factor[histogram];
                                                segment_values[slot_angle] = segment_avg;
                                                slot_angle += 1;
                                                sum_ring += histogram_sum[histogram] as f64;
                                                sum_sq_ring += histogram_sum_sq[histogram] as f64;
                                                n_ring += n;
                                            }
                                        }
                                        segment_values[..slot_angle].sort_by(f64::total_cmp);
                                        let median = if slot_angle == 0 {
                                            (segment_values[0] + segment_values[0]) * 0.5
                                        } else {
                                            let lower = (slot_angle / 2).saturating_sub(1);
                                            (segment_values[lower] + segment_values[slot_angle / 2])
                                                * 0.5
                                        };
                                        sum_across[channel] += median * n_ring as f64;
                                        sum_sq_across[channel] += median * median * n_ring as f64;
                                        let variance =
                                            sum_sq_ring - sum_ring * sum_ring / n_ring as f64;
                                        variance_ring += variance;
                                    }
                                }
                                n_across[channel] += n_ring;
                                let avg1 = sum_ring / n_ring as f64;
                                let difference = last_avg[channel] - avg1;
                                contrast += difference * difference;
                                last_avg[channel] = avg1;
                            }
                            if ring_radius * 2 >= min_diameter && contrast_best < contrast {
                                contrast_best = contrast;
                                ri_contrast_best = ring_radius;
                            }
                        }
                        let mut variance_across = 0.0f64;
                        for channel in 0..channels {
                            variance_across += sum_sq_across[channel]
                                - sum_across[channel] * sum_across[channel]
                                    / n_across[channel] as f64;
                        }
                        let score = (variance_across + DIV0_GUARD) / (variance_ring + DIV0_GUARD);
                        score_range.add(score);
                        if score_best < score {
                            score_best = score;
                            x_best = f64::from(xi + x0i + r) + 0.5 + x_offset;
                            y_best = f64::from(yi + y0i + r) + 0.5 + y_offset;
                            r_contrast_best = ri_contrast_best;
                        }
                        if !score_map.is_empty() {
                            let xis = (xi / sub_sampling_eff) as usize;
                            let map_index = yis * w_map + xis;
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
                                x: xis as f64 * f64::from(sub_sampling_eff)
                                    + f64::from(x0i + r)
                                    + 0.5
                                    + x_offset_map[map_index],
                                y: yis as f64 * f64::from(sub_sampling_eff)
                                    + f64::from(y0i + r)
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
                        x_center: java_to_int(local_best.x),
                        y_center: java_to_int(local_best.y),
                        search_diameter: local_search_range,
                        search_width: local_search_range,
                        search_height: local_search_range,
                        max_target_count: 1,
                        sub_sampling: sub_sampling_eff / ITERATION_DIVISION,
                        ..*config
                    };
                    let local_ret = find_impl(image, &local, score_range);
                    if let Some(first) = local_ret.first() {
                        filtered.push(*first);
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
            x_center: java_to_int(x_best),
            y_center: java_to_int(y_best),
            search_diameter: local_search_range,
            search_width: local_search_range,
            search_height: local_search_range,
            max_target_count: 1,
            sub_sampling: sub_sampling_eff / ITERATION_DIVISION,
            ..*config
        };
        circles = find_impl(image, &local, score_range);
    }

    if show_diagnostics {
        paint_diagnostics(
            image,
            config,
            score_range,
            outermost,
            channels,
            sub_sampling_eff,
            w_search_range,
            h_search_range,
            x0i,
            y0i,
            r,
            w_map,
            &score_map,
            x_best,
            y_best,
            &circles,
        );
    }
    circles
}

#[allow(clippy::too_many_arguments)]
fn paint_diagnostics(
    image: &mut RgbImage,
    config: &SearchConfig,
    score_range: &ScoreRange,
    outermost: bool,
    channels: usize,
    sub_sampling_eff: i32,
    w_search_range: i32,
    h_search_range: i32,
    x0: i32,
    y0: i32,
    r: i32,
    w_map: usize,
    score_map: &[f64],
    x_best: f64,
    y_best: f64,
    ret: &[InternalCircle],
) {
    let heat_max = score_range.score_heat(score_range.max_score);
    let heat_min = score_range.score_heat(score_range.min_score);
    let rscale = 1.0 / (heat_max - heat_min);
    let scale = 255.0 * channels as f64 * rscale;
    let width = image.width() as i64;
    let height = image.height() as i64;
    let min_diameter = (config.min_diameter | 1).max(3);
    let max_diameter = (config.max_diameter | 1).max(min_diameter.saturating_add(4));

    let start_y = -sub_sampling_eff / 2;
    let end_y = h_search_range - sub_sampling_eff / 2;
    let start_x = -sub_sampling_eff / 2;
    let end_x = w_search_range - sub_sampling_eff / 2;
    for yi in start_y..end_y {
        for xi in start_x..end_x {
            let xis = (xi + sub_sampling_eff / 2) / sub_sampling_eff;
            let yis = (yi + sub_sampling_eff / 2) / sub_sampling_eff;
            if xis < 0 || yis < 0 {
                continue;
            }
            let map_index = yis as usize * w_map + xis as usize;
            let Some(&s) = score_map.get(map_index) else {
                continue;
            };
            if s.is_nan() || s <= 0.0 {
                continue;
            }
            let col = xi + x0 + r;
            let row = yi + y0 + r;
            let dx2 = f64::from(col) - x_best;
            let dy2 = f64::from(row) - y_best;
            let distance2 = java_round((dx2 * dx2 + dy2 * dy2).sqrt());
            // Put the heat-map/indicator pixel back, but only if outside the
            // local search range.
            if !(sub_sampling_eff == 1 || distance2 >= sub_sampling_eff * ITERATION_RADIUS / 2) {
                continue;
            }
            let mut heat = score_range.score_heat(s);
            if !heat.is_finite() {
                heat = score_range.score_heat(score_range.min_score);
            }
            heat -= heat_min;
            let score = heat * scale;
            // Determine if this pixel coordinate is part of the indicator
            // (cross-hairs and diameter).
            let mut indicate = 0.0f64;
            if outermost && config.diagnostics {
                if ret.is_empty() {
                    // No results: show the nominal circle size in the center.
                    let dx = f64::from(col - config.x_center) + 0.501;
                    let dy = f64::from(row - config.y_center) + 0.501;
                    let distance = (dx * dx + dy * dy).sqrt();
                    let nominal_diameter = f64::from((max_diameter + min_diameter) / 4);
                    indicate = 1.0 - (distance - nominal_diameter).abs();
                    if indicate > 0.0 {
                        // dashed circle
                        if (java_to_int((dy.atan2(dx) / std::f64::consts::PI * 12.0) + 12.0) & 1)
                            == 0
                        {
                            indicate = 0.0;
                        }
                    }
                } else {
                    for circle in ret {
                        let dx = f64::from(col) - circle.x + 0.501;
                        let dy = f64::from(row) - circle.y + 0.501;
                        let distance = (dx * dx + dy * dy).sqrt();
                        if distance < circle.diameter {
                            indicate = 1.0
                                - (distance - circle.diameter / 2.0)
                                    .abs()
                                    .min(dx.abs())
                                    .min(dy.abs());
                            if indicate > 0.0 {
                                break;
                            }
                        }
                    }
                }
            }
            // Overlay the score as a heat-map, alpha-blended with the image.
            let mut alpha = (heat * rscale).powf(3.0);
            let mut alpha_compl = 1.0 - alpha;
            if channels == 3 {
                let mut red = 0i32;
                let mut green = 0i32;
                let mut blue = 0i32;
                if indicate > 0.0 {
                    if ret.is_empty() {
                        red = 255;
                        green = 0;
                        blue = 0;
                    } else {
                        red = 0;
                        green = 255;
                        blue = 0;
                    }
                    alpha = indicate;
                    alpha_compl = 1.0 - alpha;
                } else if score <= 255.0 {
                    blue = java_to_int(score);
                } else if score <= 255.0 + 255.0 {
                    blue = java_to_int(255.0 + 255.0 - score);
                    red = java_to_int(score - 255.0);
                } else {
                    red = 255;
                    green = java_to_int(score - 255.0 - 255.0);
                }
                if (indicate > 0.0 || config.heat_map)
                    && col >= 0
                    && row >= 0
                    && i64::from(col) < width
                    && i64::from(row) < height
                {
                    let old = image.get_pixel(col as u32, row as u32).0;
                    let red_out =
                        java_byte(alpha * f64::from(red) + alpha_compl * f64::from(old[0]));
                    let green_out =
                        java_byte(alpha * f64::from(green) + alpha_compl * f64::from(old[1]));
                    let blue_out =
                        java_byte(alpha * f64::from(blue) + alpha_compl * f64::from(old[2]));
                    *image.get_pixel_mut(col as u32, row as u32) =
                        Rgb([red_out, green_out, blue_out]);
                }
            } else {
                if col < 0 || row < 0 || i64::from(col) >= width || i64::from(row) >= height {
                    continue;
                }
                let old = image.get_pixel(col as u32, row as u32).0[0];
                let value = if indicate > 0.0 {
                    255u8
                } else {
                    java_byte(alpha * score + alpha_compl * f64::from(old))
                };
                *image.get_pixel_mut(col as u32, row as u32) = Rgb([value, value, value]);
            }
        }
    }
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

    #[test]
    fn score_range_tracks_positive_scores_and_heat_values() {
        let empty = ScoreRange::new();
        assert!(empty.score_heat(1.0).is_nan());
        assert_eq!(empty.count(), 0);
        assert_eq!(empty.min_score, f64::INFINITY);
        assert_eq!(empty.max_score, f64::NEG_INFINITY);
        assert_eq!(empty.final_score, f64::NEG_INFINITY);

        let mut range = ScoreRange::new();
        range.add(0.0);
        range.add(-1.0);
        assert_eq!(range.count(), 0);
        range.add(1.0);
        range.add(3.0);
        range.add(2.0);
        assert_eq!(range.count(), 3);
        assert_eq!(range.min_score, 1.0);
        assert_eq!(range.max_score, 3.0);
        assert_eq!(range.final_score, 3.0);
        let high = range.score_heat(3.0);
        let low = range.score_heat(1.0);
        assert!(high > low, "{high} <= {low}");
        assert!((high - 1.0).abs() < 1e-12, "{high}");
        assert!(low.abs() < 1e-12, "{low}");
    }

    #[test]
    fn in_place_output_reports_score_range_and_heat_map_modifies_image() {
        let source = disks_image(161, 161, &[(44.0, 80.0, 14.0), (116.0, 80.0, 14.0)]);
        let options = CircularSymmetryOptions {
            min_diameter: 8,
            max_diameter: 48,
            max_distance: 55,
            max_target_count: 2,
            sub_sampling: 4,
            corr_symmetry: 0.0,
            heat_map: true,
            ..Default::default()
        };
        let mut image = source.clone();
        let output = find_circular_symmetry_in_place(&mut image, &options);
        assert_eq!(output.matches.len(), 2, "{:?}", output.matches);
        assert!(output.score_range.max_score > output.score_range.min_score);
        assert!(output.score_range.final_score > 0.0);
        assert!(output.score_range.count() > 2);
        assert_ne!(image.as_raw(), source.as_raw());

        let mut diagnostic_image = source.clone();
        let diagnostic_options = CircularSymmetryOptions {
            heat_map: false,
            diagnostics: true,
            ..options
        };
        let output = find_circular_symmetry_in_place(&mut diagnostic_image, &diagnostic_options);
        assert_eq!(output.matches.len(), 2, "{:?}", output.matches);
        assert_ne!(diagnostic_image.as_raw(), source.as_raw());
    }

    #[test]
    fn grayscale_mode_matches_color_mode_for_replicated_gray_image() {
        let gray = RgbImage::from_fn(129, 129, |x, y| {
            let value = if (f64::from(x) - 64.0).hypot(f64::from(y) - 64.0) <= 20.0 {
                255
            } else {
                0
            };
            Rgb([value, value, value])
        });
        let color_options = CircularSymmetryOptions {
            min_diameter: 10,
            max_diameter: 60,
            max_distance: 6,
            sub_sampling: 4,
            ..Default::default()
        };
        let gray_options = CircularSymmetryOptions {
            grayscale: true,
            ..color_options.clone()
        };
        let color = find_circular_symmetry(&gray, &color_options);
        let mut gray_image = gray;
        let gray_result = find_circular_symmetry_in_place(&mut gray_image, &gray_options);
        assert_eq!(gray_result.matches.len(), color.len());
        assert_eq!(gray_result.matches.len(), 1);
        assert!(
            (gray_result.matches[0].x - color[0].x).abs() < 1e-9
                && (gray_result.matches[0].y - color[0].y).abs() < 1e-9,
            "{:?} vs {:?}",
            gray_result.matches[0],
            color[0]
        );
    }
}
