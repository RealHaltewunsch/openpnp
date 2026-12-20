//! Vision settings model ported from `org.openpnp.model.AbstractVisionSettings`,
//! `BottomVisionSettings`, `FiducialVisionSettings` and
//! `OnnxBottomVisionSettings`.
//!
//! The full OpenCV pipeline is not ported yet. Pipeline stages are kept as
//! lightweight metadata so callers can distinguish configured pipelines from
//! empty defaults while the legacy XML is read losslessly.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Bottom-vision pre-rotation behavior.
///
/// Mirrors `ReferenceBottomVision.PreRotateUsage`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreRotateUsage {
    #[default]
    Default,
    AlwaysOn,
    AlwaysOff,
}

impl PreRotateUsage {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Default" => Ok(Self::Default),
            "AlwaysOn" => Ok(Self::AlwaysOn),
            "AlwaysOff" => Ok(Self::AlwaysOff),
            other => bail!("invalid pre-rotate-usage {other:?}"),
        }
    }
}

/// Bottom-vision part size check method.
///
/// Mirrors `ReferenceBottomVision.PartSizeCheckMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PartSizeCheckMethod {
    #[default]
    Disabled,
    BodySize,
    PadExtents,
}

impl PartSizeCheckMethod {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Disabled" => Ok(Self::Disabled),
            "BodySize" => Ok(Self::BodySize),
            "PadExtents" => Ok(Self::PadExtents),
            other => bail!("invalid check-part-size-method {other:?}"),
        }
    }
}

/// Bottom-vision maximum rotation handling.
///
/// Mirrors `ReferenceBottomVision.MaxRotation`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaxRotation {
    #[default]
    Adjust,
    Full,
}

impl MaxRotation {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Adjust" => Ok(Self::Adjust),
            "Full" => Ok(Self::Full),
            other => bail!("invalid max-rotation {other:?}"),
        }
    }
}

/// Lightweight metadata for one saved `cv-stage` entry.
///
/// The OpenCV stage settings are intentionally not interpreted until the
/// vision pipeline itself is ported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineStage {
    pub class_name: Option<String>,
    pub name: Option<String>,
    pub enabled: bool,
}

/// Lightweight metadata for a saved `<cv-pipeline>` payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisionPipeline {
    pub stages: Vec<PipelineStage>,
}

/// One saved `pipelineParameterAssignments` entry.
///
/// Scalar values keep their text. Values whose serialized form is a nested
/// object keep only their optional XML class name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineParameterAssignment {
    pub name: String,
    pub value: Option<String>,
    pub class_name: Option<String>,
}

/// Bottom-vision specific settings.
#[derive(Clone, Debug, PartialEq)]
pub struct BottomVisionSettings {
    pub pre_rotate_usage: PreRotateUsage,
    pub check_part_size_method: PartSizeCheckMethod,
    pub check_size_tolerance_percent: i32,
    pub max_rotation: MaxRotation,
    pub asymmetric: bool,
    pub vision_offset: Location,
}

impl Default for BottomVisionSettings {
    fn default() -> Self {
        Self {
            pre_rotate_usage: PreRotateUsage::Default,
            check_part_size_method: PartSizeCheckMethod::Disabled,
            check_size_tolerance_percent: 20,
            max_rotation: MaxRotation::Adjust,
            asymmetric: false,
            vision_offset: Location::origin(),
        }
    }
}

/// Fiducial-vision specific settings.
#[derive(Clone, Debug, PartialEq)]
pub struct FiducialVisionSettings {
    pub parallax_diameter: Length,
    pub parallax_angle: f64,
    pub max_vision_passes: i32,
    pub max_linear_offset: Length,
}

impl Default for FiducialVisionSettings {
    fn default() -> Self {
        Self {
            parallax_diameter: Length::new(0.0, LengthUnit::Millimeters),
            parallax_angle: 0.0,
            max_vision_passes: 3,
            max_linear_offset: Length::new(0.2, LengthUnit::Millimeters),
        }
    }
}

/// Concrete settings variant selected by the saved legacy class name.
#[derive(Clone, Debug, PartialEq)]
pub enum VisionSettingsKind {
    Bottom(BottomVisionSettings),
    Fiducial(FiducialVisionSettings),
    /// Another class unknown to this port. Common fields stay available.
    Unknown,
}

