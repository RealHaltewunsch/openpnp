//! Import CAD placement exports into an OpenPnP board definition.

use std::collections::HashSet;
use std::io::{BufRead, Read, Write};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::geometry::{Pose, Side};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartIds {
    FootprintAndValue,
    ValueOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BottomX {
    /// Undo the X reflection in mirrored KiCad exports.
    Mirrored,
    /// Keep X positions from an export with unmirrored bottom coordinates.
    Unmirrored,
}

#[derive(Clone, Debug)]
pub struct ImportedPlacement {
    pub reference: String,
    pub footprint: String,
    pub value: String,
    pub side: Side,
    pub pose: Pose,
}

#[derive(Deserialize)]
struct KicadRow {
    #[serde(rename = "Ref")]
    reference: String,
    #[serde(rename = "Val")]
    value: String,
    #[serde(rename = "Package")]
    footprint: String,
    #[serde(rename = "PosX")]
    x: f64,
    #[serde(rename = "PosY")]
    y: f64,
    #[serde(rename = "Rot")]
    rotation: f64,
    #[serde(rename = "Side")]
    side: String,
}

/// Read a KiCad ASCII position export. Units come from the file header.
pub fn kicad_pos(reader: impl BufRead, bottom_x: BottomX) -> Result<Vec<ImportedPlacement>> {
    let mut placements = Vec::new();
    let mut scale = None;
    for (index, line) in reader.lines().enumerate() {
        let line = line.with_context(|| format!("reading KiCad line {}", index + 1))?;
        let line = line.trim().trim_start_matches('\u{feff}');
        if let Some(header) = line.strip_prefix("## Unit") {
            let unit = header
                .trim_start_matches([' ', '='])
                .split(',')
                .next()
                .unwrap_or("")
                .trim();
            scale = Some(match unit {
                "mm" => 1.0,
                "in" | "inch" | "inches" => 25.4,
                _ => bail!("unsupported KiCad position unit {unit:?}"),
            });
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let placement =
            parse_kicad_pos_row(line, scale.context("missing KiCad unit header")?, bottom_x)
                .with_context(|| format!("KiCad line {}", index + 1))?;
        placements.push(placement);
    }
    Ok(placements)
}

fn parse_kicad_pos_row(line: &str, scale: f64, bottom_x: BottomX) -> Result<ImportedPlacement> {
    let mut fields = line.split_whitespace();
    let side = fields.next_back().context("missing side")?;
    let rotation = fields.next_back().context("missing rotation")?.parse()?;
    let y = fields.next_back().context("missing Y position")?.parse()?;
    let x = fields.next_back().context("missing X position")?.parse()?;
    let reference = fields.next().context("missing reference")?;
    let footprint = fields.next_back().context("missing footprint")?;
    let value = fields.collect::<Vec<_>>().join(" ");
    KicadRow {
        reference: reference.into(),
        value,
        footprint: footprint.into(),
        x,
        y,
        rotation,
        side: side.into(),
    }
    .placement(scale, bottom_x)
}

/// Read a KiCad CSV position export using the specified coordinate units.
pub fn kicad_csv(
    reader: impl Read,
    inches: bool,
    bottom_x: BottomX,
) -> Result<Vec<ImportedPlacement>> {
    let scale = if inches { 25.4 } else { 1.0 };
    csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(reader)
        .deserialize::<KicadRow>()
        .map(|row| row?.placement(scale, bottom_x))
        .collect()
}

impl KicadRow {
    fn placement(self, scale: f64, bottom_x: BottomX) -> Result<ImportedPlacement> {
        let side = parse_side(&self.side)?;
        let sign = if side == Side::Bottom && bottom_x == BottomX::Mirrored {
            -1.0
        } else {
            1.0
        };
        let rotation = if side == Side::Bottom {
            180.0 - self.rotation
        } else {
            self.rotation
        };
        ImportedPlacement::new(
            self.reference,
            self.footprint,
            self.value,
            side,
            self.x * scale * sign,
            self.y * scale,
            rotation,
        )
    }
}

/// Read an Altium pick-and-place CSV using component centers where available.
pub fn altium_csv(reader: impl Read) -> Result<Vec<ImportedPlacement>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(reader);
    let headers: Vec<_> = reader
        .headers()?
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let find = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| headers.iter().position(|header| header == name))
            .with_context(|| format!("missing CSV column ({})", names.join(" or ")))
    };
    let reference = find(&["designator"])?;
    let footprint = find(&["footprint"])?;
    let value = find(&["comment"])?;
    let side = find(&["layer"])?;
    let rotation = find(&["rotation"])?;
    let x = find(&[
        "mid x",
        "center-x(mm)",
        "center-x(mil)",
        "ref-x(mm)",
        "ref-x(mil)",
        "ref x",
    ])?;
    let y = find(&[
        "mid y",
        "center-y(mm)",
        "center-y(mil)",
        "ref-y(mm)",
        "ref-y(mil)",
        "ref y",
    ])?;

    reader
        .records()
        .map(|record| {
            let row = record?;
            let side = parse_side(&row[side])?;
            let mut angle = row[rotation].parse::<f64>()?;
            if side == Side::Bottom {
                angle = 180.0 - angle;
            }
            ImportedPlacement::new(
                row[reference].into(),
                row[footprint].into(),
                row[value].into(),
                side,
                altium_coordinate(&row[x], &headers[x])?,
                altium_coordinate(&row[y], &headers[y])?,
                angle,
            )
            .with_context(|| format!("Altium placement {:?}", &row[reference]))
        })
        .collect()
}

