//! Pure-Rust port of the OCR stage `org.openpnp.vision.pipeline.stages.SimpleOcr`
//! and its helpers from `org.openpnp.util.OcrUtils`.
//!
//! The port keeps the Java algorithm: each character of the alphabet is
//! rasterized from a font into a white template with black text, matched
//! against the working image with normalized correlation
//! (`TM_CCOEFF_NORMED`), harvested with the overlap/continuity heuristics and
//! composed into lines. Fonts are resolved by family name from the system font
//! directories, falling back to the bundled Atkinson Hyperlegible Next font
//! when the requested font is not installed. The Java `[Barcode]` pseudo font
//! (ZXing) is not ported and is rejected by the executor with a clear error.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use anyhow::{Context, Result, anyhow, bail, ensure};
use image::{Rgb, RgbImage};

use crate::vision::template_stages::{TemplateScoreMap, match_template_scores};

/// Java `OcrUtils.BARCODE_PSEUDO_FONT`.
pub const BARCODE_PSEUDO_FONT: &str = "[Barcode]";
/// Default alphabet of the Java `SimpleOcr` stage.
pub const DEFAULT_ALPHABET: &str = "0123456789.-+_RCLDQYXJIVAFH%GMKkmuµnp";
/// Default font name of the Java `SimpleOcr` stage.
pub const DEFAULT_FONT_NAME: &str = "Liberation Mono";
/// Name of the font bundled with the Rust port as a last-resort fallback.
pub const BUNDLED_FONT_NAME: &str = "Atkinson Hyperlegible Next";

const BUNDLED_FONT_BYTES: &[u8] = include_bytes!("../desktop/fonts/AtkinsonHyperlegibleNext.ttf");

/// Java `SimpleOcr.OcrModel`: recognized text, character count and total score.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrModel {
    pub text: String,
    pub num_chars: usize,
    pub overall_score: f64,
}

impl OcrModel {
    pub fn new(text: impl Into<String>, num_chars: usize, overall_score: f64) -> Self {
        Self {
            text: text.into(),
            num_chars,
            overall_score,
        }
    }

    /// Average character score, at least `overall_score / 1`.
    pub fn avg_score(&self) -> f64 {
        self.overall_score / self.num_chars.max(1) as f64
    }
}

fn normalize_font_name(name: &str) -> String {
    name.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn bundled_font() -> Result<FontArc> {
    static BUNDLED: OnceLock<Result<FontArc, String>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            FontArc::try_from_slice(BUNDLED_FONT_BYTES)
                .map_err(|error| format!("bundled OCR font is invalid: {error}"))
        })
        .clone()
        .map_err(anyhow::Error::msg)
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        if let Some(windir) = std::env::var_os("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            dirs.push(home.join(".fonts"));
            dirs.push(home.join(".local").join("share").join("fonts"));
            dirs.push(home.join("Library").join("Fonts"));
        }
        dirs.push(PathBuf::from("/Library/Fonts"));
        dirs.push(PathBuf::from("/System/Library/Fonts"));
    }
    dirs
}

fn font_rank(stem: &str, requested: &str) -> Option<u8> {
    if stem == requested {
        return Some(0);
    }
    if stem == format!("{requested}regular") || stem == format!("{requested}normal") {
        return Some(1);
    }
    if let Some(rest) = stem.strip_prefix(requested) {
        let lower = rest.to_ascii_lowercase();
        let flagged = [
            "bold", "italic", "oblique", "light", "black", "thin", "medium",
        ]
        .iter()
        .any(|flag| lower.contains(flag));
        return Some(if flagged { 3 } else { 2 });
    }
    None
}

fn collect_font_candidates(
    directory: &Path,
    depth: usize,
    requested: &str,
    output: &mut Vec<(u8, PathBuf)>,
) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 3 {
                collect_font_candidates(&path, depth + 1, requested, output);
            }
            continue;
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(extension.as_deref(), Some("ttf" | "otf")) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        let normalized = normalize_font_name(stem);
        if let Some(rank) = font_rank(&normalized, requested) {
            output.push((rank, path));
        }
    }
}

