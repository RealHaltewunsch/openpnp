//! KiCad `.kicad_mod` footprint import ported from
//! `org.openpnp.gui.importer.KicadModImporter`.
//!
//! The Java importer scans each text line for a trimmed `(pad ...` definition
//! and keeps only top-copper SMD pads with rectangular, circular, oval or
//! rounded-rectangular shapes. Coordinates keep the OpenPnP convention: the
//! KiCad Y coordinate is negated and the trailing rotation token is copied.

use std::io::{BufRead, Write};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::model::{Footprint, LengthUnit, Pad};
use crate::xml;

// Java `\w` is ASCII-only by default; keep the same character class here.
const WORD: &str = "[A-Za-z0-9_]";

static PAD_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r#"^\(pad\s"?({WORD}*)"?\s({WORD}*)\s({WORD}*)"#))
        .expect("valid pad prefix regex")
});
static PAD_SIZE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(size ([\-0-9.]*) ([\-0-9.]*)\)").expect("valid pad size regex")
});
static PAD_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(at ([\-0-9.]*) ([\-0-9.]*)\s?([^\)]*)\)").expect("valid pad at regex")
});
static PAD_ROUNDRECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(roundrect_rratio ([\-0-9.]*)\)").expect("valid roundrect regex")
});
static PAD_LAYERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(layers ([^\)]*)\)").expect("valid layers regex"));

/// Parse a KiCad footprint text stream into OpenPnP pads.
pub fn kicad_mod(reader: impl BufRead) -> Result<Vec<Pad>> {
    Ok(kicad_mod_footprint(reader)?.pads)
}

/// Parse a KiCad footprint text stream into an OpenPnP footprint.
pub fn kicad_mod_footprint(reader: impl BufRead) -> Result<Footprint> {
    let mut footprint = Footprint::default();
    for (index, line) in reader.lines().enumerate() {
        let line_number = index + 1;
        let line = line.with_context(|| format!("reading KiCad footprint line {line_number}"))?;
        let definition = line.trim();
        if !definition.starts_with("(pad ") {
            continue;
        }
        let pad = match parse_pad(definition)
            .with_context(|| format!("invalid KiCad footprint pad on line {line_number}"))?
        {
            Some(pad) => pad,
            None => continue,
        };
        footprint.pads.push(pad);
    }
    footprint.units = LengthUnit::Millimeters;
    Ok(footprint)
}

/// Parse one trimmed `(pad ...)` line. Returns `None` for pads the Java
/// importer ignores (non-SMD, non-top-copper or unsupported shapes).
fn parse_pad(definition: &str) -> Result<Option<Pad>> {
    let Some(prefix) = PAD_PREFIX.captures(definition) else {
        return Ok(None);
    };
    let name = prefix.get(1).map_or("", |m| m.as_str());
    let pad_type = prefix.get(2).map_or("", |m| m.as_str());
    let shape = prefix.get(3).map_or("", |m| m.as_str());
    if pad_type != "smd" || !is_top_copper(definition) {
        return Ok(None);
    }

    let (width, height) = pad_size(definition)?;
    let (x, y, rotation) = pad_at(definition)?;
    let roundness = match shape {
        "rect" => 0.0,
        "circle" | "oval" => 100.0,
        "roundrect" => pad_roundness(definition)?,
        _ => return Ok(None),
    };

    Ok(Some(Pad {
        name: name.to_owned(),
        x,
        // KiCad and OpenPnP use opposite Y directions.
        y: -y,
        width,
        height,
        rotation,
        roundness,
        mark: false,
    }))
}

fn is_top_copper(definition: &str) -> bool {
    PAD_LAYERS
        .captures(definition)
        .and_then(|captures| captures.get(1))
        .is_some_and(|layers| {
            let layers = layers.as_str();
            layers.contains("F.Cu") || layers.contains("*.Cu")
        })
}

fn pad_size(definition: &str) -> Result<(f64, f64)> {
    let Some(captures) = PAD_SIZE.captures(definition) else {
        return Ok((0.0, 0.0));
    };
    let width = parse_number(captures.get(1).map_or("", |m| m.as_str()), "width")?;
    let height = parse_number(captures.get(2).map_or("", |m| m.as_str()), "height")?;
    Ok((width, height))
}

fn pad_at(definition: &str) -> Result<(f64, f64, f64)> {
    let Some(captures) = PAD_AT.captures(definition) else {
        return Ok((0.0, 0.0, 0.0));
    };
    let x = parse_number(captures.get(1).map_or("", |m| m.as_str()), "x")?;
    let y = parse_number(captures.get(2).map_or("", |m| m.as_str()), "y")?;
    let rotation = captures.get(3).map_or("", |m| m.as_str()).trim();
    let rotation = if rotation.is_empty() {
        0.0
    } else {
        parse_number(rotation, "rotation")?
    };
    Ok((x, y, rotation))
}