/// One entry from `vision-settings.xml`.
///
/// Common fields mirror `AbstractVisionSettings`. The saved XML `class`
/// attribute stays available in [`VisionSettings::class_name`] so legacy
/// `BottomVisionSettings`, `FiducialVisionSettings` and
/// `OnnxBottomVisionSettings` entries remain distinguishable.
#[derive(Clone, Debug, PartialEq)]
pub struct VisionSettings {
    pub id: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub class_name: Option<String>,
    pub pipeline: Option<VisionPipeline>,
    pub pipeline_parameter_assignments: Vec<PipelineParameterAssignment>,
    pub kind: VisionSettingsKind,
}

impl VisionSettings {
    /// Load all entries from an `openpnp-vision-settings` XML file.
    pub fn load(path: impl AsRef<Path>) -> Result<Vec<Self>> {
        let path = path.as_ref();
        xml::read(path, "openpnp-vision-settings", Self::parse_root)
            .with_context(|| format!("reading vision settings {}", path.display()))
    }

    /// Parse an `openpnp-vision-settings` XML document from a string.
    pub fn from_xml(source: &str) -> Result<Vec<Self>> {
        xml::parse_source(
            Path::new("vision-settings.xml"),
            source,
            "openpnp-vision-settings",
            Self::parse_root,
        )
    }

    pub(crate) fn parse_root(root: Element<'_, '_>) -> Result<Vec<Self>> {
        let mut settings = Vec::new();
        let mut ids = HashSet::new();
        for entry in root.children().filter(|node| node.is_element()) {
            ensure!(
                entry.has_tag_name("visionSettings") || entry.has_tag_name("vision-settings"),
                "unexpected element <{}> in vision-settings.xml",
                entry.tag_name().name()
            );
            let parsed = Self::parse(entry)?;
            ensure!(
                ids.insert(parsed.id.to_lowercase()),
                "duplicate vision settings ID {:?}",
                parsed.id
            );
            settings.push(parsed);
        }
        Ok(settings)
    }

    fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "vision settings require an ID");
        let name = entry
            .attribute("name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let enabled = xml::bool_attr(entry, "enabled", false)?;
        let class_name = entry
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let kind = match short_class_name(class_name.as_deref()) {
            Some("BottomVisionSettings" | "OnnxBottomVisionSettings") => {
                VisionSettingsKind::Bottom(parse_bottom_settings(entry)?)
            }
            Some("FiducialVisionSettings") => {
                VisionSettingsKind::Fiducial(parse_fiducial_settings(entry)?)
            }
            _ => VisionSettingsKind::Unknown,
        };
        Ok(Self {
            id,
            name,
            enabled,
            class_name,
            pipeline: parse_pipeline(entry)?,
            pipeline_parameter_assignments: parse_pipeline_parameter_assignments(entry)?,
            kind,
        })
    }

    pub fn bottom(&self) -> Option<&BottomVisionSettings> {
        match &self.kind {
            VisionSettingsKind::Bottom(settings) => Some(settings),
            _ => None,
        }
    }

    pub fn bottom_mut(&mut self) -> Option<&mut BottomVisionSettings> {
        match &mut self.kind {
            VisionSettingsKind::Bottom(settings) => Some(settings),
            _ => None,
        }
    }

    pub fn fiducial(&self) -> Option<&FiducialVisionSettings> {
        match &self.kind {
            VisionSettingsKind::Fiducial(settings) => Some(settings),
            _ => None,
        }
    }

    pub fn fiducial_mut(&mut self) -> Option<&mut FiducialVisionSettings> {
        match &mut self.kind {
            VisionSettingsKind::Fiducial(settings) => Some(settings),
            _ => None,
        }
    }

    pub fn is_bottom(&self) -> bool {
        self.bottom().is_some()
    }

    pub fn is_fiducial(&self) -> bool {
        self.fiducial().is_some()
    }

    pub fn is_onnx(&self) -> bool {
        short_class_name(self.class_name.as_deref()) == Some("OnnxBottomVisionSettings")
    }

    /// Java's ONNX settings ignore the OpenCV pipeline. Other settings use it.
    pub fn use_pipeline(&self) -> bool {
        !self.is_onnx()
    }

    /// Java's stock settings are recognized by `"Stock"` in the ID.
    pub fn is_stock(&self) -> bool {
        self.id.contains("Stock")
    }
}

impl Identifiable for VisionSettings {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for VisionSettings {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn short_class_name(class_name: Option<&str>) -> Option<&str> {
    class_name.map(|value| value.rsplit('.').next().unwrap_or(value))
}

fn attr_any<'a>(node: Element<'a, '_>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| node.attribute(*name))
}

fn bool_attr_any(node: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    match attr_any(node, names) {
        Some(value) => xml::boolean(value).with_context(|| format!("invalid {}", names[0])),
        None => Ok(fallback),
    }
}

fn int_attr_any(node: Element<'_, '_>, names: &[&str], fallback: i32) -> Result<i32> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i32>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn number_attr_any(node: Element<'_, '_>, names: &[&str], fallback: f64) -> Result<f64> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(value)
}

