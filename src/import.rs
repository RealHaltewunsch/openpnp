//! Import CAD placement exports into an OpenPnP board definition.

use std::collections::HashSet;
use std::io::{BufRead, Read, Write};

use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, ParsingOptions};
use serde::Deserialize;

use crate::{
    geometry::{Pose, Side},
    xml,
};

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
    /// Optional part height parsed from imports that provide a height column.
    pub height_mm: Option<f64>,
    /// Optional placement comments parsed from imports that provide one.
    pub comments: Option<String>,
    /// Marker references such as `FID1` or `REF2` become fiducials like Java.
    pub fiducial: bool,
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

/// Read a DipTrace pick-and-place CSV export.
///
/// The first line is always a header and is skipped. Columns are
/// `RefDes, Name, X (mm), Y (mm), Side, Rotate, Value`.
pub fn diptrace_csv(reader: impl BufRead) -> Result<Vec<ImportedPlacement>> {
    let mut placements = Vec::new();
    for (index, line) in reader.lines().enumerate() {
        let line = line.with_context(|| format!("reading DipTrace line {}", index + 1))?;
        if index == 0 || line.is_empty() {
            continue;
        }
        let line = line.trim();
        let tokens: Vec<&str> = line.split(',').collect();
        ensure!(
            tokens.len() >= 7,
            "DipTrace line {} needs 7 columns (RefDes, Name, X, Y, Side, Rotate, Value), got {}",
            index + 1,
            tokens.len()
        );
        let layer = tokens[4]
            .chars()
            .next()
            .with_context(|| format!("DipTrace line {} has an empty side", index + 1))?;
        let side = if layer == 'T' {
            Side::Top
        } else {
            Side::Bottom
        };
        let x = parse_import_number(tokens[2], "DipTrace", index + 1, "X")?;
        let y = parse_import_number(tokens[3], "DipTrace", index + 1, "Y")?;
        let rotation = parse_import_number(tokens[5], "DipTrace", index + 1, "Rotate")?;
        placements.push(
            ImportedPlacement::new(
                tokens[0].into(),
                tokens[1].into(),
                tokens[6].into(),
                side,
                x,
                y,
                rotation,
            )
            .with_context(|| format!("DipTrace line {}", index + 1))?,
        );
    }
    Ok(placements)
}

/// Read a Labcenter Proteus `.pkp` pick-and-place export.
///
/// Columns are `Part ID, Value, Package, [Stock Code,] Layer, Rotation, X, Y`.
/// Non-quoted header lines are ignored. A line with the words `Units` and
/// `thou` switches X and Y from millimeters to thousandths of an inch.
pub fn proteus_pkp(
    reader: impl BufRead,
    stock_codes_included: bool,
) -> Result<Vec<ImportedPlacement>> {
    let indices: [usize; 7] = if stock_codes_included {
        [0, 1, 2, 4, 5, 6, 7]
    } else {
        [0, 1, 2, 3, 4, 5, 6]
    };
    let needed = if stock_codes_included { 8 } else { 7 };
    let mut scale = 1.0;
    let mut placements = Vec::new();
    for (index, line) in reader.lines().enumerate() {
        let line = line.with_context(|| format!("reading Proteus line {}", index + 1))?;
        if line.is_empty() {
            continue;
        }
        if proteus_line_uses_thou(&line) {
            scale = 0.0254;
            continue;
        }
        if !line.starts_with('"') {
            continue;
        }
        let line = line.trim();
        let tokens: Vec<&str> = line.split(',').collect();
        ensure!(
            tokens.len() >= needed,
            "Proteus line {} needs {needed} columns{}, got {}",
            index + 1,
            if stock_codes_included {
                " including the stock code"
            } else {
                ""
            },
            tokens.len()
        );
        let reference = strip_proteus_quotes(tokens[indices[0]]);
        let value = strip_proteus_quotes(tokens[indices[1]]);
        let footprint = strip_proteus_quotes(tokens[indices[2]]);
        let layer = tokens[indices[3]]
            .chars()
            .next()
            .with_context(|| format!("Proteus line {} has an empty layer", index + 1))?;
        let rotation = parse_import_number(tokens[indices[4]], "Proteus", index + 1, "rotation")?;
        let x = parse_import_number(tokens[indices[5]], "Proteus", index + 1, "X")? * scale;
        let y = parse_import_number(tokens[indices[6]], "Proteus", index + 1, "Y")? * scale;
        let side = if layer == 'T' {
            Side::Top
        } else {
            Side::Bottom
        };
        placements.push(
            ImportedPlacement::new(
                reference.into(),
                footprint.into(),
                value.into(),
                side,
                x,
                y,
                rotation,
            )
            .with_context(|| format!("Proteus line {}", index + 1))?,
        );
    }
    Ok(placements)
}

