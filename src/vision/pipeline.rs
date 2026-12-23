//! Catalog of saved OpenPnP vision pipeline stages.
//!
//! This module ports the configuration side of the Java
//! `org.openpnp.vision.pipeline.stages` classes: stage descriptors, property
//! names/types/defaults, required stage references, and validation. It does
//! not run OpenCV image operations. Saved pipelines that contain custom or
//! future stage classes remain readable and are reported as unknown.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail, ensure};

use crate::model::{CvPipeline, CvStage, PipelineColor, PipelineValue};

const COLOR_CODES: &[&str] = &[
    "Bgr2Gray",
    "Rgb2Gray",
    "Gray2Bgr",
    "Gray2Rgb",
    "Bgr2Hls",
    "Hls2Bgr",
    "Bgr2HlsFull",
    "Hls2BgrFull",
    "Bgr2Hsv",
    "Hsv2Bgr",
    "Bgr2HsvFull",
    "Hsv2BgrFull",
];
const COLOR_SPACES: &[&str] = &["Gray", "Bgr", "Rgb", "Hls", "HlsFull", "Hsv", "HsvFull"];
const ADAPTIVE_METHODS: &[&str] = &["Mean", "Gaussian"];
const RETRIEVAL_MODES: &[&str] = &[
    "ConnectedComponent",
    "External",
    "FloodFill",
    "List",
    "Tree",
];
const APPROXIMATION_METHODS: &[&str] = &["None", "Simple", "Tc89Kcos", "Tc89L1"];
const ROTATED_RECT_ORIENTATIONS: &[&str] = &["Landscape", "Portrait", "SnapToAngle"];
const SYMMETRY_SCORES: &[&str] = &[
    "OverallVarianceVsRingVarianceSum",
    "RingAvgeragesVarianceVsRingVarianceSum",
    "RingMedianVarianceVsRingVarianceSum",
];
const CHANNELS_TO_EQUALIZE: &[&str] = &[
    "First",
    "Second",
    "Third",
    "FirstAndSecond",
    "FirstAndThird",
    "SecondAndThird",
    "All",
];
const LENGTH_UNITS: &[&str] = &["Millimeters", "Inches", "Microns", "Centimeters", "Mils"];
const DRAW_STYLES: &[&str] = &["None", "OverScaledImage", "OverOriginalImage"];

/// How far the Rust port is from executing a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageExecutionSupport {
    /// A Rust executor exists.
    Ported,
    /// The stage is known, but no Rust executor exists yet.
    NotPorted,
    /// Java runs this stage through OpenCV image operations.
    RequiresOpenCv,
    /// Java runs this stage with the BeanShell/Java scripting engine.
    RequiresScripting,
    /// Java needs a connected machine or camera to run this stage.
    RequiresMachine,
}

impl StageExecutionSupport {
    pub fn is_executable(self) -> bool {
        matches!(self, Self::Ported)
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::Ported => "stage execution is ported",
            Self::NotPorted => "stage execution is not ported",
            Self::RequiresOpenCv => {
                "requires OpenCV image processing, which is not linked in this Rust build"
            }
            Self::RequiresScripting => "requires the Java scripting engine, which is not ported",
            Self::RequiresMachine => {
                "requires a connected machine or camera capture pipeline, which is not ported"
            }
        }
    }
}

/// Expected saved XML value type of one stage property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StagePropertyType {
    String,
    Integer,
    Number,
    Boolean,
    Color,
    Enum(&'static [&'static str]),
}

/// Description of one editable property of a stage.
#[derive(Clone, Debug, PartialEq)]
pub struct StagePropertyDescriptor {
    pub name: &'static str,
    pub description: &'static str,
    pub value_type: StagePropertyType,
    pub default: Option<PipelineValue>,
    pub required: bool,
}

/// Reference from one stage to an earlier stage's result or model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageReference {
    pub property: &'static str,
    pub kind: &'static str,
    pub required: bool,
}

/// Saved Java pipeline stage and its supported configuration surface.
#[derive(Clone, Debug, PartialEq)]
pub struct StageDescriptor {
    pub class_name: &'static str,
    pub category: Option<&'static str>,
    pub description: &'static str,
    pub properties: Vec<StagePropertyDescriptor>,
    pub references: Vec<StageReference>,
    pub execution: StageExecutionSupport,
}

impl StageDescriptor {
    pub fn short_name(&self) -> &'static str {
        self.class_name
            .rsplit('.')
            .next()
            .unwrap_or(self.class_name)
    }

    pub fn property(&self, name: &str) -> Option<&StagePropertyDescriptor> {
        self.properties
            .iter()
            .find(|property| property.name == name)
            .or_else(|| {
                let canonical = canonical_property_name(name);
                self.properties
                    .iter()
                    .find(|property| canonical_property_name(property.name) == canonical)
            })
    }

    pub fn is_executable(&self) -> bool {
        self.execution.is_executable()
    }
}

/// Result of validating a saved pipeline against the stage catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineValidationReport {
    pub known_stages: usize,
    pub unknown_stages: Vec<String>,
    pub warnings: Vec<String>,
}

/// One stage that cannot execute in the Rust port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageExecutionIssue {
    pub stage: String,
    pub class_name: String,
    pub support: StageExecutionSupport,
    pub reason: String,
}

/// Execution readiness of all stages in a pipeline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineExecutionSummary {
    pub total_stages: usize,
    pub executable_stages: usize,
    pub unknown_stages: Vec<String>,
    pub unsupported_stages: Vec<StageExecutionIssue>,
}

impl PipelineExecutionSummary {
    pub fn is_fully_executable(&self) -> bool {
        self.unsupported_stages.is_empty()
    }

    /// Human-readable summary that lists each stage that cannot run yet.
    pub fn describe(&self) -> String {
        if self.total_stages == 0 {
            return "pipeline has no stages".to_owned();
        }
        if self.unsupported_stages.is_empty() {
            return format!("all {} stage(s) can execute in Rust", self.total_stages);
        }
        let mut text = format!(
            "{} of {} stage(s) cannot execute in Rust",
            self.unsupported_stages.len(),
            self.total_stages
        );
        for issue in &self.unsupported_stages {
            let _ = write!(
                text,
                "; {} ({}): {}",
                issue.stage,
                short_stage_name(&issue.class_name),
                issue.reason
            );
        }
        text
    }
}

/// All stage descriptors known to the Rust catalog.
pub fn stage_catalog() -> &'static [StageDescriptor] {
    static CATALOG: OnceLock<Vec<StageDescriptor>> = OnceLock::new();
    CATALOG.get_or_init(build_catalog)
}

/// Look up a stage by fully qualified Java class name or short class name.
pub fn stage_descriptor(class_name: &str) -> Option<&'static StageDescriptor> {
    let short = short_stage_name(class_name);
    stage_catalog()
        .iter()
        .find(|descriptor| descriptor.class_name == class_name || descriptor.short_name() == short)
}