fn parse_bottom_settings(entry: Element<'_, '_>) -> Result<BottomVisionSettings> {
    let defaults = BottomVisionSettings::default();
    let pre_rotate_usage = match attr_any(entry, &["pre-rotate-usage", "preRotateUsage"]) {
        Some(value) => PreRotateUsage::parse(value)?,
        None => defaults.pre_rotate_usage,
    };
    let check_part_size_method =
        match attr_any(entry, &["check-part-size-method", "checkPartSizeMethod"]) {
            Some(value) => PartSizeCheckMethod::parse(value)?,
            None => defaults.check_part_size_method,
        };
    let check_size_tolerance_percent = int_attr_any(
        entry,
        &["check-size-tolerance-percent", "checkSizeTolerancePercent"],
        defaults.check_size_tolerance_percent,
    )?;
    let max_rotation = match attr_any(entry, &["max-rotation", "maxRotation"]) {
        Some(value) => MaxRotation::parse(value)?,
        None => defaults.max_rotation,
    };
    let asymmetric = bool_attr_any(entry, &["asymmetric"], defaults.asymmetric)?;
    let vision_offset = match find_child(entry, &["vision-offset", "visionOffset"]) {
        Some(node) => parse_location_node(node).context("invalid bottom vision offset")?,
        None => defaults.vision_offset,
    };
    Ok(BottomVisionSettings {
        pre_rotate_usage,
        check_part_size_method,
        check_size_tolerance_percent,
        max_rotation,
        // Java's isAsymmetric() promotes a saved offset to asymmetric.
        asymmetric: asymmetric || vision_offset.is_initialized(),
        vision_offset,
    })
}

fn parse_fiducial_settings(entry: Element<'_, '_>) -> Result<FiducialVisionSettings> {
    let defaults = FiducialVisionSettings::default();
    let parallax_diameter = match find_child(entry, &["parallax-diameter", "parallaxDiameter"]) {
        Some(node) => parse_length_node(node).context("invalid parallax diameter")?,
        None => defaults.parallax_diameter,
    };
    let parallax_angle = number_attr_any(
        entry,
        &["parallax-angle", "parallaxAngle"],
        defaults.parallax_angle,
    )?;
    let max_vision_passes = int_attr_any(
        entry,
        &["max-vision-passes", "maxVisionPasses"],
        defaults.max_vision_passes,
    )?;
    let max_linear_offset = match find_child(entry, &["max-linear-offset", "maxLinearOffset"]) {
        Some(node) => parse_length_node(node).context("invalid maximum linear offset")?,
        None => defaults.max_linear_offset,
    };
    Ok(FiducialVisionSettings {
        parallax_diameter,
        parallax_angle,
        max_vision_passes,
        max_linear_offset,
    })
}

fn parse_length_node(node: Element<'_, '_>) -> Result<Length> {
    let units = match node.attribute("units") {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?,
        None => LengthUnit::Millimeters,
    };
    let raw = match node.attribute("value") {
        Some(raw) => raw,
        None => node.text().map(str::trim).unwrap_or("0"),
    };
    let value = if raw.is_empty() {
        0.0
    } else {
        raw.parse::<f64>()
            .with_context(|| format!("invalid length value {raw:?}"))?
    };
    ensure!(value.is_finite(), "non-finite length value");
    Ok(Length::new(value, units))
}

fn find_child<'a, 'input>(
    parent: Element<'a, 'input>,
    names: &[&str],
) -> Option<Element<'a, 'input>> {
    parent
        .children()
        .find(|node| node.is_element() && names.iter().any(|name| node.has_tag_name(*name)))
}

fn parse_pipeline(parent: Element<'_, '_>) -> Result<Option<VisionPipeline>> {
    let Some(node) = find_child(parent, &["cv-pipeline", "cvPipeline", "pipeline"]) else {
        return Ok(None);
    };
    let mut stages = Vec::new();
    for list in node.children().filter(|child| {
        child.is_element() && (child.has_tag_name("stages") || child.has_tag_name("stage"))
    }) {
        let entries = if list.has_tag_name("stages") {
            list.children()
                .filter(|child| child.is_element())
                .collect::<Vec<_>>()
        } else {
            vec![list]
        };
        for entry in entries {
            let class_name = entry
                .attribute("class")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let name = entry
                .attribute("name")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let enabled = xml::bool_attr(entry, "enabled", true)?;
            stages.push(PipelineStage {
                class_name,
                name,
                enabled,
            });
        }
    }
    Ok(Some(VisionPipeline { stages }))
}