fn pad_roundness(definition: &str) -> Result<f64> {
    let Some(captures) = PAD_ROUNDRECT.captures(definition) else {
        return Ok(0.0);
    };
    Ok(parse_number(captures.get(1).map_or("", |m| m.as_str()), "roundness")? * 100.0)
}

fn parse_number(raw: &str, field: &str) -> Result<f64> {
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid KiCad pad {field} value {raw:?}"))?;
    if !value.is_finite() {
        bail!("non-finite KiCad pad {field} value {raw:?}");
    }
    Ok(value)
}

/// Write a `<footprint>` element fragment accepted in `packages.xml`.
pub fn write_footprint(mut writer: impl Write, footprint: &Footprint) -> Result<()> {
    let units = length_unit_name(footprint.units);
    writeln!(
        writer,
        "   <footprint units=\"{units}\" body-width=\"{}\" body-height=\"{}\" outer-dimension=\"{}\" inner-dimension=\"{}\" pad-count=\"{}\" pad-pitch=\"{}\" pad-across=\"{}\" pad-roundness=\"{}\">",
        footprint.body_width,
        footprint.body_height,
        footprint.outer_dimension,
        footprint.inner_dimension,
        footprint.pad_count,
        footprint.pad_pitch,
        footprint.pad_across,
        footprint.pad_roundness
    )?;
    for pad in &footprint.pads {
        let name = xml::attribute_value(&pad.name)?;
        writeln!(
            writer,
            "      <pad name=\"{name}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rotation=\"{}\" roundness=\"{}\"{} />",
            pad.x,
            pad.y,
            pad.width,
            pad.height,
            pad.rotation,
            pad.roundness,
            if pad.mark { " mark=\"true\"" } else { "" }
        )?;
    }
    writeln!(writer, "   </footprint>")?;
    Ok(())
}