/// Fill missing properties with their saved Java defaults.
///
/// Unknown custom stage classes and properties are left untouched. Returns
/// `true` when at least one property was added.
pub fn apply_stage_defaults(stage: &mut CvStage) -> Result<bool> {
    let Some(descriptor) = stage_descriptor(&stage.class_name) else {
        return Ok(false);
    };
    let mut changed = false;
    for property in &descriptor.properties {
        let Some(default) = &property.default else {
            continue;
        };
        if stage_property(stage, property.name).is_none() {
            stage.set_property(property.name, default.clone())?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Apply defaults to every known stage in a pipeline. Returns the number of
/// stages that changed.
pub fn apply_pipeline_defaults(pipeline: &mut CvPipeline) -> Result<usize> {
    let mut changed = 0;
    for stage in &mut pipeline.stages {
        if apply_stage_defaults(stage)? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Validate a saved pipeline against known stage descriptors.
///
/// Structural XML/model errors fail. Unknown stage classes and unknown
/// properties of known stages are tolerated and recorded so newer configs stay
/// readable.
pub fn validate_pipeline(pipeline: &CvPipeline) -> Result<PipelineValidationReport> {
    pipeline.validate()?;
    let mut report = PipelineValidationReport::default();
    let mut earlier = HashSet::new();
    for stage in &pipeline.stages {
        let Some(descriptor) = stage_descriptor(&stage.class_name) else {
            report.unknown_stages.push(stage.name.clone());
            earlier.insert(stage.name.as_str());
            continue;
        };
        report.known_stages += 1;
        validate_stage_properties(stage, descriptor)?;
        validate_stage_references(stage, descriptor, &earlier)?;
        for property in &stage.properties {
            if descriptor.property(&property.name).is_none() {
                report.warnings.push(format!(
                    "stage {} ({}): unknown property {:?} was preserved",
                    stage.name,
                    descriptor.short_name(),
                    property.name
                ));
            }
        }
        earlier.insert(stage.name.as_str());
    }
    Ok(report)
}

/// Summarize which pipeline stages cannot execute in the Rust port.
pub fn execution_summary(pipeline: &CvPipeline) -> PipelineExecutionSummary {
    let mut summary = PipelineExecutionSummary {
        total_stages: pipeline.stages.len(),
        ..PipelineExecutionSummary::default()
    };
    for stage in &pipeline.stages {
        match stage_descriptor(&stage.class_name) {
            Some(descriptor) if descriptor.is_executable() => {
                summary.executable_stages += 1;
            }
            Some(descriptor) => summary.unsupported_stages.push(StageExecutionIssue {
                stage: stage.name.clone(),
                class_name: stage.class_name.clone(),
                support: descriptor.execution,
                reason: descriptor.execution.reason().to_owned(),
            }),
            None => {
                summary.unknown_stages.push(stage.name.clone());
                summary.unsupported_stages.push(StageExecutionIssue {
                    stage: stage.name.clone(),
                    class_name: stage.class_name.clone(),
                    support: StageExecutionSupport::NotPorted,
                    reason: "unknown stage class; a custom Rust executor is required".to_owned(),
                });
            }
        }
    }
    summary
}

/// Readable execution status for a saved pipeline.
pub fn pipeline_execution_summary(pipeline: &CvPipeline) -> String {
    execution_summary(pipeline).describe()
}

fn short_stage_name(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn canonical_property_name(name: &str) -> String {
    name.chars()
        .filter(|character| !matches!(character, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn stage_property<'a>(
    stage: &'a CvStage,
    name: &str,
) -> Option<&'a crate::model::PipelineProperty> {
    stage.property(name).or_else(|| {
        let canonical = canonical_property_name(name);
        stage
            .properties
            .iter()
            .find(|property| canonical_property_name(&property.name) == canonical)
    })
}

fn validate_stage_properties(stage: &CvStage, descriptor: &StageDescriptor) -> Result<()> {
    for expected in &descriptor.properties {
        let Some(actual) = stage_property(stage, expected.name) else {
            if expected.required {
                bail!(
                    "stage {} ({}) requires property {:?}",
                    stage.name,
                    descriptor.short_name(),
                    expected.name
                );
            }
            continue;
        };
        validate_property_type(stage, descriptor, expected, &actual.value)?;
        if expected.required {
            let empty = match &actual.value {
                PipelineValue::String(value) => value.trim().is_empty(),
                PipelineValue::Integer(_) | PipelineValue::Number(_) => false,
                _ => false,
            };
            if empty {
                bail!(
                    "stage {} ({}) requires non-empty property {:?}",
                    stage.name,
                    descriptor.short_name(),
                    expected.name
                );
            }
        }
        validate_property_value(stage, descriptor, expected, &actual.value)?;
    }
    validate_cross_properties(stage, descriptor)?;
    Ok(())
}

fn validate_stage_references(
    stage: &CvStage,
    descriptor: &StageDescriptor,
    earlier: &HashSet<&str>,
) -> Result<()> {
    for reference in &descriptor.references {
        let target_text =
            stage_property(stage, reference.property).and_then(|property| match &property.value {
                PipelineValue::String(value) => Some(value.clone()),
                PipelineValue::Integer(value) => Some(value.to_string()),
                PipelineValue::Number(value) if value.is_finite() => Some(value.to_string()),
                _ => None,
            });
        let Some(target_text) = target_text else {
            if reference.required {
                bail!(
                    "stage {} ({}) requires reference {:?} to an earlier {} stage",
                    stage.name,
                    descriptor.short_name(),
                    reference.property,
                    reference.kind
                );
            }
            continue;
        };
        let target = target_text.trim();
        if target.is_empty() {
            if reference.required {
                bail!(
                    "stage {} ({}) requires a non-empty reference in {:?}",
                    stage.name,
                    descriptor.short_name(),
                    reference.property
                );
            }
            continue;
        }
        ensure!(
            earlier.contains(target),
            "stage {} ({}) property {:?} references {:?}, which is not an earlier stage",
            stage.name,
            descriptor.short_name(),
            reference.property,
            target
        );
    }
    Ok(())
}

fn validate_property_type(
    stage: &CvStage,
    descriptor: &StageDescriptor,
    expected: &StagePropertyDescriptor,
    value: &PipelineValue,
) -> Result<()> {
    let valid = match &expected.value_type {
        // The XML model guesses scalar types, so numeric-looking stage-name
        // references (for example "7") arrive as numbers.
        StagePropertyType::String => {
            matches!(value, PipelineValue::String(_))
                || (matches!(value, PipelineValue::Integer(_) | PipelineValue::Number(_))
                    && descriptor.references.iter().any(|reference| {
                        canonical_property_name(reference.property)
                            == canonical_property_name(expected.name)
                    }))
        }
        StagePropertyType::Integer => {
            matches!(value, PipelineValue::Integer(_))
                || matches!(value, PipelineValue::Number(number) if number.is_finite() && number.fract() == 0.0)
        }
        StagePropertyType::Number => {
            matches!(value, PipelineValue::Integer(_) | PipelineValue::Number(_))
        }
        StagePropertyType::Boolean => matches!(value, PipelineValue::Boolean(_)),
        StagePropertyType::Color => matches!(value, PipelineValue::Color(_)),
        StagePropertyType::Enum(allowed) => match value {
            PipelineValue::String(text) => {
                ensure!(
                    allowed.contains(&text.as_str()),
                    "stage {} ({}): property {:?} is {:?}; expected one of {}",
                    stage.name,
                    descriptor.short_name(),
                    expected.name,
                    text,
                    allowed.join(", ")
                );
                true
            }
            _ => false,
        },
    };
    ensure!(
        valid,
        "stage {} ({}): property {:?} has the wrong value type (expected {})",
        stage.name,
        descriptor.short_name(),
        expected.name,
        property_type_name(&expected.value_type)
    );
    Ok(())
}

fn property_type_name(value_type: &StagePropertyType) -> String {
    match value_type {
        StagePropertyType::String => "string".to_owned(),
        StagePropertyType::Integer => "integer".to_owned(),
        StagePropertyType::Number => "number".to_owned(),
        StagePropertyType::Boolean => "boolean".to_owned(),
        StagePropertyType::Color => "color".to_owned(),
        StagePropertyType::Enum(allowed) => format!("one of {}", allowed.join(", ")),
    }
}

fn validate_property_value(
    stage: &CvStage,
    descriptor: &StageDescriptor,
    property: &StagePropertyDescriptor,
    value: &PipelineValue,
) -> Result<()> {
    let stage_name = descriptor.short_name();
    let property_name = property.name;
    match (stage_name, property_name) {
        ("BlurGaussian" | "BlurMedian", "kernelSize") => {
            let kernel = integer_value(value).context("kernelSize integer")?;
            ensure!(
                kernel >= 3 && kernel % 2 == 1,
                "stage {} ({}): kernelSize must be an odd integer >= 3, got {kernel}",
                stage.name,
                stage_name
            );
        }
        ("ThresholdAdaptive", "blockSize") => {
            let block = integer_value(value).context("blockSize integer")?;
            ensure!(
                block >= 3 && block % 2 == 1,
                "stage {} ({}): blockSize must be an odd integer >= 3, got {block}",
                stage.name,
                stage_name
            );
        }
        ("MaskHsv", "fractionToMask") => {
            let fraction = number_value(value).context("fractionToMask number")?;
            ensure!(
                (0.0..=1.0).contains(&fraction),
                "stage {} (MaskHsv): fractionToMask must be between 0.0 and 1.0, got {fraction}",
                stage.name
            );
        }
        ("MaskHsv", "softFactor") => {
            let factor = number_value(value).context("softFactor number")?;
            ensure!(
                (0.0..=1.0).contains(&factor),
                "stage {} (MaskHsv): softFactor must be between 0.0 and 1.0, got {factor}",
                stage.name
            );
        }
        ("MaskHsv", "softEdge") => {
            let edge = integer_value(value).context("softEdge integer")?;
            ensure!(
                edge >= 0,
                "stage {} (MaskHsv): softEdge must not be negative, got {edge}",
                stage.name
            );
        }
        (
            "MaskHsv",
            "hueMin" | "hueMax" | "saturationMin" | "saturationMax" | "valueMin" | "valueMax",
        ) => {
            let channel = integer_value(value).context("HSV channel integer")?;
            ensure!(
                (0..=255).contains(&channel),
                "stage {} (MaskHsv): {property_name} must be between 0 and 255, got {channel}",
                stage.name
            );
        }
        ("DetectEdgesCanny", "threshold1" | "threshold2") => {
            let threshold = number_value(value).context("Canny threshold number")?;
            ensure!(
                threshold >= 0.0,
                "stage {} (DetectEdgesCanny): {property_name} must not be negative, got {threshold}",
                stage.name
            );
        }
        ("DetectCirclesHough", "minDistance" | "minDiameter" | "maxDiameter") => {
            let number = integer_value(value).context("circle parameter integer")?;
            ensure!(
                number >= 1,
                "stage {} (DetectCirclesHough): {property_name} must be positive, got {number}",
                stage.name
            );
        }
        ("DetectCirclesHough", "dp" | "param1" | "param2")
        | ("DetectFixedCirclesHough", "dp" | "param1" | "param2") => {
            let number = number_value(value).context("Hough parameter number")?;
            ensure!(
                number >= 0.0,
                "stage {} ({stage_name}): {property_name} must not be negative, got {number}",
                stage.name
            );
            if property_name == "dp" {
                ensure!(
                    number > 0.0,
                    "stage {} ({stage_name}): dp must be positive, got {number}",
                    stage.name
                );
            }
        }
        ("FilterContours", "minArea" | "maxArea") => {
            let area = number_value(value).context("contour area number")?;
            ensure!(
                area >= -1.0,
                "stage {} (FilterContours): {property_name} must be -1 or greater, got {area}",
                stage.name
            );
        }
        ("MinAreaRect", "thresholdMin" | "thresholdMax") => {
            let threshold = integer_value(value).context("MinAreaRect threshold integer")?;
            ensure!(
                (0..=255).contains(&threshold),
                "stage {} (MinAreaRect): {property_name} must be between 0 and 255, got {threshold}",
                stage.name
            );
        }
        ("MinAreaRect", "searchAngle") => {
            let angle = number_value(value).context("searchAngle number")?;
            ensure!(
                angle >= 0.0,
                "stage {} (MinAreaRect): searchAngle must not be negative, got {angle}",
                stage.name
            );
        }
        ("HistogramEqualizeAdaptive", "clipLimit") => {
            let limit = number_value(value).context("clipLimit number")?;
            ensure!(
                limit > 0.0,
                "stage {} (HistogramEqualizeAdaptive): clipLimit must be positive, got {limit}",
                stage.name
            );
        }
        ("HistogramEqualizeAdaptive", "numberOfTileRows" | "numberOfTileCols") => {
            let count = integer_value(value).context("tile count integer")?;
            ensure!(
                count >= 1,
                "stage {} (HistogramEqualizeAdaptive): {property_name} must be positive, got {count}",
                stage.name
            );
        }
        ("SimpleOcr", "fontSizePt") => {
            let size = number_value(value).context("fontSizePt number")?;
            ensure!(
                size >= 0.0,
                "stage {} (SimpleOcr): fontSizePt must not be negative, got {size}",
                stage.name
            );
        }
        ("DetectLinesHough", "rho" | "theta") => {
            let value = number_value(value).context("Hough resolution number")?;
            ensure!(
                value > 0.0,
                "stage {} (DetectLinesHough): {property_name} must be positive, got {value}",
                stage.name
            );
        }
        ("DetectLinesHough", "threshold") => {
            let threshold = integer_value(value).context("Hough threshold integer")?;
            ensure!(
                threshold >= 0,
                "stage {} (DetectLinesHough): threshold must not be negative, got {threshold}",
                stage.name
            );
        }
        ("DetectLinesHough", "minLineLength" | "maxLineGap") => {
            let value = number_value(value).context("Hough length number")?;
            ensure!(
                value >= 0.0,
                "stage {} (DetectLinesHough): {property_name} must not be negative, got {value}",
                stage.name
            );
        }
        _ => {}
    }
    Ok(())
}

fn validate_cross_properties(stage: &CvStage, descriptor: &StageDescriptor) -> Result<()> {
    match descriptor.short_name() {
        "DetectCirclesHough" => {
            let min = stage.integer_property("minDiameter").unwrap_or(10);
            let max = stage.integer_property("maxDiameter").unwrap_or(100);
            ensure!(
                max >= min,
                "stage {} (DetectCirclesHough): maxDiameter {max} must be at least minDiameter {min}",
                stage.name
            );
        }
        "MinAreaRect" => {
            let min = stage.integer_property("thresholdMin").unwrap_or(0);
            let max = stage.integer_property("thresholdMax").unwrap_or(0);
            ensure!(
                min <= max,
                "stage {} (MinAreaRect): thresholdMin {min} must not exceed thresholdMax {max}",
                stage.name
            );
        }
        "FilterContours" => {
            let min = stage.number_property("minArea").unwrap_or(-1.0);
            let max = stage.number_property("maxArea").unwrap_or(-1.0);
            if min >= 0.0 && max >= 0.0 {
                ensure!(
                    min <= max,
                    "stage {} (FilterContours): minArea {min} must not exceed maxArea {max}",
                    stage.name
                );
            }
        }
        _ => {}
    }
    Ok(())
}

fn number_value(value: &PipelineValue) -> Option<f64> {
    match value {
        PipelineValue::Integer(integer) => Some(*integer as f64),
        PipelineValue::Number(number) => Some(*number),
        _ => None,
    }
}

fn integer_value(value: &PipelineValue) -> Option<i64> {
    match value {
        PipelineValue::Integer(integer) => Some(*integer),
        PipelineValue::Number(number)
            if number.is_finite()
                && number.fract() == 0.0
                && *number >= i64::MIN as f64
                && *number <= i64::MAX as f64 =>
        {
            Some(*number as i64)
        }
        _ => None,
    }
}

fn black_color() -> PipelineValue {
    PipelineValue::Color(PipelineColor {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    })
}

fn string_value(value: &str) -> PipelineValue {
    PipelineValue::String(value.to_owned())
}

fn int_value(value: i64) -> PipelineValue {
    PipelineValue::Integer(value)
}

fn number_default(value: f64) -> PipelineValue {
    PipelineValue::Number(value)
}

fn bool_value(value: bool) -> PipelineValue {
    PipelineValue::Boolean(value)
}

fn string_prop(
    name: &'static str,
    description: &'static str,
    default: Option<&str>,
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::String,
        default: default.map(string_value),
        required: false,
    }
}

fn enum_prop(
    name: &'static str,
    description: &'static str,
    default: &str,
    allowed: &'static [&'static str],
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Enum(allowed),
        default: Some(string_value(default)),
        required: false,
    }
}

fn int_prop(
    name: &'static str,
    description: &'static str,
    default: i64,
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Integer,
        default: Some(int_value(default)),
        required: false,
    }
}

fn number_prop(
    name: &'static str,
    description: &'static str,
    default: f64,
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Number,
        default: Some(number_default(default)),
        required: false,
    }
}

fn bool_prop(
    name: &'static str,
    description: &'static str,
    default: bool,
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Boolean,
        default: Some(bool_value(default)),
        required: false,
    }
}

fn color_prop(
    name: &'static str,
    description: &'static str,
    default: Option<PipelineValue>,
) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Color,
        default,
        required: false,
    }
}