fn parse_pipeline_parameter_assignments(
    parent: Element<'_, '_>,
) -> Result<Vec<PipelineParameterAssignment>> {
    let Some(list) = find_child(
        parent,
        &[
            "pipeline-parameter-assignments",
            "pipelineParameterAssignments",
        ],
    ) else {
        return Ok(Vec::new());
    };
    let mut assignments = Vec::new();
    let mut names = HashSet::new();
    for entry in list.children().filter(|node| node.is_element()) {
        if !entry.has_tag_name("entry") && !entry.has_tag_name("string") {
            // ElementMap serializations wrap entries in <entry>, but accept
            // direct children as key/value pairs from older files.
            let name = entry
                .attribute("key")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    entry
                        .text()
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                });
            if let Some(name) = name {
                ensure!(
                    names.insert(name.clone()),
                    "duplicate pipeline parameter assignment {name:?}"
                );
                let value = entry
                    .attribute("value")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
                assignments.push(PipelineParameterAssignment {
                    name,
                    value,
                    class_name: entry
                        .attribute("class")
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned),
                });
            }
            continue;
        }
        let mut children = entry.children().filter(|node| node.is_element());
        let name = if entry.has_tag_name("string") {
            entry
                .text()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        } else {
            children
                .next()
                .and_then(|node| {
                    (node.has_tag_name("string") || node.has_tag_name("key"))
                        .then(|| node.text().map(str::trim))
                        .flatten()
                        .filter(|value| !value.is_empty())
                })
                .or_else(|| {
                    entry
                        .attribute("key")
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                })
        };
        let Some(name) = name else {
            bail!("missing key in pipeline-parameter-assignments");
        };
        let name = name.to_owned();
        ensure!(
            names.insert(name.clone()),
            "duplicate pipeline parameter assignment {name:?}"
        );
        let value_node = children.next();
        let (value, class_name) = match value_node {
            Some(node) => (
                node.text()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                node.attribute("class")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
            ),
            None => (None, None),
        };
        assignments.push(PipelineParameterAssignment {
            name,
            value,
            class_name,
        });
    }
    Ok(assignments)
}

#[cfg(test)]
mod tests {
    use super::{
        MaxRotation, PartSizeCheckMethod, PreRotateUsage, VisionSettings, VisionSettingsKind,
    };

    #[test]
    fn parses_bottom_settings_and_pipeline_metadata() {
        let entries = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.BottomVisionSettings"
                    id="BVS_Custom" name="Custom Bottom" enabled="true"
                    pre-rotate-usage="AlwaysOn" check-part-size-method="BodySize"
                    check-size-tolerance-percent="35" max-rotation="Full" asymmetric="true">
                    <vision-offset units="Inches" x="0.5" y="0.25" z="1" rotation="45"/>
                    <cv-pipeline>
                        <stages>
                            <cv-stage class="example.Threshold" name="threshold" enabled="false"/>
                            <cv-stage class="example.Detect" name="detect"/>
                        </stages>
                    </cv-pipeline>
                    <pipelineParameterAssignments>
                        <entry><string>threshold</string><int>120</int></entry>
                        <entry><string>mask</string><object class="example.Mask"/></entry>
                    </pipelineParameterAssignments>
                </visionSettings>
            </openpnp-vision-settings>"#,
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        let settings = &entries[0];
        assert_eq!(settings.id, "BVS_Custom");
        assert_eq!(settings.name.as_deref(), Some("Custom Bottom"));
        assert!(settings.enabled);
        assert_eq!(
            settings.class_name.as_deref(),
            Some("org.openpnp.model.BottomVisionSettings")
        );
        let bottom = settings.bottom().unwrap();
        assert_eq!(bottom.pre_rotate_usage, PreRotateUsage::AlwaysOn);
        assert_eq!(bottom.check_part_size_method, PartSizeCheckMethod::BodySize);
        assert_eq!(bottom.check_size_tolerance_percent, 35);
        assert_eq!(bottom.max_rotation, MaxRotation::Full);
        assert!(bottom.asymmetric);
        assert_eq!(bottom.vision_offset.x(), 0.5);
        assert_eq!(
            bottom.vision_offset.units(),
            Some(super::LengthUnit::Inches)
        );
        let pipeline = settings.pipeline.as_ref().unwrap();
        assert_eq!(pipeline.stages.len(), 2);
        assert_eq!(pipeline.stages[0].name.as_deref(), Some("threshold"));
        assert!(!pipeline.stages[0].enabled);
        assert!(pipeline.stages[1].enabled);
        assert_eq!(settings.pipeline_parameter_assignments.len(), 2);
        assert_eq!(settings.pipeline_parameter_assignments[0].name, "threshold");
        assert_eq!(
            settings.pipeline_parameter_assignments[0].value.as_deref(),
            Some("120")
        );
        assert_eq!(
            settings.pipeline_parameter_assignments[1]
                .class_name
                .as_deref(),
            Some("example.Mask")
        );
        assert!(settings.use_pipeline());
    }

