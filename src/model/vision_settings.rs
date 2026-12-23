//! Vision settings model ported from `org.openpnp.model.AbstractVisionSettings`,
//! `BottomVisionSettings`, `FiducialVisionSettings` and
//! `OnnxBottomVisionSettings`.
//!
//! The full OpenCV execution engine is not ported yet, but the saved pipeline
//! structure (`CvPipeline` / `CvStage` from `org.openpnp.vision.pipeline`) is
//! ported as a typed, editable model with legacy XML round-tripping. Unknown
//! stage properties and nested XML values are preserved.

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

/// One XML attribute preserved in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineAttribute {
    pub name: String,
    pub value: String,
}

/// Whether a stage property was stored as an XML attribute or a child element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelinePropertyKind {
    Attribute,
    Element,
}

/// A saved RGBA color value (`<color r="..." g="..." b="..." a="..."/>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipelineColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// A saved OpenPnP location value. Missing coordinates stay missing so the
/// original XML shape is preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineLocation {
    pub units: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub rotation: Option<f64>,
}

/// A nested XML node preserved inside an unknown object property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineXmlNode {
    pub name: String,
    pub attributes: Vec<PipelineAttribute>,
    pub text: Option<String>,
    pub children: Vec<PipelineXmlNode>,
}

/// A generic nested object property. All attributes, text and child elements
/// are retained so unknown stage data round-trips losslessly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineObject {
    pub attributes: Vec<PipelineAttribute>,
    pub text: Option<String>,
    pub children: Vec<PipelineXmlNode>,
}

impl PipelineObject {
    /// The saved XML `class` attribute, if present.
    pub fn class_name(&self) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == "class")
            .map(|attribute| attribute.value.as_str())
    }
}

/// Typed value of a stage property. Scalar values are parsed where the XML
/// representation is clear; colors, locations and arbitrary nested objects have
/// dedicated representations so callers can inspect or edit them.
#[derive(Clone, Debug, PartialEq)]
pub enum PipelineValue {
    String(String),
    Integer(i64),
    Number(f64),
    Boolean(bool),
    Color(PipelineColor),
    Location(PipelineLocation),
    Object(PipelineObject),
}

impl PipelineValue {
    pub fn is_scalar(&self) -> bool {
        matches!(
            self,
            Self::String(_) | Self::Integer(_) | Self::Number(_) | Self::Boolean(_)
        )
    }
}

/// One editable stage property in its original XML order.
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineProperty {
    pub name: String,
    pub kind: PipelinePropertyKind,
    pub value: PipelineValue,
}

/// One stage in a saved vision pipeline, mirroring `CvStage`.
#[derive(Clone, Debug, PartialEq)]
pub struct CvStage {
    pub class_name: String,
    pub name: String,
    pub enabled: bool,
    pub properties: Vec<PipelineProperty>,
}

impl CvStage {
    pub fn new(class_name: impl Into<String>, name: impl Into<String>) -> Result<Self> {
        let stage = Self {
            class_name: class_name.into(),
            name: name.into(),
            enabled: true,
            properties: Vec::new(),
        };
        stage.validate()?;
        Ok(stage)
    }