fn proteus_line_uses_thou(line: &str) -> bool {
    let mut seen_units = false;
    for word in line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
    {
        if seen_units {
            if word == "thou" {
                return true;
            }
        } else if word == "Units" {
            seen_units = true;
        }
    }
    false
}

fn strip_proteus_quotes(token: &str) -> &str {
    let token = token.strip_prefix('"').unwrap_or(token);
    token.strip_suffix('"').unwrap_or(token)
}

fn parse_import_number(raw: &str, format: &str, line: usize, field: &str) -> Result<f64> {
    raw.trim()
        .parse::<f64>()
        .with_context(|| format!("{format} line {line} has invalid {field} {raw:?}"))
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
            height_mm: None,
            comments: None,
            fiducial: false,
        })
    }
}

/// Read a Reference CSV file, matching Java's `ReferenceCsvImporter`.
///
/// Finds the first header row within the first 50 lines, using comma, tab or
/// semicolon separators and the Java header aliases. Coordinates with `(MIL)`
/// headers or value suffixes are converted to millimeters. Optional side,
/// height and comment columns are honored, and rotations are normalized to
/// [-180, 180].
pub fn reference_csv(mut reader: impl Read) -> Result<Vec<ImportedPlacement>> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let text = decode_reference_csv(&bytes)?;
    let lines: Vec<&str> = text.lines().collect();
    let mut header = None;
    for (index, raw) in lines.iter().take(50).enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let uppercase = line.to_ascii_uppercase();
        let candidate = uppercase.strip_prefix('#').unwrap_or(&uppercase);
        for delimiter in [',', '\t', ';'] {
            let Ok(fields) = parse_csv_line(candidate, delimiter) else {
                continue;
            };
            if fields.len() < 6 {
                continue;
            }
            if let Some(columns) = reference_columns(&fields) {
                header = Some((index, delimiter, columns));
                break;
            }
        }
        if header.is_some() {
            break;
        }
    }
    let (header_line, delimiter, columns) = header.context(
        "unable to find relevant headers' names in the first 50 lines; required columns are reference/designator, value, footprint/package, X, Y and rotation",
    )?;

    let mut placements = Vec::new();
    for (index, raw) in lines.iter().enumerate().skip(header_line + 1) {
        if raw.trim().is_empty() {
            continue;
        }
        let line = index + 1;
        let fields =
            parse_csv_line(raw, delimiter).with_context(|| format!("reference CSV line {line}"))?;
        if fields.len() <= columns.length {
            continue;
        }
        let reference = fields[columns.reference].clone();
        let footprint = fields[columns.package].clone();
        let value = fields[columns.value].clone();
        let x = reference_value(&fields[columns.x], line, "X", columns.x_mil, true)?;
        let y = reference_value(&fields[columns.y], line, "Y", columns.y_mil, true)?;
        let rotation = normalize_reference_angle(reference_value(
            &fields[columns.rotation],
            line,
            "rotation",
            false,
            false,
        )?);
        let height = columns
            .height
            .map(|index| reference_value(&fields[index], line, "height", columns.height_mil, true))
            .transpose()?;
        let side = columns
            .side
            .map(|index| {
                let first = fields[index]
                    .chars()
                    .next()
                    .unwrap_or(' ')
                    .to_ascii_uppercase();
                if first == 'B' || first == 'Y' {
                    Side::Bottom
                } else {
                    Side::Top
                }
            })
            .unwrap_or(Side::Top);
        let mut placement =
            ImportedPlacement::new(reference, footprint, value, side, x, y, rotation)
                .with_context(|| format!("reference CSV line {line}"))?;
        placement.height_mm = height;
        placement.comments = columns.comment.map(|index| fields[index].clone());
        let upper = placement.reference.to_ascii_uppercase();
        placement.fiducial = (upper.starts_with("FID") || upper.starts_with("REF"))
            && upper.as_bytes().get(3).is_some_and(u8::is_ascii_digit);
        placements.push(placement);
    }
    Ok(placements)
}