    #[test]
    fn parses_fiducial_settings_legacy_element_name_and_defaults() {
        let entries = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <vision-settings class="org.openpnp.model.FiducialVisionSettings"
                    id="FVS_Custom" parallaxAngle="1.5" maxVisionPasses="7">
                    <parallaxDiameter units="Mils" value="100"/>
                    <max-linear-offset units="Microns" value="500"/>
                </vision-settings>
                <visionSettings class="org.openpnp.model.FiducialVisionSettings" id="FVS_Default"/>
                <visionSettings class="org.openpnp.model.BottomVisionSettings" id="BVS_Default"/>
            </openpnp-vision-settings>"#,
        )
        .unwrap();
        let custom = &entries[0];
        assert!(!custom.enabled);
        let fiducial = custom.fiducial().unwrap();
        assert_eq!(
            fiducial.parallax_diameter.units(),
            Some(super::LengthUnit::Mils)
        );
        assert_eq!(fiducial.parallax_angle, 1.5);
        assert_eq!(fiducial.max_vision_passes, 7);
        assert_eq!(
            fiducial.max_linear_offset.units(),
            Some(super::LengthUnit::Microns)
        );
        let defaults = entries[1].fiducial().unwrap();
        assert_eq!(defaults.max_vision_passes, 3);
        assert_eq!(
            defaults.max_linear_offset,
            super::Length::new(0.2, super::LengthUnit::Millimeters)
        );
        let bottom = entries[2].bottom().unwrap();
        assert_eq!(bottom.pre_rotate_usage, PreRotateUsage::Default);
        assert_eq!(bottom.check_size_tolerance_percent, 20);
        assert!(!bottom.asymmetric);
    }

    #[test]
    fn distinguishes_onnx_and_unknown_classes() {
        let entries = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.OnnxBottomVisionSettings" id="OBV_1"/>
                <visionSettings class="example.CustomVision" id="Custom_1" enabled="true"/>
            </openpnp-vision-settings>"#,
        )
        .unwrap();
        assert!(entries[0].is_onnx());
        assert!(!entries[0].use_pipeline());
        assert!(entries[0].is_bottom());
        assert!(entries[1].use_pipeline());
        assert_eq!(
            entries[1].class_name.as_deref(),
            Some("example.CustomVision")
        );
        assert!(matches!(entries[1].kind, VisionSettingsKind::Unknown));
        assert!(entries[1].bottom().is_none());
        assert!(entries[1].fiducial().is_none());
    }

    #[test]
    fn rejects_duplicate_ids_missing_id_and_malformed_values() {
        let duplicate = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.BottomVisionSettings" id="BVS_Default"/>
                <visionSettings class="org.openpnp.model.FiducialVisionSettings" id="bvs_default"/>
            </openpnp-vision-settings>"#,
        )
        .unwrap_err();
        assert!(format!("{duplicate:#}").contains("duplicate vision settings ID"));

        let missing = VisionSettings::from_xml(
            r#"<openpnp-vision-settings><visionSettings class="org.openpnp.model.BottomVisionSettings"/></openpnp-vision-settings>"#,
        )
        .unwrap_err();
        assert!(format!("{missing:#}").contains("requires id"));

        let bad_enum = VisionSettings::from_xml(
            r#"<openpnp-vision-settings><visionSettings class="org.openpnp.model.BottomVisionSettings" id="B" max-rotation="Sideways"/></openpnp-vision-settings>"#,
        )
        .unwrap_err();
        assert!(format!("{bad_enum:#}").contains("invalid max-rotation"));

        let bad_units = VisionSettings::from_xml(
            r#"<openpnp-vision-settings><visionSettings class="org.openpnp.model.FiducialVisionSettings" id="F"><parallax-diameter units="Parsecs" value="1"/></visionSettings></openpnp-vision-settings>"#,
        )
        .unwrap_err();
        assert!(format!("{bad_units:#}").contains("invalid units"));
    }
}