    pub fn property(&self, name: &str) -> Option<&PipelineProperty> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }

    pub fn property_mut(&mut self, name: &str) -> Option<&mut PipelineProperty> {
        self.properties
            .iter_mut()
            .find(|property| property.name == name)
    }

    pub fn property_value(&self, name: &str) -> Option<&PipelineValue> {
        self.property(name).map(|property| &property.value)
    }

    pub fn string_property(&self, name: &str) -> Option<&str> {
        match self.property_value(name) {
            Some(PipelineValue::String(value)) => Some(value),
            _ => None,
        }
    }

    pub fn integer_property(&self, name: &str) -> Option<i64> {
        match self.property_value(name) {
            Some(PipelineValue::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn number_property(&self, name: &str) -> Option<f64> {
        match self.property_value(name) {
            Some(PipelineValue::Number(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn boolean_property(&self, name: &str) -> Option<bool> {
        match self.property_value(name) {
            Some(PipelineValue::Boolean(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn color_property(&self, name: &str) -> Option<&PipelineColor> {
        match self.property_value(name) {
            Some(PipelineValue::Color(value)) => Some(value),
            _ => None,
        }
    }

    pub fn location_property(&self, name: &str) -> Option<&PipelineLocation> {
        match self.property_value(name) {
            Some(PipelineValue::Location(value)) => Some(value),
            _ => None,
        }
    }

    pub fn object_property(&self, name: &str) -> Option<&PipelineObject> {
        match self.property_value(name) {
            Some(PipelineValue::Object(value)) => Some(value),
            _ => None,
        }
    }

    pub fn set_string_property(&mut self, name: &str, value: impl Into<String>) -> Result<()> {
        self.set_property(name, PipelineValue::String(value.into()))
    }

    pub fn set_integer_property(&mut self, name: &str, value: i64) -> Result<()> {
        self.set_property(name, PipelineValue::Integer(value))
    }

    pub fn set_number_property(&mut self, name: &str, value: f64) -> Result<()> {
        self.set_property(name, PipelineValue::Number(value))
    }

    pub fn set_boolean_property(&mut self, name: &str, value: bool) -> Result<()> {
        self.set_property(name, PipelineValue::Boolean(value))
    }

    pub fn set_color_property(&mut self, name: &str, channels: [u8; 4]) -> Result<()> {
        self.set_property(
            name,
            PipelineValue::Color(PipelineColor {
                r: channels[0],
                g: channels[1],
                b: channels[2],
                a: channels[3],
            }),
        )
    }

    /// Replace an existing property in place or append a new one. Existing
    /// properties keep their XML kind; new scalar properties become attributes
    /// and new color/location/object properties become child elements.
    pub fn set_property(&mut self, name: &str, value: PipelineValue) -> Result<()> {
        ensure!(
            valid_xml_name(name),
            "invalid pipeline stage property name {name:?}"
        );
        validate_pipeline_value(&value)?;
        if let Some(property) = self.property_mut(name) {
            ensure!(
                property.kind != PipelinePropertyKind::Attribute || value.is_scalar(),
                "attribute property {name:?} requires a scalar value"
            );
            property.value = value;
            return Ok(());
        }
        let kind = if value.is_scalar() {
            PipelinePropertyKind::Attribute
        } else {
            PipelinePropertyKind::Element
        };
        let property = PipelineProperty {
            name: name.to_owned(),
            kind,
            value,
        };
        if kind == PipelinePropertyKind::Attribute {
            let index = self
                .properties
                .iter()
                .position(|property| property.kind == PipelinePropertyKind::Element)
                .unwrap_or(self.properties.len());
            self.properties.insert(index, property);
        } else {
            self.properties.push(property);
        }
        Ok(())
    }

    pub fn remove_property(&mut self, name: &str) -> Result<PipelineProperty> {
        let index = self
            .properties
            .iter()
            .position(|property| property.name == name)
            .with_context(|| format!("missing pipeline stage property {name:?}"))?;
        Ok(self.properties.remove(index))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.class_name.trim().is_empty(),
            "pipeline stage requires a class name"
        );
        validate_stage_name(&self.name)?;
        let mut names = HashSet::new();
        for property in &self.properties {
            ensure!(
                valid_xml_name(&property.name),
                "invalid pipeline stage property name {:?}",
                property.name
            );
            ensure!(
                property.kind != PipelinePropertyKind::Attribute || property.value.is_scalar(),
                "attribute property {:?} requires a scalar value",
                property.name
            );
            ensure!(
                names.insert(property.name.as_str()),
                "duplicate pipeline stage property {:?}",
                property.name
            );
            validate_pipeline_value(&property.value)?;
        }
        Ok(())
    }
}

/// Structural vision pipeline mirroring `org.openpnp.vision.pipeline.CvPipeline`.
///
/// The ordered `stages` list is editable through the methods below. OpenCV
/// execution is not part of this model yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CvPipeline {
    pub stages: Vec<CvStage>,
    /// Unknown wrapper attributes and child elements kept for round-tripping.
    pub attributes: Vec<PipelineAttribute>,
    pub extra_elements: Vec<PipelineXmlNode>,
}

/// Backward-compatible alias for the ported pipeline model.
pub type VisionPipeline = CvPipeline;
/// Backward-compatible alias for the ported stage model.
pub type PipelineStage = CvStage;

impl CvPipeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a standalone pipeline XML document. Accepts the legacy
    /// `<cv-pipeline>`, `<cvPipeline>` and `<pipeline>` wrapper names.
    pub fn from_xml_str(source: &str) -> Result<Self> {
        let document = roxmltree::Document::parse(source).context("parsing vision pipeline XML")?;
        Self::parse_node(document.root_element()).context("reading vision pipeline")
    }

    pub(crate) fn parse_node(node: Element<'_, '_>) -> Result<Self> {
        let tag = node.tag_name().name();
        ensure!(
            matches!(tag, "cv-pipeline" | "cvPipeline" | "pipeline"),
            "expected <cv-pipeline>, found <{tag}>"
        );
        let attributes = element_attributes(node);
        let mut stages = Vec::new();
        let mut extra_elements = Vec::new();
        for child in node.children().filter(|child| child.is_element()) {
            match child.tag_name().name() {
                "stages" => {
                    for entry in child.children().filter(|entry| entry.is_element()) {
                        ensure!(
                            matches!(entry.tag_name().name(), "cv-stage" | "stage"),
                            "unexpected <{}> in pipeline stages",
                            entry.tag_name().name()
                        );
                        stages.push(parse_stage(entry)?);
                    }
                }
                "cv-stage" | "stage" => stages.push(parse_stage(child)?),
                _ => extra_elements.push(parse_xml_node(child)?),
            }
        }
        let pipeline = Self {
            stages,
            attributes,
            extra_elements,
        };
        pipeline.validate()?;
        Ok(pipeline)
    }

    pub fn stage(&self, name: &str) -> Option<&CvStage> {
        self.stages.iter().find(|stage| stage.name == name)
    }

    pub fn stage_mut(&mut self, name: &str) -> Option<&mut CvStage> {
        self.stages.iter_mut().find(|stage| stage.name == name)
    }

    /// Append a stage. Stage names must be non-empty and unique within the
    /// pipeline, matching Java's documented unique-name contract.
    pub fn add_stage(&mut self, stage: CvStage) -> Result<()> {
        self.insert_stage(self.stages.len(), stage)
    }

    pub fn insert_stage(&mut self, index: usize, stage: CvStage) -> Result<()> {
        stage.validate()?;
        ensure!(
            index <= self.stages.len(),
            "stage index {index} exceeds pipeline length {}",
            self.stages.len()
        );
        ensure!(
            self.stage(&stage.name).is_none(),
            "duplicate pipeline stage name {:?}",
            stage.name
        );
        self.stages.insert(index, stage);
        Ok(())
    }

    pub fn remove_stage(&mut self, name: &str) -> Result<CvStage> {
        let index = self
            .stages
            .iter()
            .position(|stage| stage.name == name)
            .with_context(|| format!("missing pipeline stage {name:?}"))?;
        Ok(self.stages.remove(index))
    }

    pub fn reorder_stage(&mut self, from: usize, to: usize) -> Result<()> {
        ensure!(
            from < self.stages.len(),
            "source stage index {from} exceeds pipeline length {}",
            self.stages.len()
        );
        ensure!(
            to < self.stages.len(),
            "destination stage index {to} exceeds pipeline length {}",
            self.stages.len()
        );
        if from != to {
            let stage = self.stages.remove(from);
            self.stages.insert(to, stage);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        let mut names = HashSet::new();
        for stage in &self.stages {
            stage.validate()?;
            ensure!(
                names.insert(stage.name.as_str()),
                "duplicate pipeline stage name {:?}",
                stage.name
            );
        }
        for attribute in &self.attributes {
            ensure!(
                valid_xml_name(&attribute.name),
                "invalid pipeline attribute name {:?}",
                attribute.name
            );
        }
        for node in &self.extra_elements {
            validate_xml_node(node)?;
        }
        Ok(())
    }

    /// Serialize in the Java-compatible `<cv-pipeline>` shape.
    pub fn to_xml_string(&self) -> Result<String> {
        self.to_xml_string_with_root("cv-pipeline")
    }

    /// Serialize using an explicit legacy wrapper name (`cv-pipeline`,
    /// `cvPipeline` or `pipeline`).
    pub fn to_xml_string_with_root(&self, root: &str) -> Result<String> {
        ensure!(
            matches!(root, "cv-pipeline" | "cvPipeline" | "pipeline"),
            "invalid pipeline root element {root:?}"
        );
        self.validate()?;
        let mut out = String::new();
        out.push('<');
        out.push_str(root);
        for attribute in &self.attributes {
            out.push(' ');
            out.push_str(&attribute.name);
            out.push_str("=\"");
            out.push_str(&xml::attribute_value(&attribute.value)?);
            out.push('"');
        }
        out.push_str(">\n");
        if self.stages.is_empty() {
            out.push_str("  <stages/>\n");
        } else {
            out.push_str("  <stages>\n");
            for stage in &self.stages {
                serialize_stage(&mut out, stage, 4)?;
            }
            out.push_str("  </stages>\n");
        }
        for node in &self.extra_elements {
            serialize_xml_node(&mut out, node, 2)?;
        }
        out.push_str("</");
        out.push_str(root);
        out.push_str(">\n");
        Ok(out)
    }
}

fn validate_stage_name(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty(), "pipeline stage requires a name");
    ensure!(
        !name.chars().any(|ch| ch == '\0' || ch == '<' || ch == '&'),
        "invalid pipeline stage name {name:?}"
    );
    Ok(())
}

fn valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

fn validate_pipeline_value(value: &PipelineValue) -> Result<()> {
    match value {
        PipelineValue::Number(number) => {
            ensure!(number.is_finite(), "non-finite pipeline number");
        }
        PipelineValue::String(text) => {
            xml::attribute_value(text)?;
        }
        PipelineValue::Location(location) => {
            for coordinate in [location.x, location.y, location.z, location.rotation]
                .into_iter()
                .flatten()
            {
                ensure!(coordinate.is_finite(), "non-finite pipeline location");
            }
            if let Some(units) = &location.units {
                xml::attribute_value(units)?;
            }
        }
        PipelineValue::Object(object) => {
            validate_attributes(&object.attributes)?;
            if let Some(text) = &object.text {
                xml::attribute_value(text)?;
            }
            for child in &object.children {
                validate_xml_node(child)?;
            }
        }
        PipelineValue::Integer(_) | PipelineValue::Boolean(_) | PipelineValue::Color(_) => {}
    }
    Ok(())
}

fn validate_attributes(attributes: &[PipelineAttribute]) -> Result<()> {
    let mut names = HashSet::new();
    for attribute in attributes {
        ensure!(
            valid_xml_name(&attribute.name),
            "invalid XML attribute name {:?}",
            attribute.name
        );
        ensure!(
            names.insert(attribute.name.as_str()),
            "duplicate XML attribute {:?}",
            attribute.name
        );
        xml::attribute_value(&attribute.value)?;
    }
    Ok(())
}

fn validate_xml_node(node: &PipelineXmlNode) -> Result<()> {
    ensure!(
        valid_xml_name(&node.name),
        "invalid XML element name {:?}",
        node.name
    );
    validate_attributes(&node.attributes)?;
    if let Some(text) = &node.text {
        xml::attribute_value(text)?;
    }
    for child in &node.children {
        validate_xml_node(child)?;
    }
    Ok(())
}

fn element_attributes(node: Element<'_, '_>) -> Vec<PipelineAttribute> {
    node.attributes()
        .map(|attribute| PipelineAttribute {
            name: attribute.name().to_owned(),
            value: attribute.value().to_owned(),
        })
        .collect()
}

fn direct_text(node: Element<'_, '_>) -> Option<String> {
    let mut text = String::new();
    for child in node.children().filter(|child| child.is_text()) {
        if let Some(value) = child.text() {
            text.push_str(value);
        }
    }
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_xml_node(node: Element<'_, '_>) -> Result<PipelineXmlNode> {
    if let Some(attribute) = node
        .attributes()
        .find(|attribute| attribute.namespace().is_some())
    {
        anyhow::bail!(
            "namespaced pipeline attribute {:?} is unsupported",
            attribute.name()
        );
    }
    let attributes = element_attributes(node);
    validate_attributes(&attributes)
        .with_context(|| format!("element <{}>", node.tag_name().name()))?;
    let children = node
        .children()
        .filter(|child| child.is_element())
        .map(parse_xml_node)
        .collect::<Result<Vec<_>>>()?;
    Ok(PipelineXmlNode {
        name: node.tag_name().name().to_owned(),
        attributes,
        text: direct_text(node),
        children,
    })
}

fn parse_stage(node: Element<'_, '_>) -> Result<CvStage> {
    let class_name = node
        .attribute("class")
        .context("pipeline stage requires class")?
        .trim();
    ensure!(!class_name.is_empty(), "pipeline stage requires class");
    let name = node
        .attribute("name")
        .context("pipeline stage requires name")?
        .trim();
    validate_stage_name(name)?;
    let enabled = xml::bool_attr(node, "enabled", true)?;
    let mut properties = Vec::new();
    for attribute in node.attributes() {
        if matches!(attribute.name(), "class" | "name" | "enabled") {
            continue;
        }
        ensure!(
            valid_xml_name(attribute.name()),
            "invalid pipeline stage property name {:?}",
            attribute.name()
        );
        properties.push(PipelineProperty {
            name: attribute.name().to_owned(),
            kind: PipelinePropertyKind::Attribute,
            value: parse_scalar_attribute(attribute.value()),
        });
    }
    for child in node.children().filter(|child| child.is_element()) {
        ensure!(
            child
                .attributes()
                .all(|attribute| attribute.namespace().is_none()),
            "namespaced pipeline property {:?} is unsupported",
            child.tag_name().name()
        );
        let name = child.tag_name().name().to_owned();
        ensure!(
            valid_xml_name(&name),
            "invalid pipeline stage property name {name:?}"
        );
        properties.push(PipelineProperty {
            name,
            kind: PipelinePropertyKind::Element,
            value: parse_property_value(child)?,
        });
    }
    let stage = CvStage {
        class_name: class_name.to_owned(),
        name: name.to_owned(),
        enabled,
        properties,
    };
    stage.validate()?;
    Ok(stage)
}

fn parse_scalar_attribute(raw: &str) -> PipelineValue {
    match raw {
        "true" => return PipelineValue::Boolean(true),
        "false" => return PipelineValue::Boolean(false),
        _ => {}
    }
    if let Ok(integer) = raw.parse::<i64>() {
        if integer.to_string() == raw {
            return PipelineValue::Integer(integer);
        }
        return PipelineValue::String(raw.to_owned());
    }
    if raw.contains(['.', 'e', 'E']) {
        if let Ok(number) = raw.parse::<f64>() {
            if number.is_finite() {
                return PipelineValue::Number(number);
            }
        }
    }
    PipelineValue::String(raw.to_owned())
}

fn parse_property_value(node: Element<'_, '_>) -> Result<PipelineValue> {
    if let Some(color) = parse_color_value(node)? {
        return Ok(PipelineValue::Color(color));
    }
    if let Some(location) = parse_location_value(node)? {
        return Ok(PipelineValue::Location(location));
    }
    let attributes = element_attributes(node);
    validate_attributes(&attributes)
        .with_context(|| format!("stage property <{}>", node.tag_name().name()))?;
    let text = direct_text(node);
    let children = node
        .children()
        .filter(|child| child.is_element())
        .map(parse_xml_node)
        .collect::<Result<Vec<_>>>()?;
    if children.is_empty() && attributes.is_empty() {
        let tag = node.tag_name().name();
        match tag {
            "string" => return Ok(PipelineValue::String(text.unwrap_or_default())),
            "int" | "integer" | "long" | "short" => {
                if let Some(raw) = &text {
                    if let Ok(integer) = raw.parse::<i64>() {
                        if integer.to_string() == *raw {
                            return Ok(PipelineValue::Integer(integer));
                        }
                    }
                }
            }
            "double" | "float" | "number" => {
                if let Some(raw) = &text {
                    if let Ok(number) = raw.parse::<f64>() {
                        if number.is_finite() {
                            return Ok(PipelineValue::Number(number));
                        }
                    }
                }
            }
            "boolean" | "bool" => {
                if let Some(raw) = &text {
                    if let Ok(value) = xml::boolean(raw) {
                        return Ok(PipelineValue::Boolean(value));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(PipelineValue::Object(PipelineObject {
        attributes,
        text,
        children,
    }))
}

fn parse_color_value(node: Element<'_, '_>) -> Result<Option<PipelineColor>> {
    let tag = node.tag_name().name();
    if !(tag == "color" || tag.ends_with("-color") || tag.ends_with("Color"))
        || node.children().any(|child| child.is_element())
        || direct_text(node).is_some()
    {
        return Ok(None);
    }
    let attributes = element_attributes(node);
    if attributes.len() != 4 {
        return Ok(None);
    }
    let mut channels: [Option<u8>; 4] = [None; 4];
    for attribute in &attributes {
        let index = match attribute.name.as_str() {
            "r" => 0,
            "g" => 1,
            "b" => 2,
            "a" => 3,
            _ => return Ok(None),
        };
        let channel = attribute
            .value
            .parse::<i32>()
            .with_context(|| format!("invalid color channel {}", attribute.name))?;
        ensure!(
            (0..=255).contains(&channel),
            "color channel {} is out of range: {channel}",
            attribute.name
        );
        ensure!(
            channels[index].is_none(),
            "duplicate color channel {}",
            attribute.name
        );
        channels[index] = Some(channel as u8);
    }
    match channels {
        [Some(r), Some(g), Some(b), Some(a)] => Ok(Some(PipelineColor { r, g, b, a })),
        _ => Ok(None),
    }
}

fn parse_location_value(node: Element<'_, '_>) -> Result<Option<PipelineLocation>> {
    if node.tag_name().name() != "location"
        || node.children().any(|child| child.is_element())
        || direct_text(node).is_some()
    {
        return Ok(None);
    }
    let attributes = element_attributes(node);
    if attributes.is_empty() {
        return Ok(None);
    }
    let mut location = PipelineLocation {
        units: None,
        x: None,
        y: None,
        z: None,
        rotation: None,
    };
    for attribute in &attributes {
        match attribute.name.as_str() {
            "units" => location.units = Some(attribute.value.clone()),
            name @ ("x" | "y" | "z" | "rotation") => {
                let value = attribute
                    .value
                    .parse::<f64>()
                    .with_context(|| format!("invalid location {name} {}", attribute.value))?;
                ensure!(value.is_finite(), "non-finite location {name}");
                match name {
                    "x" => location.x = Some(value),
                    "y" => location.y = Some(value),
                    "z" => location.z = Some(value),
                    _ => location.rotation = Some(value),
                }
            }
            _ => return Ok(None),
        }
    }
    if location.x.is_none()
        && location.y.is_none()
        && location.z.is_none()
        && location.rotation.is_none()
    {
        return Ok(None);
    }
    Ok(Some(location))
}

fn scalar_text(value: &PipelineValue) -> Option<String> {
    match value {
        PipelineValue::String(text) => Some(text.clone()),
        PipelineValue::Integer(integer) => Some(integer.to_string()),
        PipelineValue::Number(number) if number.is_finite() => Some(format_number(*number)),
        PipelineValue::Boolean(value) => Some(value.to_string()),
        _ => None,
    }
}

fn format_number(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{number:.1}")
    } else {
        number.to_string()
    }
}

fn serialize_stage(out: &mut String, stage: &CvStage, indent: usize) -> Result<()> {
    stage.validate()?;
    let pad = " ".repeat(indent);
    out.push_str(&pad);
    out.push_str("<cv-stage class=\"");
    out.push_str(&xml::attribute_value(&stage.class_name)?);
    out.push_str("\" name=\"");
    out.push_str(&xml::attribute_value(&stage.name)?);
    out.push_str("\" enabled=\"");
    out.push_str(if stage.enabled { "true" } else { "false" });
    out.push('"');
    for property in stage
        .properties
        .iter()
        .filter(|property| property.kind == PipelinePropertyKind::Attribute)
    {
        let Some(text) = scalar_text(&property.value) else {
            anyhow::bail!("attribute {:?} requires a scalar value", property.name);
        };
        out.push(' ');
        out.push_str(&property.name);
        out.push_str("=\"");
        out.push_str(&xml::attribute_value(&text)?);
        out.push('"');
    }
    let elements = stage
        .properties
        .iter()
        .filter(|property| property.kind == PipelinePropertyKind::Element)
        .collect::<Vec<_>>();
    if elements.is_empty() {
        out.push_str("/>\n");
        return Ok(());
    }
    out.push_str(">\n");
    for property in elements {
        serialize_property_element(out, property, indent + 2)?;
    }
    out.push_str(&pad);
    out.push_str("</cv-stage>\n");
    Ok(())
}

fn serialize_property_element(
    out: &mut String,
    property: &PipelineProperty,
    indent: usize,
) -> Result<()> {
    validate_pipeline_value(&property.value)?;
    let pad = " ".repeat(indent);
    out.push_str(&pad);
    out.push('<');
    out.push_str(&property.name);
    match &property.value {
        PipelineValue::String(text) => {
            out.push('>');
            out.push_str(&escape_text(text)?);
            out.push_str("</");
            out.push_str(&property.name);
            out.push_str(">\n");
        }
        PipelineValue::Integer(_) | PipelineValue::Number(_) | PipelineValue::Boolean(_) => {
            let text = scalar_text(&property.value).context("scalar property text")?;
            out.push('>');
            out.push_str(&escape_text(&text)?);
            out.push_str("</");
            out.push_str(&property.name);
            out.push_str(">\n");
        }
        PipelineValue::Color(color) => {
            out.push_str(&format!(
                " r=\"{}\" g=\"{}\" b=\"{}\" a=\"{}\"/>\n",
                color.r, color.g, color.b, color.a
            ));
        }
        PipelineValue::Location(location) => {
            write_location_attributes(out, location)?;
            out.push_str("/>\n");
        }
        PipelineValue::Object(object) => {
            for attribute in &object.attributes {
                out.push(' ');
                out.push_str(&attribute.name);
                out.push_str("=\"");
                out.push_str(&xml::attribute_value(&attribute.value)?);
                out.push('"');
            }
            write_object_body(out, &object.text, &object.children, &property.name, indent)?;
        }
    }
    Ok(())
}

fn write_object_body(
    out: &mut String,
    text: &Option<String>,
    children: &[PipelineXmlNode],
    tag: &str,
    indent: usize,
) -> Result<()> {
    if children.is_empty() {
        if let Some(text) = text {
            out.push('>');
            out.push_str(&escape_text(text)?);
            out.push_str("</");
            out.push_str(tag);
            out.push_str(">\n");
        } else {
            out.push_str("/>\n");
        }
        return Ok(());
    }
    out.push_str(">\n");
    if let Some(text) = text {
        let pad = " ".repeat(indent + 2);
        out.push_str(&pad);
        out.push_str(&escape_text(text)?);
        out.push('\n');
    }
    for child in children {
        serialize_xml_node(out, child, indent + 2)?;
    }
    let pad = " ".repeat(indent);
    out.push_str(&pad);
    out.push_str("</");
    out.push_str(tag);
    out.push_str(">\n");
    Ok(())
}

fn write_location_attributes(out: &mut String, location: &PipelineLocation) -> Result<()> {
    if let Some(units) = &location.units {
        out.push_str(" units=\"");
        out.push_str(&xml::attribute_value(units)?);
        out.push('"');
    }
    for (name, value) in [
        ("x", location.x),
        ("y", location.y),
        ("z", location.z),
        ("rotation", location.rotation),
    ] {
        if let Some(value) = value {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            out.push_str(&format_number(value));
            out.push('"');
        }
    }
    Ok(())
}

fn serialize_xml_node(out: &mut String, node: &PipelineXmlNode, indent: usize) -> Result<()> {
    validate_xml_node(node)?;
    let pad = " ".repeat(indent);
    out.push_str(&pad);
    out.push('<');
    out.push_str(&node.name);
    for attribute in &node.attributes {
        out.push(' ');
        out.push_str(&attribute.name);
        out.push_str("=\"");
        out.push_str(&xml::attribute_value(&attribute.value)?);
        out.push('"');
    }
    write_object_body(out, &node.text, &node.children, &node.name, indent)?;
    Ok(())
}

fn escape_text(text: &str) -> Result<String> {
    // Use the shared escape validation first so control characters are rejected
    // consistently, then produce element text without unnecessary quote escapes.
    let _ = xml::attribute_value(text)?;
    Ok(text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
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

fn parse_pipeline(parent: Element<'_, '_>) -> Result<Option<CvPipeline>> {
    let Some(node) = find_child(parent, &["cv-pipeline", "cvPipeline", "pipeline"]) else {
        return Ok(None);
    };
    CvPipeline::parse_node(node)
        .map(Some)
        .context("invalid vision pipeline")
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
        CvPipeline, CvStage, MaxRotation, PartSizeCheckMethod, PipelineAttribute, PipelineColor,
        PipelinePropertyKind, PipelineValue, PreRotateUsage, VisionSettings, VisionSettingsKind,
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
        assert_eq!(pipeline.stages[0].name, "threshold");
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

    #[test]
    fn parses_full_pipeline_stages_properties_and_nested_values() {
        let pipeline = CvPipeline::from_xml_str(
            r#"<cv-pipeline extra="keep">
                <stages>
                    <cv-stage class="org.openpnp.vision.pipeline.stages.DrawCircles"
                              name="display" enabled="false" thickness="2" dp="1.25"
                              auto="false" label="hello">
                        <color r="255" g="0" b="51" a="255"/>
                        <center-color r="0" g="204" b="255" a="255"/>
                        <location units="Millimeters" x="1.5" y="-2" z="3" rotation="45"/>
                        <unknown class="example.Custom"><nested flag="true">text</nested></unknown>
                        <string>keep</string>
                        <int>120</int>
                        <double>2.5</double>
                        <boolean>true</boolean>
                        <light class="java.lang.Boolean">true</light>
                    </cv-stage>
                    <cv-stage class="example.Empty" name="second"/>
                </stages>
                <future-wrapper/>
            </cv-pipeline>"#,
        )
        .unwrap();
        assert_eq!(
            pipeline.attributes,
            [PipelineAttribute {
                name: "extra".to_owned(),
                value: "keep".to_owned(),
            }]
        );
        assert_eq!(pipeline.extra_elements.len(), 1);
        assert_eq!(pipeline.extra_elements[0].name, "future-wrapper");
        let stage = pipeline.stage("display").unwrap();
        assert!(!stage.enabled);
        assert_eq!(
            stage.property("thickness").unwrap().kind,
            PipelinePropertyKind::Attribute
        );
        assert_eq!(stage.integer_property("thickness"), Some(2));
        assert_eq!(stage.number_property("dp"), Some(1.25));
        assert_eq!(stage.boolean_property("auto"), Some(false));
        assert_eq!(stage.string_property("label"), Some("hello"));
        assert_eq!(
            stage.color_property("color"),
            Some(&PipelineColor {
                r: 255,
                g: 0,
                b: 51,
                a: 255,
            })
        );
        assert_eq!(
            stage.property("center-color").unwrap().kind,
            PipelinePropertyKind::Element
        );
        assert_eq!(
            stage.color_property("center-color"),
            Some(&PipelineColor {
                r: 0,
                g: 204,
                b: 255,
                a: 255,
            })
        );
        let location = stage.location_property("location").unwrap();
        assert_eq!(location.units.as_deref(), Some("Millimeters"));
        assert_eq!(location.x, Some(1.5));
        assert_eq!(location.y, Some(-2.0));
        assert_eq!(location.z, Some(3.0));
        assert_eq!(location.rotation, Some(45.0));
        let object = stage.object_property("unknown").unwrap();
        assert_eq!(object.class_name(), Some("example.Custom"));
        assert_eq!(object.children.len(), 1);
        assert_eq!(object.children[0].name, "nested");
        assert_eq!(object.children[0].text.as_deref(), Some("text"));
        assert_eq!(object.children[0].attributes[0].name, "flag");
        assert_eq!(object.children[0].attributes[0].value, "true");
        assert_eq!(stage.string_property("string"), Some("keep"));
        assert_eq!(stage.integer_property("int"), Some(120));
        assert_eq!(stage.number_property("double"), Some(2.5));
        assert_eq!(stage.boolean_property("boolean"), Some(true));
        let light = stage.object_property("light").unwrap();
        assert_eq!(light.class_name(), Some("java.lang.Boolean"));
        assert_eq!(light.text.as_deref(), Some("true"));

        let second = pipeline.stage("second").unwrap();
        assert!(second.enabled);
        assert!(second.properties.is_empty());

        let serialized = pipeline.to_xml_string().unwrap();
        assert!(serialized.contains("extra=\"keep\""));
        assert!(serialized.contains("<future-wrapper/>"));
        let reparsed = CvPipeline::from_xml_str(&serialized).unwrap();
        assert_eq!(reparsed, pipeline);
    }

    #[test]
    fn edits_stages_and_properties_with_validation() {
        let mut pipeline = CvPipeline::new();
        let mut stage = CvStage::new("example.Stage", "first").unwrap();
        assert!(stage.enabled);
        stage.set_number_property("threshold", 12.5).unwrap();
        stage.set_color_property("color", [1, 2, 3, 4]).unwrap();
        assert_eq!(stage.number_property("threshold"), Some(12.5));
        assert_eq!(stage.color_property("color").unwrap().g, 2);
        assert_eq!(
            stage.property("threshold").unwrap().kind,
            PipelinePropertyKind::Attribute
        );
        assert_eq!(
            stage.property("color").unwrap().kind,
            PipelinePropertyKind::Element
        );
        stage.set_color_property("color", [9, 8, 7, 6]).unwrap();
        assert_eq!(stage.color_property("color").unwrap().r, 9);
        assert_eq!(stage.properties.len(), 2);

        let error = stage
            .set_property(
                "threshold",
                PipelineValue::Color(PipelineColor {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 4,
                }),
            )
            .unwrap_err();
        assert!(format!("{error:#}").contains("scalar value"));
        assert!(stage.set_number_property("", 1.0).is_err());
        assert!(stage.set_number_property("bad name", 1.0).is_err());
        assert!(
            stage
                .set_number_property("infinite", f64::INFINITY)
                .is_err()
        );
        let removed = stage.remove_property("threshold").unwrap();
        assert_eq!(removed.name, "threshold");
        assert!(stage.remove_property("threshold").is_err());

        pipeline.add_stage(stage).unwrap();
        let mut second = CvStage::new("example.Stage", "second").unwrap();
        second.set_string_property("label", "two").unwrap();
        pipeline.insert_stage(0, second).unwrap();
        assert_eq!(pipeline.stages[0].name, "second");
        pipeline.reorder_stage(0, 1).unwrap();
        assert_eq!(pipeline.stages[0].name, "first");
        assert_eq!(pipeline.stages[1].name, "second");

        let duplicate = CvStage::new("example.Stage", "first").unwrap();
        let error = pipeline.add_stage(duplicate).unwrap_err();
        assert!(format!("{error:#}").contains("duplicate pipeline stage name"));
        assert!(CvStage::new("example.Stage", "  ").is_err());
        assert!(CvStage::new("", "name").is_err());
        assert!(
            pipeline
                .insert_stage(3, CvStage::new("example.Stage", "third").unwrap())
                .is_err()
        );
        assert!(pipeline.reorder_stage(0, 5).is_err());
        let error = pipeline.remove_stage("missing").unwrap_err();
        assert!(format!("{error:#}").contains("missing pipeline stage"));

        let pipeline_xml = pipeline.to_xml_string_with_root("pipeline").unwrap();
        assert!(pipeline_xml.starts_with("<pipeline>"));
        assert_eq!(CvPipeline::from_xml_str(&pipeline_xml).unwrap(), pipeline);
        assert!(pipeline.to_xml_string_with_root("bad").is_err());
    }

    #[test]
    fn parses_camel_case_color_elements_without_breaking_regular_elements() {
        let pipeline = CvPipeline::from_xml_str(
            r#"<cv-pipeline><stages><cv-stage class="example.Draw" name="draw">
                <centerColor r="1" g="2" b="3" a="4"/>
                <labelColor>text</labelColor>
            </cv-stage></stages></cv-pipeline>"#,
        )
        .unwrap();
        let stage = pipeline.stage("draw").unwrap();
        assert_eq!(
            stage.color_property("centerColor"),
            Some(&PipelineColor {
                r: 1,
                g: 2,
                b: 3,
                a: 4,
            })
        );
        assert_eq!(stage.string_property("labelColor"), None);
        assert_eq!(
            stage.object_property("labelColor").unwrap().text.as_deref(),
            Some("text")
        );
    }

    #[test]
    fn rejects_invalid_pipeline_xml() {
        for (xml, message) in [
            (
                r#"<cv-pipeline><stages><cv-stage name="a"/></stages></cv-pipeline>"#,
                "requires class",
            ),
            (
                r#"<cv-pipeline><stages><cv-stage class="x"/></stages></cv-pipeline>"#,
                "requires name",
            ),
            (
                r#"<cv-pipeline><stages><cv-stage class="x" name="a"/><cv-stage class="y" name="a"/></stages></cv-pipeline>"#,
                "duplicate pipeline stage name",
            ),
            (
                r#"<cv-pipeline><stages><cv-stage class="x" name="a" enabled="yes"/></stages></cv-pipeline>"#,
                "invalid boolean",
            ),
            (
                r#"<cv-pipeline><stages><cv-stage class="x" name="a"><color r="256" g="0" b="0" a="0"/></cv-stage></stages></cv-pipeline>"#,
                "out of range",
            ),
            (r#"<other/>"#, "expected <cv-pipeline>"),
        ] {
            let error = CvPipeline::from_xml_str(xml).unwrap_err();
            assert!(
                format!("{error:#}").contains(message),
                "expected {message:?}, got {error:#}"
            );
        }
    }
}