/// Load the font for a `SimpleOcr` font name.
///
/// A direct path to a `.ttf`/`.otf` file is accepted. Otherwise the system
/// font directories are searched for a file whose normalized name matches the
/// requested family (for example `Liberation Mono` finds
/// `LiberationMono-Regular.ttf`). The bundled Atkinson Hyperlegible Next font
/// is used when the requested family is not installed; Java's logical font
/// fallback is approximated by this bundled proportional font.
pub fn load_font(font_name: &str) -> Result<FontArc> {
    let requested = font_name.trim();
    ensure!(!requested.is_empty(), "font name is empty");
    let path = Path::new(requested);
    if path.is_file() {
        let bytes =
            fs::read(path).with_context(|| format!("reading OCR font file {}", path.display()))?;
        return FontArc::try_from_vec(bytes)
            .map_err(|error| anyhow!("invalid OCR font file {}: {error}", path.display()));
    }
    let normalized = normalize_font_name(requested);
    ensure!(
        !normalized.is_empty(),
        "font name {font_name:?} has no usable letters"
    );
    if normalized == normalize_font_name(BUNDLED_FONT_NAME) {
        return bundled_font();
    }
    let mut candidates = Vec::new();
    for directory in system_font_dirs() {
        collect_font_candidates(&directory, 0, &normalized, &mut candidates);
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    for (_, candidate) in candidates {
        let Ok(bytes) = fs::read(&candidate) else {
            continue;
        };
        if let Ok(font) = FontArc::try_from_vec(bytes) {
            return Ok(font);
        }
    }
    bundled_font()
}

/// One loaded OCR font at a fixed pixel height.
#[derive(Clone)]
pub struct OcrFont {
    font: FontArc,
    scale: PxScale,
    ascent: i32,
    descent: i32,
}

impl OcrFont {
    /// Load `font_name` at a pixel font height (the Java `Font` size in pixels).
    pub fn load(font_name: &str, pixel_height: u32) -> Result<Self> {
        ensure!(pixel_height > 0, "OCR font pixel height must be positive");
        let font = load_font(font_name)?;
        // Java `new Font(name, PLAIN, size)` uses `size` as the em height in
        // pixels. `ab_glyph`'s PxScale instead selects the line height
        // (ascent - descent), so convert through the font's unscaled metrics.
        let units_per_em = font
            .units_per_em()
            .filter(|value| *value > 0.0)
            .unwrap_or_else(|| font.height_unscaled().max(1.0));
        let scale = PxScale::from(pixel_height as f32 * font.height_unscaled() / units_per_em);
        let scaled = font.as_scaled(scale);
        // Java FontMetrics rounds ascent and descent to whole pixels.
        let ascent = scaled.ascent().round().max(0.0) as i32;
        let descent = (-scaled.descent()).round().max(0.0) as i32;
        Ok(Self {
            font,
            scale,
            ascent,
            descent,
        })
    }

    /// Integer pixels from the top of the line to the baseline (font ascent).
    pub fn ascent(&self) -> i32 {
        self.ascent
    }

    /// Integer template/line height (font ascent + descent).
    pub fn line_height(&self) -> u32 {
        (self.ascent + self.descent).max(0) as u32
    }

    /// Integer advance width of one character in pixels (at least 1).
    pub fn char_width(&self, ch: char) -> u32 {
        let scaled = self.font.as_scaled(self.scale);
        let advance = scaled.h_advance(self.font.glyph_id(ch));
        advance.round().max(1.0) as u32
    }

    /// Total advance width of a single text line in pixels (at least 1).
    pub fn text_width(&self, text: &str) -> u32 {
        text.chars()
            .map(|ch| self.char_width(ch))
            .sum::<u32>()
            .max(1)
    }

    fn glyph_coverage(
        &self,
        ch: char,
        pen_x: f32,
        baseline_y: f32,
        width: u32,
        height: u32,
    ) -> Vec<f32> {
        let mut coverage = vec![0.0f32; (width as usize) * (height as usize)];
        let glyph = self
            .font
            .glyph_id(ch)
            .with_scale_and_position(self.scale, point(pen_x, baseline_y));
        let Some(outlined) = self.font.outline_glyph(glyph) else {
            return coverage;
        };
        let bounds = outlined.px_bounds();
        let origin_x = bounds.min.x.round() as i32;
        let origin_y = bounds.min.y.round() as i32;
        outlined.draw(|gx, gy, value| {
            let px = origin_x + gx as i32;
            let py = origin_y + gy as i32;
            if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
                let index = (py as u32 * width + px as u32) as usize;
                coverage[index] = coverage[index].max(value.clamp(0.0, 1.0));
            }
        });
        coverage
    }

    /// White template image with the black character, like Java `SimpleOcr`.
    pub fn template(&self, ch: char) -> RgbImage {
        let width = self.char_width(ch);
        let height = self.line_height().max(1);
        let coverage = self.glyph_coverage(ch, 0.0, self.ascent as f32, width, height);
        RgbImage::from_fn(width, height, |x, y| {
            let value = coverage[(y * width + x) as usize];
            let gray = (255.0 * (1.0 - value)).round().clamp(0.0, 255.0) as u8;
            Rgb([gray, gray, gray])
        })
    }

    /// Draw one glyph onto `image`, blending `color` with `alpha` coverage.
    pub fn draw_glyph(
        &self,
        image: &mut RgbImage,
        pen_x: i32,
        baseline_y: i32,
        ch: char,
        color: [u8; 3],
        alpha: f32,
    ) {
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let glyph = self
            .font
            .glyph_id(ch)
            .with_scale_and_position(self.scale, point(pen_x as f32, baseline_y as f32));
        let Some(outlined) = self.font.outline_glyph(glyph) else {
            return;
        };
        let bounds = outlined.px_bounds();
        let origin_x = bounds.min.x.round() as i32;
        let origin_y = bounds.min.y.round() as i32;
        let (width, height) = image.dimensions();
        outlined.draw(|gx, gy, value| {
            let px = origin_x + gx as i32;
            let py = origin_y + gy as i32;
            if px < 0 || py < 0 || px as u32 >= width || py as u32 >= height {
                return;
            }
            let coverage = value.clamp(0.0, 1.0) * alpha;
            if coverage <= 0.0 {
                return;
            }
            let pixel = image.get_pixel_mut(px as u32, py as u32);
            for (channel, target) in color.iter().enumerate() {
                let source = f32::from(pixel.0[channel]);
                pixel.0[channel] = (source * (1.0 - coverage) + f32::from(*target) * coverage)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        });
    }

    /// Draw one text line with its baseline at `baseline_y`.
    pub fn draw_text(
        &self,
        image: &mut RgbImage,
        x: i32,
        baseline_y: i32,
        text: &str,
        color: [u8; 3],
        alpha: f32,
    ) {
        let mut pen_x = x;
        for ch in text.chars() {
            self.draw_glyph(image, pen_x, baseline_y, ch, color, alpha);
            pen_x += self.char_width(ch) as i32;
        }
    }
}

/// Render single- or multi-line text into a new image.
///
/// Each line starts at the top of the previous line with the font's integer
/// line height. This uses the same rasterizer as the OCR templates, so tests
/// and overlays produce identical glyph pixels.
pub fn render_text(
    font_name: &str,
    pixel_height: u32,
    text: &str,
    foreground: [u8; 3],
    background: [u8; 3],
) -> Result<RgbImage> {
    let font = OcrFont::load(font_name, pixel_height)?;
    let lines: Vec<&str> = text.split('\n').collect();
    let width = lines
        .iter()
        .map(|line| font.text_width(line))
        .max()
        .unwrap_or(1)
        .max(1);
    let line_height = font.line_height().max(1);
    let height = line_height * lines.len().max(1) as u32;
    let mut image = RgbImage::from_pixel(width, height, Rgb(background));
    for (index, line) in lines.iter().enumerate() {
        let baseline = (index as u32 * line_height) as i32 + font.ascent();
        font.draw_text(&mut image, 0, baseline, line, foreground, 1.0);
    }
    Ok(image)
}

/// One detected character candidate, matching Java `SimpleOcr.CharacterMatch`.
#[derive(Clone, Copy, Debug)]
pub struct CharacterMatch {
    ch: char,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    score: f64,
    bonus: i32,
    malus: i32,
    excluded: bool,
    char_num: i32,
}

impl CharacterMatch {
    pub fn new(ch: char, x: f64, y: f64, width: f64, height: f64, score: f64) -> Self {
        Self {
            ch,
            x,
            y,
            width,
            height,
            score,
            bonus: 0,
            malus: 0,
            excluded: false,
            char_num: 0,
        }
    }

    pub fn ch(&self) -> char {
        self.ch
    }

    pub fn x(&self) -> f64 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn score(&self) -> f64 {
        self.score
    }

    /// Number assigned while composing lines; `0` when the match was not taken.
    pub fn char_num(&self) -> i32 {
        self.char_num
    }

    pub fn is_excluded(&self) -> bool {
        self.excluded
    }

    /// Bonus/malus weighted score used to exclude overlapping candidates.
    pub fn overall_score(&self) -> f64 {
        self.score + 0.05 * f64::from(self.bonus) - 0.05 * f64::from(self.malus)
    }

    fn tolerance(&self) -> f64 {
        self.height / 10.0 + 1.0
    }

    pub fn overlaps(&self, sibling: &Self) -> bool {
        let tolerance = self.tolerance();
        (sibling.x + tolerance < self.x + self.width)
            && (sibling.x + sibling.width - tolerance > self.x)
            && (sibling.y + tolerance < self.y + self.height)
            && (sibling.y + sibling.height - tolerance > self.y)
    }

    pub fn expands_right(&self, sibling: &Self) -> bool {
        let tolerance = self.tolerance();
        ((sibling.x - self.x).abs() < tolerance && (sibling.y - self.y).abs() < tolerance)
            && sibling.width < self.width
    }

    pub fn expands_left(&self, sibling: &Self) -> bool {
        let tolerance = self.tolerance();
        ((sibling.x + sibling.width - self.x - self.width).abs() < tolerance
            && (sibling.y - self.y).abs() < tolerance)
            && sibling.width < self.width
    }

    pub fn precedes_in_line(&self, sibling: &Self) -> bool {
        let tolerance = self.tolerance();
        (sibling.x - (self.x + self.width)).abs() < tolerance
            && (sibling.y - self.y).abs() < tolerance
    }
}

/// Apply the Java bonus/malus, overlap exclusion and line composition rules.
///
/// `matches` keeps the line-assigned `char_num` values and exclusions so the
/// caller can draw the recognized characters afterwards.
pub fn compose_text(matches: &mut [CharacterMatch]) -> OcrModel {
    let count = matches.len();
    if count > 0 {
        // Go through all matches and bonus/malus each other by overlaps (bad)
        // and continuity on a line (good), exactly like Java SimpleOcr.
        for index in 0..count {
            let current = matches[index];
            let mut first_in_word = true;
            let mut last_in_word = true;
            for sibling_index in 0..count {
                if sibling_index == index {
                    continue;
                }
                let sibling = matches[sibling_index];
                if current.overlaps(&sibling) {
                    matches[sibling_index].malus += 1;
                    if sibling.expands_left(&current) {
                        first_in_word = false;
                    }
                    if sibling.expands_right(&current) {
                        last_in_word = false;
                    }
                } else if current.precedes_in_line(&sibling) {
                    matches[index].bonus += 1;
                    last_in_word = false;
                } else if sibling.precedes_in_line(&current) {
                    matches[index].bonus += 1;
                    first_in_word = false;
                }
            }
            if first_in_word {
                matches[index].bonus += 1;
            }
            if last_in_word {
                matches[index].bonus += 1;
            }
        }

        // Exclude overlaps by overall score, weighing in any bonus/malus.
        for index in 0..count {
            for sibling_index in 0..count {
                if index != sibling_index
                    && matches[index].overlaps(&matches[sibling_index])
                    && matches[index].overall_score() > matches[sibling_index].overall_score()
                {
                    matches[sibling_index].excluded = true;
                }
            }
        }

        // Sort by x (stable like Java Collections.sort).
        matches.sort_by(|left, right| left.x.total_cmp(&right.x));
    }

    let mut text = String::new();
    let mut overall_score = 0.0;
    let mut num_chars = 0usize;
    let template_height = matches.first().map(|matched| matched.height).unwrap_or(0.0);
    let mut prev_line_y: f64 = -1.0;
    loop {
        let mut chars_left = 0usize;
        let mut next_line_y = f64::MAX;
        for matched in matches.iter_mut() {
            if matched.excluded {
                continue;
            }
            if matched.y < prev_line_y {
                // Character off the line grid.
                matched.excluded = true;
            } else {
                chars_left += 1;
                if matched.y < next_line_y {
                    next_line_y = matched.y;
                }
            }
        }
        if chars_left == 0 {
            break;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        // Java computes `height / 4` with integer height, then widens to double.
        let line_tolerance = ((template_height as i64) / 4) as f64;
        let mut prev_char: Option<CharacterMatch> = None;
        for matched in matches.iter_mut() {
            if matched.excluded {
                continue;
            }
            if (matched.y - next_line_y).abs() >= line_tolerance {
                continue;
            }
            if let Some(previous) = prev_char {
                if !previous.precedes_in_line(matched) {
                    // Discontinuity detected: collapse whitespace into one space.
                    text.push(' ');
                }
            }
            text.push(matched.ch);
            num_chars += 1;
            matched.char_num = num_chars as i32;
            matched.excluded = true;
            overall_score += matched.overall_score();
            prev_char = Some(*matched);
            prev_line_y = prev_line_y.max(matched.y + matched.height - line_tolerance);
        }
    }
    OcrModel::new(text, num_chars, overall_score)
}

/// Successful OCR result with the candidate matches kept for overlays.
#[derive(Clone, Debug)]
pub struct RecognizedText {
    pub model: OcrModel,
    pub matches: Vec<CharacterMatch>,
    /// True when the font metrics are unusable (Java "dud" early return).
    pub dud: bool,
}

fn debug_match_map(scores: &TemplateScoreMap) -> RgbImage {
    let minimum = scores
        .scores
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(f64::INFINITY, f64::min);
    let range = scores.max_val - minimum;
    RgbImage::from_fn(scores.width.max(1), scores.height.max(1), |x, y| {
        let value = scores.score(x, y).unwrap_or(0.0);
        let normalized = if range.is_finite() && range > 0.0 {
            ((value - minimum) / range).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let gray = (normalized * 255.0).round() as u8;
        Rgb([gray, gray, gray])
    })
}

fn save_debug_image(directory: &Path, name: &str, image: &RgbImage) -> Result<()> {
    fs::create_dir_all(directory)
        .with_context(|| format!("creating OCR debug directory {}", directory.display()))?;
    let path = directory.join(name);
    image
        .save(&path)
        .with_context(|| format!("writing OCR debug image {}", path.display()))
}

/// Recognize text in `image` with the Java SimpleOcr template-matching rules.
///
/// `pixel_height` is the font size in pixels (`round(scalePt * fontSizePt)`).
/// When `debug_directory` is set, per-character template and match-map images
/// are written there like the Java `debug` property.
pub fn recognize(
    image: &RgbImage,
    font_name: &str,
    pixel_height: u32,
    alphabet: &str,
    threshold: f64,
    debug_directory: Option<&Path>,
) -> Result<RecognizedText> {
    if pixel_height == 0 {
        return Ok(RecognizedText {
            model: OcrModel::new("", 0, 0.0),
            matches: Vec::new(),
            dud: true,
        });
    }
    let font = OcrFont::load(font_name, pixel_height)?;
    let height = font.line_height();
    if height < 5 || height >= image.height() {
        // Dud font/metrics: Java returns an empty model.
        return Ok(RecognizedText {
            model: OcrModel::new("", 0, 0.0),
            matches: Vec::new(),
            dud: true,
        });
    }

    let mut matches = Vec::new();
    for ch in alphabet.chars() {
        if ch == ' ' {
            // Spaces are recognized by discontinuity.
            continue;
        }
        let template = font.template(ch);
        let scores = match_template_scores(image, &template)
            .with_context(|| format!("matching OCR character {ch:?} template"))?;
        let maxima = scores.local_maxima(threshold, scores.max_val);
        if let Some(directory) = debug_directory {
            let tag = if ch.is_alphanumeric() {
                format!("{ch}-")
            } else {
                format!("{}-", ch as u32)
            };
            save_debug_image(directory, &format!("character-{tag}.png"), &template)?;
            save_debug_image(
                directory,
                &format!("match-map-{tag}.png"),
                &debug_match_map(&scores),
            )?;
        }
        for (x, y) in maxima {
            let score = scores.score(x, y).unwrap_or(0.0);
            matches.push(CharacterMatch::new(
                ch,
                f64::from(x),
                f64::from(y),
                f64::from(template.width()),
                f64::from(template.height()),
                score,
            ));
        }
    }
    let model = compose_text(&mut matches);
    Ok(RecognizedText {
        model,
        matches,
        dud: false,
    })
}

/// Java `OcrUtils.getConsolidatedPartsAlphabet` as a pure helper.
///
/// The Java `HashSet` order is unspecified; this port keeps first-seen order
/// for deterministic output and still drops spaces.
pub fn consolidated_parts_alphabet<'a>(
    part_ids: impl IntoIterator<Item = &'a str>,
    stock_alphabet: &str,
) -> String {
    let mut seen = HashSet::new();
    let mut alphabet = String::new();
    for ch in stock_alphabet
        .chars()
        .chain(part_ids.into_iter().flat_map(str::chars))
    {
        if ch != ' ' && seen.insert(ch) {
            alphabet.push(ch);
        }
    }
    alphabet
}

/// Java `OcrUtils.identifyDetectedPart`: match recognized text to a part id.
///
/// Undoes forced line breaks (`"\\\n"`), uses only the first line, cuts at the
/// first space unless a part id itself contains spaces, accepts a direct match
/// or an unambiguous `-<text>` suffix match, and reports ambiguity and missing
/// matches with the feeder name and average score.
pub fn identify_detected_part(
    model: &OcrModel,
    part_ids: &[String],
    feeder_name: &str,
) -> Result<String> {
    let mut text = model.text.replace("\\\n", "");
    if let Some(position) = text.find('\n') {
        text.truncate(position);
    }
    if let Some(position) = text.find(' ') {
        let allow_space = part_ids.iter().any(|part_id| part_id.contains(' '));
        if !allow_space {
            text.truncate(position);
        }
    }
    let mut matched: Option<&String> = None;
    for part_id in part_ids {
        if part_id.as_str() == text {
            matched = Some(part_id);
            break;
        } else if part_id.ends_with(&format!("-{text}")) {
            if let Some(previous) = matched {
                bail!(
                    "OCR part id {text} on feeder {feeder_name} matches multiple parts {previous} and {part_id}"
                );
            }
            matched = Some(part_id);
        }
    }
    match matched {
        Some(part_id) => Ok(part_id.clone()),
        None => bail!(
            "OCR could not identify/find part id on feeder {feeder_name}, OCR detected part id {text} (avg. score={})",
            model.avg_score()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_detected_part_handles_direct_partial_and_errors() {
        let parts = vec!["R-100".to_owned(), "C-200".to_owned(), "X-100".to_owned()];
        let model = OcrModel::new("C-200", 5, 4.5);
        assert_eq!(
            identify_detected_part(&model, &parts, "F1").unwrap(),
            "C-200"
        );
        let partial = OcrModel::new("100", 3, 2.4);
        assert!(identify_detected_part(&partial, &parts, "F1").is_err());
        let unique = vec!["R-100".to_owned(), "C-200".to_owned()];
        let partial = OcrModel::new("200\\\n\nrest", 7, 5.6);
        assert_eq!(
            identify_detected_part(&partial, &unique, "F1").unwrap(),
            "C-200"
        );
        let missing = OcrModel::new("999", 3, 2.0);
        let error = identify_detected_part(&missing, &unique, "F1").unwrap_err();
        assert!(format!("{error:#}").contains("999"));
        assert!(format!("{error:#}").contains("F1"));
    }

    #[test]
    fn consolidated_alphabet_keeps_first_seen_order_and_drops_spaces() {
        let alphabet = consolidated_parts_alphabet(["P 1", "R2"], "AB A");
        assert_eq!(alphabet, "ABP1R2");
    }
}