fn altium_coordinate(value: &str, header: &str) -> Result<f64> {
    let value = value.to_ascii_lowercase();
    let (number, scale) = if let Some(mm) = value.strip_suffix("mm") {
        (mm, 1.0)
    } else if let Some(mil) = value.strip_suffix("mil") {
        (mil, 0.0254)
    } else if value.ends_with("in") {
        (value.trim_end_matches("in"), 25.4)
    } else {
        (
            value.as_str(),
            if header.ends_with("(mil)") {
                0.0254
            } else {
                1.0
            },
        )
    };
    Ok(number.trim().parse::<f64>()? * scale)
}

fn parse_side(raw: &str) -> Result<Side> {
    match raw.to_ascii_lowercase().as_str() {
        "top" | "t" | "front" | "f.cu" | "toplayer" | "top layer" => Ok(Side::Top),
        "bottom" | "b" | "back" | "b.cu" | "bottomlayer" | "bottom layer" => Ok(Side::Bottom),
        _ => bail!("unknown board side {raw:?}"),
    }
}

impl ImportedPlacement {
    fn new(
        reference: String,
        footprint: String,
        value: String,
        side: Side,
        x_mm: f64,
        y_mm: f64,
        rotation_deg: f64,
    ) -> Result<Self> {
        let pose = Pose {
            x_mm,
            y_mm,
            z_mm: 0.0,
            rotation_deg: if rotation_deg == 0.0 {
                0.0
            } else {
                rotation_deg
            },
        };
        ensure!(
            !reference.is_empty() && !footprint.is_empty(),
            "placement needs a reference and footprint"
        );
        ensure!(
            [x_mm, y_mm, rotation_deg]
                .iter()
                .all(|value| value.is_finite()),
            "non-finite coordinates for {reference}"
        );
        Ok(Self {
            reference,
            footprint,
            value,
            side,
            pose,
        })
    }
}

/// Write a board accepted by OpenPnP's Java and Rust readers.
pub fn write_board(
    mut writer: impl Write,
    name: &str,
    dimensions: [f64; 2],
    placements: &[ImportedPlacement],
    ids: PartIds,
) -> Result<()> {
    let [width, height] = dimensions;
    ensure!(
        [width, height].iter().all(|n| n.is_finite() && *n >= 0.0),
        "board dimensions must be finite and nonnegative"
    );
    ensure!(!placements.is_empty(), "no placements found");
    let mut references = HashSet::new();
    for placement in placements {
        ensure!(
            !placement.reference.is_empty()
                && !placement.reference.contains('⇒')
                && references.insert((&placement.reference, placement.side)),
            "missing or ambiguous reference {:?} on {:?}",
            placement.reference,
            placement.side
        );
    }

    // Build the whole payload first so invalid fields can't emit a partial board.
    let mut xml = String::new();
    use std::fmt::Write as _;
    writeln!(xml, "<openpnp-board name=\"{}\">", xml_attribute(name)?)?;
    writeln!(
        xml,
        "   <dimensions units=\"Millimeters\" x=\"{width}\" y=\"{height}\" z=\"0\" rotation=\"0\"/>"
    )?;
    writeln!(xml, "   <placements>")?;
    for placement in placements {
        let reference = xml_attribute(&placement.reference)?;
        let part_id = match ids {
            PartIds::FootprintAndValue => format!("{}-{}", placement.footprint, placement.value),
            PartIds::ValueOnly => placement.value.clone(),
        };
        let part_id = xml_attribute(&part_id)?;
        let side = match placement.side {
            Side::Top => "Top",
            Side::Bottom => "Bottom",
        };
        let Pose {
            x_mm,
            y_mm,
            z_mm,
            rotation_deg,
        } = placement.pose;
        ensure!(
            [x_mm, y_mm, z_mm, rotation_deg]
                .iter()
                .all(|n| n.is_finite()),
            "non-finite coordinates for {reference}"
        );
        writeln!(
            xml,
            "      <placement version=\"1.4\" id=\"{reference}\" side=\"{side}\" part-id=\"{part_id}\" type=\"Placement\">"
        )?;
        writeln!(
            xml,
            "         <location units=\"Millimeters\" x=\"{x_mm}\" y=\"{y_mm}\" z=\"{z_mm}\" rotation=\"{rotation_deg}\"/>"
        )?;
        writeln!(xml, "      </placement>")?;
    }
    writeln!(xml, "   </placements>\n</openpnp-board>")?;
    writer.write_all(xml.as_bytes())?;
    Ok(())
}

fn xml_attribute(value: &str) -> Result<String> {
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
