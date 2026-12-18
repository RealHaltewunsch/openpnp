use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node};

use crate::geometry::{Pose, Side};

pub(crate) type Element<'a, 'input> = Node<'a, 'input>;

pub(crate) fn read<T>(
    path: &Path,
    root_name: &str,
    parse: impl FnOnce(Element<'_, '_>) -> Result<T>,
) -> Result<T> {
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse_source(path, &source, root_name, parse)
}

pub(crate) fn parse_source<T>(
    path: &Path,
    source: &str,
    root_name: &str,
    parse: impl FnOnce(Element<'_, '_>) -> Result<T>,
) -> Result<T> {
    let document =
        Document::parse(source).with_context(|| format!("parsing {}", path.display()))?;
    let root = document.root_element();
    ensure!(
        root.has_tag_name(root_name),
        "{}: expected <{root_name}>, found <{}>",
        path.display(),
        root.tag_name().name()
    );
    parse(root).with_context(|| format!("reading {}", path.display()))
}

pub(crate) fn child<'a, 'input>(
    parent: Element<'a, 'input>,
    name: &str,
) -> Option<Element<'a, 'input>> {
    parent.children().find(|node| node.has_tag_name(name))
}

pub(crate) fn elements<'a, 'input>(
    parent: Element<'a, 'input>,
    name: &str,
) -> impl Iterator<Item = Element<'a, 'input>> {
    child(parent, name)
        .into_iter()
        .flat_map(|node| node.children().filter(Node::is_element))
}

pub(crate) fn required<'a>(node: Element<'a, '_>, name: &str) -> Result<&'a str> {
    node.attribute(name)
        .filter(|value| !value.trim().is_empty())
        .with_context(|| format!("<{}> requires {name}", node.tag_name().name()))
}

pub(crate) fn side(node: Element<'_, '_>) -> Result<Side> {
    match node.attribute("side").unwrap_or("Top") {
        "Top" => Ok(Side::Top),
        "Bottom" => Ok(Side::Bottom),
        value => bail!("invalid side {value:?}"),
    }
}

pub(crate) fn boolean(value: &str) -> Result<bool> {
    match value.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        value => bail!("invalid boolean {value:?}"),
    }
}

pub(crate) fn bool_attr(node: Element<'_, '_>, name: &str, fallback: bool) -> Result<bool> {
    node.attribute(name)
        .map(boolean)
        .transpose()
        .map(|value| value.unwrap_or(fallback))
}

pub(crate) fn location(parent: Element<'_, '_>, element: &str) -> Result<Pose> {
    let Some(node) = child(parent, element) else {
        return Ok(Pose::default());
    };
    let scale = mm_per_unit(required(node, "units")?)?;
    Ok(Pose {
        x_mm: coordinate(node, "x", scale)?,
        y_mm: coordinate(node, "y", scale)?,
        z_mm: coordinate(node, "z", scale)?,
        rotation_deg: coordinate(node, "rotation", 1.0)?,
    })
}

pub(crate) fn length_mm(parent: Element<'_, '_>, element: &str) -> Result<f64> {
    let Some(node) = child(parent, element) else {
        return Ok(0.0);
    };
    coordinate(node, "value", mm_per_unit(required(node, "units")?)?)
}

pub(crate) fn length_mm_or(parent: Element<'_, '_>, element: &str, default: f64) -> Result<f64> {
    if child(parent, element).is_some() {
        length_mm(parent, element)
    } else {
        Ok(default)
    }
}

pub(crate) fn number_attr(node: Element<'_, '_>, name: &str, default: f64) -> Result<f64> {
    let value = node
        .attribute(name)
        .map(str::parse::<f64>)
        .transpose()
        .with_context(|| format!("invalid {name}"))?
        .unwrap_or(default);
    ensure!(value.is_finite(), "non-finite {name}");
    Ok(value)
}

pub(crate) fn mm_per_unit(unit: &str) -> Result<f64> {
    match unit {
        "Meters" => Ok(1_000.0),
        "Centimeters" => Ok(10.0),
        "Millimeters" => Ok(1.0),
        "Feet" => Ok(304.8),
        "Inches" => Ok(25.4),
        "Mils" => Ok(0.0254),
        "Microns" => Ok(0.001),
        unit => bail!("unsupported length unit {unit:?}"),
    }
}

fn coordinate(node: Element<'_, '_>, name: &str, scale: f64) -> Result<f64> {
    let raw = node.attribute(name).unwrap_or("0");
    let value = raw
        .parse::<f64>()
        .with_context(|| format!("invalid {name} {raw:?}"))?
        * scale;
    ensure!(value.is_finite(), "non-finite {name} {raw:?}");
    Ok(value)
}

pub(crate) fn bool_map(parent: Element<'_, '_>, name: &str) -> Result<HashMap<String, bool>> {
    let mut result = HashMap::new();
    for entry in elements(parent, name) {
        let key = child(entry, "string")
            .and_then(|node| node.text())
            .with_context(|| format!("missing key in <{name}>"))?;
        let value = child(entry, "boolean")
            .and_then(|node| node.text())
            .with_context(|| format!("missing value for {key:?} in <{name}>"))?;
        ensure!(
            result.insert(key.to_owned(), boolean(value)?).is_none(),
            "duplicate key {key:?} in <{name}>"
        );
    }
    Ok(result)
}

pub(crate) fn attribute_value(value: &str) -> Result<String> {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t' => escaped.push_str("&#9;"),
            '\n' => escaped.push_str("&#10;"),
            '\r' => escaped.push_str("&#13;"),
            '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}' => {
                escaped.push(c)
            }
            _ => bail!("invalid XML character U+{:04X}", c as u32),
        }
    }
    Ok(escaped)
}