struct ReferenceColumns {
    reference: usize,
    value: usize,
    package: usize,
    x: usize,
    y: usize,
    rotation: usize,
    side: Option<usize>,
    height: Option<usize>,
    comment: Option<usize>,
    length: usize,
    x_mil: bool,
    y_mil: bool,
    height_mil: bool,
}

fn reference_columns(headers: &[String]) -> Option<ReferenceColumns> {
    let find = |patterns: &[&str]| {
        patterns
            .iter()
            .find_map(|pattern| headers.iter().position(|header| header == pattern))
    };
    let reference = find(&["DESIGNATOR", "PART", "COMPONENT", "REFDES", "REF"])?;
    let value = find(&["VALUE", "VAL", "COMMENT", "COMP_VALUE"])?;
    let package = find(&["FOOTPRINT", "PACKAGE", "PATTERN", "COMP_PACKAGE"])?;
    let x = find(&[
        "X",
        "X (MM)",
        "REF X",
        "POSX",
        "REF-X(MM)",
        "REF-X(MIL)",
        "SYM_X",
    ])?;
    let y = find(&[
        "Y",
        "Y (MM)",
        "REF Y",
        "POSY",
        "REF-Y(MM)",
        "REF-Y(MIL)",
        "SYM_Y",
    ])?;
    let rotation = find(&["ROTATION", "ROT", "ROTATE", "SYM_ROTATE"])?;
    let side = find(&["LAYER", "SIDE", "TB", "SYM_MIRROR"]);
    let height = find(&["HEIGHT", "HEIGHT(MIL)", "HEIGHT(MM)"]);
    let comment = find(&["ADDCOMMENT"]);
    let indexes = [
        Some(reference),
        Some(value),
        Some(package),
        Some(x),
        Some(y),
        Some(rotation),
        side,
        height,
        comment,
    ];
    let length = indexes.into_iter().flatten().max().unwrap_or(0);
    Some(ReferenceColumns {
        reference,
        value,
        package,
        x,
        y,
        rotation,
        side,
        height,
        comment,
        length,
        x_mil: headers[x].ends_with("(MIL)"),
        y_mil: headers[y].ends_with("(MIL)"),
        height_mil: height.is_some_and(|index| headers[index].ends_with("(MIL)")),
    })
}

fn decode_reference_csv(bytes: &[u8]) -> Result<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return decode_utf16(rest, false);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => Ok(bytes.iter().map(|byte| char::from(*byte)).collect()),
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String> {
    ensure!(bytes.len() % 2 == 0, "truncated UTF-16 CSV data");
    let units = bytes.chunks_exact(2).map(|pair| {
        if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        }
    });
    char::decode_utf16(units)
        .map(|unit| unit.map_err(|error| anyhow::anyhow!("invalid UTF-16 CSV data: {error}")))
        .collect()
}

fn parse_csv_line(line: &str, delimiter: char) -> Result<Vec<String>> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    let mut finished_quoted = false;
    while let Some(character) = chars.next() {
        if quoted {
            if character == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                    finished_quoted = true;
                }
            } else {
                field.push(character);
            }
        } else if character == delimiter {
            fields.push(field.trim().to_owned());
            field.clear();
            finished_quoted = false;
        } else if character == '"' && field.trim().is_empty() && !finished_quoted {
            field.clear();
            quoted = true;
        } else if finished_quoted {
            if !character.is_whitespace() {
                bail!("unexpected character {character:?} after quoted field");
            }
        } else {
            field.push(character);
        }
    }
    if quoted {
        bail!("unterminated quoted field");
    }
    fields.push(field.trim().to_owned());
    Ok(fields)
}