fn optional_bool_prop(name: &'static str, description: &'static str) -> StagePropertyDescriptor {
    StagePropertyDescriptor {
        name,
        description,
        value_type: StagePropertyType::Boolean,
        default: None,
        required: false,
    }
}

fn required(mut property: StagePropertyDescriptor) -> StagePropertyDescriptor {
    property.required = true;
    property
}

fn reference(property: &'static str, kind: &'static str, required: bool) -> StageReference {
    StageReference {
        property,
        kind,
        required,
    }
}

fn stage(
    class_name: &'static str,
    category: Option<&'static str>,
    description: &'static str,
    execution: StageExecutionSupport,
    properties: Vec<StagePropertyDescriptor>,
    references: Vec<StageReference>,
) -> StageDescriptor {
    StageDescriptor {
        class_name,
        category,
        description,
        properties,
        references,
        execution,
    }
}

fn build_catalog() -> Vec<StageDescriptor> {
    vec![
        stage(
            "org.openpnp.vision.pipeline.stages.ConvertColor",
            Some("Color Space"),
            "Converts the internal representation of an image from one color space to another.",
            StageExecutionSupport::Ported,
            vec![enum_prop(
                "conversion",
                "Selects the from/to color space conversion.",
                "Bgr2Gray",
                COLOR_CODES,
            )],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.Threshold",
            None,
            "Thresholds the working image, optionally using Otsu's method and inverting the result.",
            StageExecutionSupport::Ported,
            vec![
                int_prop("threshold", "Threshold value.", 100),
                bool_prop("auto", "Use Otsu's automatic threshold selection.", false),
                bool_prop("invert", "Invert the threshold result.", false),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ThresholdAdaptive",
            Some("Image Processing"),
            "Performs adaptive thresholding on the working image.",
            StageExecutionSupport::Ported,
            vec![
                enum_prop(
                    "adaptiveMethod",
                    "Adaptive thresholding algorithm.",
                    "Mean",
                    ADAPTIVE_METHODS,
                ),
                bool_prop("invert", "Invert the threshold result.", false),
                int_prop(
                    "blockSize",
                    "Size of the pixel neighborhood; must be odd and >= 3.",
                    127,
                ),
                int_prop(
                    "cParm",
                    "Constant subtracted from the mean or weighted mean.",
                    80,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.BlurGaussian",
            Some("Image Processing"),
            "Performs Gaussian blurring on the working image.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "kernelSize",
                    "Width and height of the blurring kernel; odd and >= 3.",
                    3,
                ),
                string_prop(
                    "propertyName",
                    "Property name used for pipeline property control.",
                    Some("BlurGaussian"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.BlurMedian",
            Some("Image Processing"),
            "Performs median blurring on the working image.",
            StageExecutionSupport::Ported,
            vec![int_prop(
                "kernelSize",
                "Width and height of the blurring kernel; odd and >= 3.",
                3,
            )],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MaskCircle",
            None,
            "Masks everything outside a circle centered in the working image.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "diameter",
                    "Circle diameter; negative values invert the mask.",
                    100,
                ),
                string_prop(
                    "propertyName",
                    "Property name used for pipeline property control.",
                    Some("MaskCircle"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MaskPolygon",
            Some("Image Processing"),
            "Masks an image with multiple shapes formed from numeric data.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Color of mask.", Some(black_color())),
                required(string_prop(
                    "shapes",
                    "Coordinates forming shapes, separated by semicolons and colons.",
                    None,
                )),
                bool_prop("inverted", "Invert the mask.", false),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MaskRectangle",
            Some("Image Processing"),
            "Masks everything outside a rectangle centered in the working image.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "width",
                    "Rectangle width; negative values invert the mask.",
                    100,
                ),
                int_prop(
                    "height",
                    "Rectangle height; negative values invert the mask.",
                    100,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MaskHsv",
            None,
            "Masks pixels in an HSV color range.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop(
                    "auto",
                    "Select the histogram peak range automatically.",
                    false,
                ),
                number_prop(
                    "fractionToMask",
                    "Fraction of pixels to mask when auto is enabled (0.0 to 1.0).",
                    0.0,
                ),
                int_prop("hueMin", "First hue to mask (0 to 255).", 31),
                int_prop("hueMax", "Last hue to mask (0 to 255).", 116),
                int_prop("saturationMin", "Minimum saturation to mask.", 0),
                int_prop("saturationMax", "Maximum saturation to mask.", 255),
                int_prop("valueMin", "Minimum value to mask.", 0),
                int_prop("valueMax", "Maximum value to mask.", 255),
                int_prop("softEdge", "Soft edge of the HSV mask bounding box.", 0),
                number_prop("softFactor", "How strongly the mask is applied.", 1.0),
                optional_bool_prop("invert", "Invert the selection of masked pixels."),
                bool_prop(
                    "binaryMask",
                    "Return the mask as a grayscale image instead of masking colors.",
                    false,
                ),
                string_prop(
                    "propertyName",
                    "Property name used for pipeline property control.",
                    Some("MaskHsv"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectEdgesCanny",
            None,
            "Performs Canny edge detection on the working image.",
            StageExecutionSupport::Ported,
            vec![
                number_prop("threshold1", "First Canny threshold.", 40.0),
                number_prop("threshold2", "Second Canny threshold.", 180.0),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectEdgesLaplacian",
            None,
            "Applies Laplacian edge detection to the working image.",
            StageExecutionSupport::Ported,
            vec![],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectEdgesRobertsCross",
            None,
            "Applies Roberts cross edge detection to the working image.",
            StageExecutionSupport::Ported,
            vec![],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectCirclesHough",
            None,
            "Finds circles in the working image and stores them as model data.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "minDistance",
                    "Minimum distance between circles in pixels.",
                    10,
                ),
                int_prop("minDiameter", "Minimum circle diameter in pixels.", 10),
                int_prop("maxDiameter", "Maximum circle diameter in pixels.", 100),
                number_prop("dp", "Inverse accumulator resolution ratio.", 1.0),
                number_prop(
                    "param1",
                    "Higher Canny threshold used by the circle detector.",
                    80.0,
                ),
                number_prop("param2", "Accumulator threshold for circle centers.", 10.0),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectCircularSymmetry",
            None,
            "Finds occurrences of maximum circular symmetry in the working image and stores them as circles.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "minDiameter",
                    "Minimum diameter of the circle, in pixels.",
                    10,
                ),
                int_prop(
                    "maxDiameter",
                    "Maximum diameter of the circle, in pixels.",
                    100,
                ),
                int_prop(
                    "maxDistance",
                    "Maximum search distance (radius) from nominal center, in pixels.",
                    100,
                ),
                int_prop(
                    "searchWidth",
                    "Maximum search width across nominal center in pixels; 0 means 2 * maxDistance.",
                    0,
                ),
                int_prop(
                    "searchHeight",
                    "Maximum search height across nominal center in pixels; 0 means 2 * maxDistance.",
                    0,
                ),
                int_prop(
                    "maxTargetCount",
                    "Maximum number of targets to be found.",
                    1,
                ),
                number_prop("minSymmetry", "Minimum relative circular symmetry.", 1.2),
                number_prop(
                    "corrSymmetry",
                    "Correlated minimum circular symmetry for additional matches.",
                    0.0,
                ),
                number_prop(
                    "outerMargin",
                    "Relative outer diameter margin used when propertyName is set.",
                    0.2,
                ),
                number_prop(
                    "innerMargin",
                    "Relative inner diameter margin used when propertyName is set.",
                    0.4,
                ),
                int_prop("subSampling", "Coarse search sub-sampling factor.", 8),
                int_prop(
                    "superSampling",
                    "Final super-sampling factor for sub-pixel precision.",
                    1,
                ),
                enum_prop(
                    "symmetryScore",
                    "Symmetry score calculation method.",
                    "OverallVarianceVsRingVarianceSum",
                    SYMMETRY_SCORES,
                ),
                string_prop(
                    "propertyName",
                    "Property name controlled by the vision operation using this pipeline.",
                    Some(""),
                ),
                bool_prop(
                    "diagnostics",
                    "Display matches with circles and cross-hairs.",
                    false,
                ),
                bool_prop(
                    "heatMap",
                    "Overlay a heat map indicating local circular symmetry.",
                    false,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectFixedCirclesHough",
            None,
            "Finds circles using diameter and spacing properties supplied by the pipeline.",
            StageExecutionSupport::RequiresOpenCv,
            vec![
                number_prop("dp", "Inverse accumulator resolution ratio.", 1.0),
                number_prop(
                    "param1",
                    "Higher Canny threshold used by the circle detector.",
                    80.0,
                ),
                number_prop("param2", "Accumulator threshold for circle centers.", 13.0),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DetectLinesHough",
            None,
            "Finds line segments in the working image and stores them as model data.",
            StageExecutionSupport::Ported,
            vec![
                number_prop("rho", "Distance resolution from center.", 0.5),
                number_prop(
                    "theta",
                    "Angular resolution in radians.",
                    std::f64::consts::PI / 180.0,
                ),
                int_prop("threshold", "Minimum accumulator count.", 1000),
                number_prop(
                    "minLineLength",
                    "Minimum line length as a percent of the image diagonal.",
                    30.0,
                ),
                number_prop(
                    "maxLineGap",
                    "Maximum line gap as a percent of the image diagonal.",
                    5.0,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.FindContours",
            None,
            "Finds contours in the working image and stores them as model data.",
            StageExecutionSupport::Ported,
            vec![
                enum_prop(
                    "retrievalMode",
                    "Contour retrieval mode.",
                    "List",
                    RETRIEVAL_MODES,
                ),
                enum_prop(
                    "approximationMethod",
                    "Contour approximation method.",
                    "None",
                    APPROXIMATION_METHODS,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.FilterContours",
            None,
            "Filters contours from an earlier stage by area.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "contoursStageName",
                    "Previous stage that outputs contours.",
                    None,
                ),
                number_prop(
                    "minArea",
                    "Minimum contour area, or -1 for no minimum.",
                    -1.0,
                ),
                number_prop(
                    "maxArea",
                    "Maximum contour area, or -1 for no maximum.",
                    -1.0,
                ),
                string_prop(
                    "propertyName",
                    "Property name used for pipeline property control.",
                    Some("FilterContours"),
                ),
            ],
            vec![reference("contoursStageName", "contours", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MinAreaRectContours",
            None,
            "Finds the smallest rotated rectangle enclosing each contour from an earlier stage.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "contoursStageName",
                "Previous stage that outputs contours.",
                None,
            )],
            vec![reference("contoursStageName", "contours", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.FitEllipseContours",
            None,
            "Fits a rotated rectangle/ellipse approximation to each contour from an earlier stage.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "contoursStageName",
                "Previous stage that outputs contours.",
                None,
            )],
            vec![reference("contoursStageName", "contours", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MinAreaRect",
            None,
            "Finds the smallest rotated rectangle enclosing pixels in a grayscale range.",
            StageExecutionSupport::RequiresOpenCv,
            vec![
                int_prop("thresholdMin", "Minimum grayscale threshold.", 0),
                int_prop("thresholdMax", "Maximum grayscale threshold.", 0),
                number_prop(
                    "expectedAngle",
                    "Expected angle of the rectangular hull.",
                    0.0,
                ),
                number_prop(
                    "searchAngle",
                    "Two-sided search angle around the expected angle.",
                    45.0,
                ),
                bool_prop("leftEdge", "Detect the left edge of the rectangle.", true),
                bool_prop("rightEdge", "Detect the right edge of the rectangle.", true),
                bool_prop("topEdge", "Detect the top edge of the rectangle.", true),
                bool_prop(
                    "bottomEdge",
                    "Detect the bottom edge of the rectangle.",
                    true,
                ),
                bool_prop("diagnostics", "Display detection diagnostics.", false),
                string_prop(
                    "propertyName",
                    "Property name used for pipeline property control.",
                    Some("MinAreaRect"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.SelectSingleRect",
            Some("Image Processing"),
            "Selects one rotated rectangle from an earlier stage's model list.",
            StageExecutionSupport::Ported,
            vec![
                int_prop("position", "Position in the list (0=first, -1=last).", 0),
                string_prop(
                    "rotatedRectsStageName",
                    "Previous stage that outputs rotated rectangles.",
                    None,
                ),
            ],
            vec![reference("rotatedRectsStageName", "rotated rect", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MinEnclosingCircle",
            None,
            "Finds the smallest circle that encloses pixels in the given grayscale range.",
            StageExecutionSupport::Ported,
            vec![
                int_prop("thresholdMin", "Minimum grayscale threshold.", 0),
                int_prop("thresholdMax", "Maximum grayscale threshold.", 0),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ConvertModelToPoints",
            None,
            "Converts model circles, key points, or rotated rectangles to their center points.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "modelStageName",
                "Previous stage that outputs a model.",
                None,
            )],
            vec![reference("modelStageName", "model", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ConvertModelToKeyPoints",
            None,
            "Converts points, circles, template matches, and rotated rectangles to key points.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "modelStageName",
                "Previous stage that outputs a model.",
                None,
            )],
            vec![reference("modelStageName", "model", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DilateModel",
            Some("Image Processing"),
            "Dilates or contracts a model by a given number of pixels.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "modelStageName",
                    "Name of stage to input model data from.",
                    None,
                ),
                int_prop(
                    "dilate",
                    "Dilate the model by given pixels. Negative values contract the model.",
                    0,
                ),
            ],
            vec![reference("modelStageName", "model", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.OrientRotatedRects",
            Some("Model Transforms"),
            "Sets the angle of rotated rectangles to a landscape, portrait, or snapped orientation.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "rotatedRectsStageName",
                    "Name of a prior stage containing a RotatedRect or List<RotatedRect>.",
                    None,
                ),
                enum_prop(
                    "orientation",
                    "Target orientation of the rectangles.",
                    "Landscape",
                    ROTATED_RECT_ORIENTATIONS,
                ),
                bool_prop("negateAngle", "Negate the resulting angle.", false),
                int_prop(
                    "snapAngle",
                    "Expected angle during perfect pick operation.",
                    0,
                ),
            ],
            vec![reference("rotatedRectsStageName", "rotated rect", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.SizeCheck",
            None,
            "Checks a rotated rectangle model against expected pixel sizes within a tolerance.",
            StageExecutionSupport::Ported,
            vec![
                int_prop(
                    "tolerance",
                    "Inaccuracy tolerance +/- pixel size considered valid.",
                    5,
                ),
                int_prop("sizeW", "First component size in pixels.", 7),
                int_prop("sizeH", "Second component size in pixels.", 28),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawCircles",
            None,
            "Draws circles from an earlier stage's model onto the working image.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Circle outline color.", None),
                color_prop("centerColor", "Circle center color.", None),
                string_prop(
                    "circlesStageName",
                    "Stage whose model contains circles.",
                    None,
                ),
                int_prop("thickness", "Circle outline thickness.", 1),
            ],
            vec![reference("circlesStageName", "circles", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawContours",
            None,
            "Draws contours from an earlier stage's model onto the working image.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Contour color.", None),
                required(string_prop(
                    "contoursStageName",
                    "Stage whose model contains contours.",
                    None,
                )),
                int_prop("thickness", "Contour line thickness.", 1),
                int_prop(
                    "index",
                    "Contour index to draw; negative draws all contours.",
                    -1,
                ),
            ],
            vec![reference("contoursStageName", "contours", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawEllipses",
            None,
            "Draws fitted ellipses from an earlier stage's model onto the working image.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Ellipse outline color.", None),
                required(string_prop(
                    "ellipsesStageName",
                    "Stage that outputs ellipse rotated rectangles.",
                    None,
                )),
                int_prop("thickness", "Ellipse outline thickness.", 1),
            ],
            vec![reference("ellipsesStageName", "ellipse", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawRotatedRects",
            Some("Image Processing"),
            "Draws one or many rotated rectangles from an earlier stage's model.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Rectangle outline color.", None),
                required(string_prop(
                    "rotatedRectsStageName",
                    "Stage that outputs rotated rectangles.",
                    None,
                )),
                int_prop("thickness", "Rectangle outline thickness.", 1),
                bool_prop(
                    "drawRectCenter",
                    "Draw a circle at the center of each rectangle.",
                    false,
                ),
                int_prop(
                    "rectCenterRadius",
                    "Radius of the rectangle center circle.",
                    20,
                ),
                bool_prop(
                    "showOrientation",
                    "Show the orientation of each rotated rectangle.",
                    false,
                ),
            ],
            vec![reference("rotatedRectsStageName", "rotated rect", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawTemplateMatches",
            None,
            "Draws template matches from an earlier stage's model onto the working image.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Template match outline and score color.", None),
                string_prop(
                    "templateMatchesStageName",
                    "Stage whose model contains template matches.",
                    None,
                ),
            ],
            vec![reference(
                "templateMatchesStageName",
                "template matches",
                false,
            )],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawImageCenter",
            Some("Image Processing"),
            "Draws a mark at the center of the image.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop(
                    "showImageCenter",
                    "Show a mark at the center of the image.",
                    true,
                ),
                color_prop("color", "Color for the center mark.", None),
                int_prop("thickness", "Thickness of the center mark.", 2),
                int_prop("size", "Size of the center mark.", 40),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.DrawKeyPoints",
            None,
            "Draws key points from an earlier stage's model onto the working image.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Key point circle and orientation color.", None),
                string_prop(
                    "keyPointsStageName",
                    "Stage whose model contains key points.",
                    None,
                ),
            ],
            vec![reference("keyPointsStageName", "key points", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ImageRead",
            Some("Image Processing"),
            "Replaces the working image with an image loaded from a path.",
            StageExecutionSupport::Ported,
            vec![
                string_prop("file", "Absolute path of the image file to read.", Some("")),
                enum_prop(
                    "colorSpace",
                    "Color space interpretation of the loaded image.",
                    "Bgr",
                    COLOR_SPACES,
                ),
                bool_prop(
                    "handleAsCaptured",
                    "Treat the loaded image as if captured by the camera.",
                    false,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ImageWrite",
            None,
            "Saves the working image to a path chosen from the file extension.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "file",
                "Path of the image file to write.",
                Some(""),
            )],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ImageWriteDebug",
            None,
            "Saves the working image in the debug directory with a prefix and suffix.",
            StageExecutionSupport::Ported,
            vec![
                string_prop("prefix", "Debug filename prefix.", Some("debug")),
                string_prop("suffix", "Debug filename extension.", Some(".png")),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.HistogramEqualize",
            None,
            "Applies histogram equalization to selected channels.",
            StageExecutionSupport::Ported,
            vec![enum_prop(
                "channelsToEqualize",
                "Channels of the image to equalize.",
                "All",
                CHANNELS_TO_EQUALIZE,
            )],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.HistogramEqualizeAdaptive",
            None,
            "Applies contrast limited adaptive histogram equalization to selected channels.",
            StageExecutionSupport::Ported,
            vec![
                enum_prop(
                    "channelsToEqualize",
                    "Channels of the image to equalize.",
                    "All",
                    CHANNELS_TO_EQUALIZE,
                ),
                number_prop("clipLimit", "Threshold for contrast limiting.", 2.0),
                int_prop("numberOfTileRows", "Number of tile rows.", 10),
                int_prop("numberOfTileCols", "Number of tile columns.", 16),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.Rotate",
            None,
            "Rotates the working image and expands it to fit the rotated bounds.",
            StageExecutionSupport::Ported,
            vec![number_prop("degrees", "Rotation angle in degrees.", 0.0)],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.Normalize",
            None,
            "Normalizes grayscale images or applies RGB max normalization to color images.",
            StageExecutionSupport::Ported,
            vec![],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.SetColor",
            None,
            "Sets all pixels of the working image to a color.",
            StageExecutionSupport::Ported,
            vec![color_prop("color", "Color for all pixels.", None)],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ImageCapture",
            None,
            "Captures an image from the pipeline camera; the Rust executor uses the supplied input frame.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop("defaultLight", "Use the default camera lighting.", true),
                optional_bool_prop(
                    "settleFirst",
                    "Wait for the camera to settle before capturing.",
                ),
                string_prop("settleOption", "Camera settle option.", None),
                int_prop("count", "Number of camera images to average.", 1),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ImageRecall",
            None,
            "Restores the image result from an earlier stage.",
            StageExecutionSupport::Ported,
            vec![string_prop(
                "imageStageName",
                "Earlier stage whose image is recalled.",
                None,
            )],
            vec![reference("imageStageName", "image", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.Add",
            None,
            "Adds two images together, scaling either or subtracting the second.",
            StageExecutionSupport::Ported,
            vec![
                string_prop("firstStageName", "First image stage.", None),
                string_prop("secondStageName", "Second image stage.", None),
                number_prop("firstScalar", "Scale factor for the first image.", 1.0),
                number_prop(
                    "secondScalar",
                    "Signed scale factor for the second image.",
                    1.0,
                ),
            ],
            vec![
                reference("firstStageName", "image", false),
                reference("secondStageName", "image", false),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ReadPartTemplateImage",
            Some("Image Processing"),
            "Reads a part or package template image from disk.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "templateFile",
                    "Template file or template directory.",
                    Some(""),
                ),
                string_prop("extension", "Template image extension.", Some(".png")),
                string_prop("prefix", "Template filename prefix.", Some("")),
                bool_prop("log", "Enable template logging.", false),
                enum_prop(
                    "colorSpace",
                    "Color space of the template image.",
                    "Bgr",
                    COLOR_SPACES,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ComposeResult",
            Some("Image Processing"),
            "Combines an earlier stage image and model into this stage result.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "imageStageName",
                    "Earlier stage image; empty uses the working image.",
                    None,
                ),
                string_prop("modelStageName", "Earlier stage model to compose.", None),
            ],
            vec![
                reference("imageStageName", "image", false),
                reference("modelStageName", "model", false),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MaskModel",
            Some("Image Processing"),
            "Masks an image with model shapes from an earlier stage.",
            StageExecutionSupport::Ported,
            vec![
                color_prop("color", "Color of mask.", Some(black_color())),
                string_prop(
                    "modelStageName",
                    "Earlier stage containing the model.",
                    None,
                ),
                bool_prop(
                    "isMask",
                    "Invert which side of the model mask is kept.",
                    false,
                ),
            ],
            vec![reference("modelStageName", "model", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ClosestModel",
            Some("Image Processing"),
            "Filters rotated rectangles by size and selects the closest to the image center.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop("log", "Enable logging of model filtering.", false),
                required(string_prop(
                    "filterStageName",
                    "Earlier stage containing the template-sized filter rectangle.",
                    None,
                )),
                required(string_prop(
                    "modelStageName",
                    "Earlier stage containing candidate rotated rectangles.",
                    None,
                )),
                number_prop("tolerance", "Relative size tolerance.", 0.2),
                number_prop("scale", "Scale applied to the filter rectangle.", 1.0),
            ],
            vec![
                reference("filterStageName", "rotated rect", true),
                reference("modelStageName", "model", true),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.CreateModelTemplateImage",
            Some("Image Processing"),
            "Creates a cropped template image in portrait orientation from a model rectangle.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "modelStageName",
                    "Earlier stage containing the model rectangle.",
                    None,
                ),
                number_prop("degrees", "Output orientation in degrees.", 0.0),
            ],
            vec![reference("modelStageName", "model", false)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.WritePartTemplateImage",
            Some("Image Processing"),
            "Writes the working image as a part or package template.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "templateFile",
                    "Template file or template directory.",
                    Some(""),
                ),
                string_prop("extension", "Template image extension.", Some(".png")),
                string_prop("prefix", "Template filename prefix.", Some("")),
                bool_prop(
                    "asPackage",
                    "Write the template under the package ID instead of the part ID.",
                    false,
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MatchTemplate",
            Some("Image Processing"),
            "Searches the working image for a template and returns local maxima.",
            StageExecutionSupport::Ported,
            vec![
                required(string_prop(
                    "templateStageName",
                    "Earlier stage containing the template image.",
                    None,
                )),
                number_prop("threshold", "Minimum match score.", 0.7),
                number_prop(
                    "corr",
                    "Minimum normalized correlation relative to the best match.",
                    0.85,
                ),
                bool_prop("normalize", "Normalize scores to the maximum match.", true),
                int_prop(
                    "maxDistance",
                    "Maximum search radius from the image center in pixels.",
                    10000,
                ),
                string_prop(
                    "propertyName",
                    "Property name for pipeline overrides.",
                    Some(""),
                ),
            ],
            vec![reference("templateStageName", "image", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MatchPartTemplate",
            Some("Image Processing"),
            "Matches a part template against a candidate model and returns its true orientation.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop("log", "Enable logging of template matches.", false),
                required(string_prop(
                    "templateStageName",
                    "Earlier stage containing the template image.",
                    None,
                )),
                required(string_prop(
                    "modelStageName",
                    "Earlier stage containing the candidate rotated rectangle.",
                    None,
                )),
                number_prop("threshold", "Minimum match score.", 0.4),
            ],
            vec![
                reference("templateStageName", "image", true),
                reference("modelStageName", "rotated rect", true),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.MatchPartsTemplate",
            Some("Image Processing"),
            "Matches a template against each candidate model rectangle.",
            StageExecutionSupport::Ported,
            vec![
                bool_prop("log", "Enable logging of template matches.", false),
                required(string_prop(
                    "templateStageName",
                    "Earlier stage containing the template image.",
                    None,
                )),
                required(string_prop(
                    "modelStageName",
                    "Earlier stage containing candidate rotated rectangles.",
                    None,
                )),
                number_prop("threshold", "Minimum match score.", 0.85),
            ],
            vec![
                reference("templateStageName", "image", true),
                reference("modelStageName", "rotated rect", true),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.FilterRects",
            Some("Image Processing"),
            "Filters rotated rectangles based on width, length and aspect ratio limits.",
            StageExecutionSupport::Ported,
            vec![
                number_prop("widthMax", "Maximum width of filtered rects.", 50.0),
                number_prop("widthMin", "Minimum width of filtered rects.", 25.0),
                number_prop("lengthMax", "Maximum length of filtered rects.", 50.0),
                number_prop("lengthMin", "Minimum length of filtered rects.", 25.0),
                number_prop(
                    "aspectRatioMax",
                    "Maximum aspect ratio for selecting rects.",
                    0.0,
                ),
                number_prop(
                    "aspectRatioMin",
                    "Minimum aspect ratio for selecting rects.",
                    0.0,
                ),
                bool_prop("enableLogging", "Enable logging of rect data.", false),
                required(string_prop(
                    "rotatedRectsStageName",
                    "Earlier stage that outputs rotated rects.",
                    None,
                )),
            ],
            vec![reference("rotatedRectsStageName", "rotated rect", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.AffineWarp",
            None,
            "Extracts a rotated or sheared rectangular region from the working image.",
            StageExecutionSupport::Ported,
            vec![
                enum_prop(
                    "lengthUnit",
                    "Length unit used for the rectangle coordinates.",
                    "Millimeters",
                    LENGTH_UNITS,
                ),
                number_prop("x0", "Upper-left X offset from camera center.", 0.0),
                number_prop("y0", "Upper-left Y offset from camera center.", 0.0),
                number_prop("x1", "Upper-right X offset from camera center.", 0.0),
                number_prop("y1", "Upper-right Y offset from camera center.", 0.0),
                number_prop("x2", "Lower-left X offset from camera center.", 0.0),
                number_prop("y2", "Lower-left Y offset from camera center.", 0.0),
                number_prop("scale", "Scale of the extracted image.", 1.0),
                bool_prop(
                    "rectify",
                    "Rectify the transformation to a rectangle.",
                    true,
                ),
                string_prop(
                    "regionOfInterestProperty",
                    "Pipeline property name carrying a runtime region of interest override.",
                    Some("regionOfInterest"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.AffineUnwarp",
            None,
            "Applies the inverse affine transformation to result model coordinates.",
            StageExecutionSupport::Ported,
            vec![
                string_prop("warpStageName", "Earlier AffineWarp stage.", None),
                string_prop(
                    "resultsStageName",
                    "Earlier stage whose model is unwarped; empty uses the working model.",
                    None,
                ),
            ],
            vec![
                reference("warpStageName", "affine transform", false),
                reference("resultsStageName", "model", false),
            ],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ReadModelProperty",
            None,
            "Reads a property from an earlier stage model and stores it as this stage model.",
            StageExecutionSupport::Ported,
            vec![
                required(string_prop(
                    "modelStageName",
                    "Earlier stage containing the source model.",
                    None,
                )),
                required(string_prop(
                    "propertyName",
                    "Property to read from the source model.",
                    None,
                )),
            ],
            vec![reference("modelStageName", "model", true)],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.SimpleOcr",
            None,
            "A very simple OCR stage that returns a (multi-line) text string. The Java [Barcode] pseudo font is not ported to Rust.",
            StageExecutionSupport::Ported,
            vec![
                string_prop(
                    "alphabet",
                    "Alphabet of all the characters that can be recognized; the smaller the alphabet, the faster and the more reliable the OCR.",
                    Some(crate::vision::ocr::DEFAULT_ALPHABET),
                ),
                string_prop(
                    "fontName",
                    "Name of the font to be recognized or [Barcode]. Monospace fonts work better.",
                    Some(crate::vision::ocr::DEFAULT_FONT_NAME),
                ),
                number_prop(
                    "fontSizePt",
                    "Size of the font in typographic points (1 pt = 1/72 in).",
                    7.0,
                ),
                int_prop(
                    "fontMaxPixelSize",
                    "If the font size is larger in pixels than this value, the OCR stage resizes the image to a smaller resolution first.",
                    20,
                ),
                bool_prop(
                    "autoDetectSize",
                    "Auto-detect the font size upwards and downwards of the configured point size.",
                    false,
                ),
                number_prop(
                    "threshold",
                    "Template matching minimum match threshold (CCOEFF_NORMED method).",
                    0.75,
                ),
                enum_prop(
                    "drawStyle",
                    "Draw the OCR match onto the image.",
                    "OverOriginalImage",
                    DRAW_STYLES,
                ),
                bool_prop(
                    "debug",
                    "Write debug images and messages. Will slow down operation.",
                    false,
                ),
                string_prop(
                    "propertyName",
                    "Property name as controlled by the vision operation using this pipeline.",
                    Some("SimpleOcr"),
                ),
            ],
            vec![],
        ),
        stage(
            "org.openpnp.vision.pipeline.stages.ScriptRun",
            None,
            "Runs an arbitrary script file with pipeline and stage exposed as globals.",
            StageExecutionSupport::RequiresScripting,
            vec![
                string_prop("file", "Script file path.", Some("")),
                string_prop("args", "Arguments exposed to the script.", Some("")),
            ],
            vec![],
        ),
    ]
}