fn length_unit_name(units: LengthUnit) -> &'static str {
    match units {
        LengthUnit::Meters => "Meters",
        LengthUnit::Centimeters => "Centimeters",
        LengthUnit::Millimeters => "Millimeters",
        LengthUnit::Feet => "Feet",
        LengthUnit::Inches => "Inches",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns",
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{kicad_mod, kicad_mod_footprint, write_footprint};
    use crate::model::{Footprint, LengthUnit, Pad};

    fn parse(source: &str) -> Vec<Pad> {
        kicad_mod(Cursor::new(source.as_bytes())).unwrap()
    }

    #[test]
    fn parses_supported_smd_top_pads_and_maps_shapes() {
        let pads = parse(
            r#"(module Example)
(pad "1" smd rect (at -1.25 2.5) (size 0.5 1.0) (layers F.Cu F.Paste F.Mask))
  (pad 2 smd circle (at 1.25 -2.5 90) (size 0.8 0.8) (layers *.Cu *.Mask))
  (pad 3 smd oval (at 0 1) (size 2.0 1.0) (layers F.Cu F.Mask))
  (pad 4 smd roundrect (at 0 -1 45) (size 1.2 0.8) (roundrect_rratio 0.25) (layers F.Cu))
"#,
        );
        assert_eq!(pads.len(), 4);
        assert_eq!(
            pads[0],
            Pad {
                name: "1".to_owned(),
                x: -1.25,
                y: -2.5,
                width: 0.5,
                height: 1.0,
                rotation: 0.0,
                roundness: 0.0,
                mark: false,
            }
        );
        assert_eq!(pads[1].name, "2");
        assert_eq!((pads[1].x, pads[1].y), (1.25, 2.5));
        assert_eq!(pads[1].rotation, 90.0);
        assert_eq!(pads[1].roundness, 100.0);
        assert_eq!(pads[2].roundness, 100.0);
        assert_eq!(pads[3].name, "4");
        assert_eq!(pads[3].rotation, 45.0);
        assert!((pads[3].roundness - 25.0).abs() < 1e-12);
    }

    #[test]
    fn ignores_non_smd_bottom_unsupported_and_non_pad_lines() {
        let pads = parse(
            r#"(pad 1 thru_hole rect (at 0 0) (size 1 1) (layers *.Cu))
(pad 2 smd rect (at 0 0) (size 1 1) (layers B.Cu B.Mask))
(pad 3 smd rect (at 0 0) (size 1 1) (layers F.Silkscreen))
(pad 4 smd trapezoid (at 0 0) (size 1 1) (layers F.Cu))
(pad 5 smd custom (at 0 0) (size 1 1) (layers F.Cu))
(fp_line (start 0 0) (end 1 1) (layer F.SilkS))
	(pad "6" smd rect (at 2 3 180) (size 1 1) (layers F.Cu))
"#,
        );
        assert_eq!(pads.len(), 1);
        assert_eq!(pads[0].name, "6");
        assert_eq!((pads[0].x, pads[0].y), (2.0, -3.0));
        assert_eq!(pads[0].rotation, 180.0);
    }

    #[test]
    fn missing_size_and_at_default_to_zero_like_java() {
        let pads = parse("(pad 1 smd rect (layers F.Cu))\n");
        assert_eq!(pads.len(), 1);
        assert_eq!(
            pads[0],
            Pad {
                name: "1".to_owned(),
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
                rotation: 0.0,
                roundness: 0.0,
                mark: false,
            }
        );
    }

    #[test]
    fn malformed_numeric_values_return_errors() {
        for bad in [
            "(pad 1 smd rect (at - 0) (size 1 1) (layers F.Cu))",
            "(pad 1 smd rect (at 0 0) (size 1.2.3 1) (layers F.Cu))",
            "(pad 1 smd roundrect (at 0 0) (size 1 1) (roundrect_rratio .) (layers F.Cu))",
            "(pad 1 smd rect (at 0 0 90x) (size 1 1) (layers F.Cu))",
        ] {
            let error = kicad_mod(Cursor::new(bad.as_bytes())).unwrap_err();
            assert!(
                format!("{error:#}").contains("invalid KiCad footprint pad"),
                "unexpected error for {bad}: {error:#}"
            );
        }
        let empty_size = "(pad 1 smd rect (at 0 0) (size - 1) (layers F.Cu))";
        assert!(kicad_mod(Cursor::new(empty_size.as_bytes())).is_err());
    }

    #[test]
    fn skips_pad_without_recognizable_name_type_or_shape() {
        // Java returns empty fields when the pad regex does not match, then
        // ignores the entry because its type is not `smd`.
        assert!(kicad_mod(Cursor::new(b"(pad !")).unwrap().is_empty());
    }

    #[test]
    fn footprint_has_millimeter_units_and_writes_parseable_xml() {
        let footprint = kicad_mod_footprint(Cursor::new(
            b"(pad A1 smd rect (at -0.5 1.25) (size 1.0 0.5) (layers F.Cu))\n",
        ))
        .unwrap();
        assert_eq!(footprint.units, LengthUnit::Millimeters);
        assert_eq!(footprint.pads.len(), 1);
        let mut output = Vec::new();
        write_footprint(&mut output, &footprint).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("<footprint units=\"Millimeters\""));
        let wrapped =
            format!("<openpnp-packages><package id=\"P\">{output}</package></openpnp-packages>");
        let document = roxmltree::Document::parse(&wrapped).unwrap();
        let node = document
            .descendants()
            .find(|node| node.has_tag_name("pad"))
            .unwrap();
        assert_eq!(node.attribute("name"), Some("A1"));
        assert_eq!(node.attribute("x"), Some("-0.5"));
        assert_eq!(node.attribute("y"), Some("-1.25"));
        assert_eq!(node.attribute("width"), Some("1"));
        assert_eq!(node.attribute("height"), Some("0.5"));
    }

    #[test]
    fn write_footprint_escapes_pad_names() {
        let mut footprint = Footprint::default();
        footprint.pads.push(Pad {
            name: "A&B <1>".to_owned(),
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            rotation: 0.0,
            roundness: 0.0,
            mark: false,
        });
        let mut output = Vec::new();
        write_footprint(&mut output, &footprint).unwrap();
        let output = String::from_utf8(output).unwrap();
        let wrapped =
            format!("<openpnp-packages><package id=\"P\">{output}</package></openpnp-packages>");
        let document = roxmltree::Document::parse(&wrapped).unwrap();
        let node = document
            .descendants()
            .find(|node| node.has_tag_name("pad"))
            .unwrap();
        assert_eq!(node.attribute("name"), Some("A&B <1>"));
    }

    #[test]
    fn default_footprint_roundtrips_through_xml_writer() {
        let mut output = Vec::new();
        write_footprint(&mut output, &Footprint::default()).unwrap();
        let output = String::from_utf8(output).unwrap();
        let wrapped =
            format!("<openpnp-packages><package id=\"P\">{output}</package></openpnp-packages>");
        let document = roxmltree::Document::parse(&wrapped).unwrap();
        let node = document
            .descendants()
            .find(|node| node.has_tag_name("footprint"))
            .unwrap();
        assert_eq!(node.attribute("units"), Some("Millimeters"));
        assert_eq!(node.attribute("pad-count"), Some("0"));
    }
}