fn reference_value(
    raw: &str,
    line: usize,
    field: &str,
    units_in_mil: bool,
    lengths: bool,
) -> Result<f64> {
    let mut cleaned: String = raw
        .chars()
        .filter(|character| !character.is_whitespace())
        .map(|character| if character == ',' { '.' } else { character })
        .collect();
    if lengths {
        let lower = cleaned.to_ascii_lowercase();
        if let Some(prefix) = lower.strip_suffix("mil") {
            cleaned.truncate(prefix.len());
        } else if let Some(prefix) = lower.strip_suffix("mm") {
            cleaned.truncate(prefix.len());
        }
    }
    let mut value = cleaned
        .parse::<f64>()
        .with_context(|| format!("reference CSV line {line} has invalid {field} {raw:?}"))?;
    ensure!(
        value.is_finite(),
        "reference CSV line {line} has non-finite {field} {raw:?}"
    );
    if units_in_mil {
        value *= 0.0254;
    }
    Ok(value)
}

fn normalize_reference_angle(mut value: f64) -> f64 {
    while value.abs() > 180.0 {
        value += if value < 0.0 { 360.0 } else { -360.0 };
    }
    value
}

/// Read a CadSoft EAGLE `.brd` file, matching Java's `EagleBoardImporter`
/// placement extraction.
///
/// Top placements come from unmirrored elements and bottom placements from
/// elements whose rotation starts with `M`. The rotation number keeps the
/// Java behavior of stripping letters and spaces. Optional side filtering and
/// the library-prefix package naming are supported.
pub fn eagle_board(
    mut reader: impl Read,
    add_library_prefix: bool,
    side: Option<Side>,
) -> Result<Vec<ImportedPlacement>> {
    let mut source = String::new();
    reader
        .read_to_string(&mut source)
        .context("reading Eagle board XML as UTF-8")?;
    let source = source.trim_start_matches('\u{feff}');
    let document = Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .context("parsing Eagle board XML")?;
    let root = document.root_element();
    ensure!(
        root.has_tag_name("eagle"),
        "expected <eagle>, found <{}>",
        root.tag_name().name()
    );
    let board = root
        .descendants()
        .find(|node| node.has_tag_name("board"))
        .context("Eagle file has no <board> element")?;
    let Some(elements) = board.children().find(|node| node.has_tag_name("elements")) else {
        return Ok(Vec::new());
    };
    let mut placements = Vec::new();
    for element in elements
        .children()
        .filter(|node| node.has_tag_name("element"))
    {
        let reference = element
            .attribute("name")
            .filter(|value| !value.trim().is_empty())
            .context("Eagle element needs name")?;
        let library = element
            .attribute("library")
            .filter(|value| !value.trim().is_empty())
            .with_context(|| format!("Eagle element {reference} needs library"))?;
        let package = element
            .attribute("package")
            .filter(|value| !value.trim().is_empty())
            .with_context(|| format!("Eagle element {reference} needs package"))?;
        let value = element.attribute("value").unwrap_or("");
        let coordinate = |name: &str| -> Result<f64> {
            let raw = element
                .attribute(name)
                .with_context(|| format!("Eagle element {reference} needs {name}"))?;
            let value = raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("Eagle element {reference} has invalid {name} {raw:?}"))?;
            ensure!(
                value.is_finite(),
                "Eagle element {reference} has non-finite {name} {raw:?}"
            );
            Ok(value)
        };
        let x = coordinate("x")?;
        let y = coordinate("y")?;
        let rotation_raw = element.attribute("rot").unwrap_or("R0");
        let element_side = if rotation_raw.trim().to_ascii_uppercase().starts_with('M') {
            Side::Bottom
        } else {
            Side::Top
        };
        if side.is_some_and(|wanted| wanted != element_side) {
            continue;
        }
        let rotation_number: String = rotation_raw
            .chars()
            .filter(|character| !character.is_ascii_alphabetic() && !character.is_whitespace())
            .collect();
        let rotation = if rotation_number.is_empty() {
            0.0
        } else {
            rotation_number.parse::<f64>().with_context(|| {
                format!("Eagle element {reference} has invalid rotation {rotation_raw:?}")
            })?
        };
        let footprint = if add_library_prefix {
            format!("{library}-{package}")
        } else {
            package.to_owned()
        };
        let value = if value.trim().is_empty() {
            String::new()
        } else {
            value.to_owned()
        };
        placements.push(
            ImportedPlacement::new(
                reference.to_owned(),
                footprint,
                value,
                element_side,
                x,
                y,
                rotation,
            )
            .with_context(|| format!("Eagle element {reference}"))?,
        );
    }
    Ok(placements)
}

/// Read an Eagle `mountsmd.ulp` placement list (`.mnt` top or `.mnb` bottom).
///
/// Each non-empty line is `Name X Y Angle [Value] [Package]`, matching Java's
/// whitespace splitting. When the package column is missing or empty, the
/// value becomes the package and no value is kept, as in
/// `EagleMountsmdUlpImporter.parseFile`.
pub fn eagle_mountsmd_ulp(mut reader: impl BufRead, side: Side) -> Result<Vec<ImportedPlacement>> {
    let mut placements = Vec::new();
    let mut input = String::new();
    let mut line_number = 0usize;
    loop {
        input.clear();
        let read = reader
            .read_line(&mut input)
            .context("reading Eagle mountsmd ULP list")?;
        if read == 0 {
            break;
        }
        line_number += 1;
        let line = input.trim();
        if line.is_empty() {
            continue;
        }
        let fields = line.split_whitespace().collect::<Vec<_>>();
        ensure!(
            fields.len() >= 4,
            "Eagle mountsmd line {line_number} needs at least Name, X, Y and Angle"
        );
        let reference = fields[0];
        let coordinate = |raw: &str, name: &str| -> Result<f64> {
            let value = raw.parse::<f64>().with_context(|| {
                format!("Eagle mountsmd line {line_number} has invalid {name} {raw:?}")
            })?;
            ensure!(
                value.is_finite(),
                "Eagle mountsmd line {line_number} has non-finite {name} {raw:?}"
            );
            Ok(value)
        };
        let x = coordinate(fields[1], "X")?;
        let y = coordinate(fields[2], "Y")?;
        let rotation = coordinate(fields[3], "Angle")?;
        let value = fields.get(4).map_or("", |value| value.trim());
        let package = fields.get(5).map_or("", |package| package.trim());
        let (footprint, value) = if package.is_empty() {
            (value, "")
        } else {
            (package, value)
        };
        placements.push(
            ImportedPlacement::new(
                reference.to_owned(),
                footprint.to_owned(),
                value.to_owned(),
                side,
                x,
                y,
                rotation,
            )
            .with_context(|| format!("Eagle mountsmd line {line_number}"))?,
        );
    }
    Ok(placements)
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
    writeln!(
        xml,
        "<openpnp-board name=\"{}\">",
        xml::attribute_value(name)?
    )?;
    writeln!(
        xml,
        "   <dimensions units=\"Millimeters\" x=\"{width}\" y=\"{height}\" z=\"0\" rotation=\"0\"/>"
    )?;
    writeln!(xml, "   <placements>")?;
    for placement in placements {
        let reference = xml::attribute_value(&placement.reference)?;
        let part_id = match ids {
            PartIds::FootprintAndValue if placement.value.is_empty() => placement.footprint.clone(),
            PartIds::FootprintAndValue => format!("{}-{}", placement.footprint, placement.value),
            PartIds::ValueOnly => placement.value.clone(),
        };
        let part_id = xml::attribute_value(&part_id)?;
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
        let placement_type = if placement.fiducial {
            "Fiducial"
        } else {
            "Placement"
        };
        writeln!(
            xml,
            "      <placement version=\"1.4\" id=\"{reference}\" side=\"{side}\" part-id=\"{part_id}\" type=\"{placement_type}\">"
        )?;
        writeln!(
            xml,
            "         <location units=\"Millimeters\" x=\"{x_mm}\" y=\"{y_mm}\" z=\"{z_mm}\" rotation=\"{rotation_deg}\"/>"
        )?;
        if let Some(comments) = placement
            .comments
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            writeln!(
                xml,
                "         <comments>{}</comments>",
                xml::attribute_value(comments)?
            )?;
        }
        writeln!(xml, "      </placement>")?;
    }
    writeln!(xml, "   </placements>\n</openpnp-board>")?;
    writer.write_all(xml.as_bytes())?;
    Ok(())
}
