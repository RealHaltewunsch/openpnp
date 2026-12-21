//! RS-274X Gerber solder-paste pad import ported from
//! `org.openpnp.gui.importer.rs274x.Rs274xParser`.
//!
//! The port follows the Java parser's limited feature set: flashes (`D03`) of
//! rectangular, circular, obround and polygon apertures become board pads.
//! Lines, arcs and regions are parsed and skipped like Java, macro apertures
//! are ignored, and unsupported input fails with the Java error context.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::BufRead;

use anyhow::{Context, Result, anyhow, ensure};

use crate::geometry::Side;
use crate::model::{BoardPad, BoardPadShape, BoardPadType, LengthUnit, Location};
use crate::xml;

/// Parse RS-274X solder paste pads from a Gerber stream.
///
/// Mirrors Java `Rs274xParser.parseSolderPastePads`: each flash creates a
/// `BoardPad` whose name is `D<index>-<count>` using its aperture index.
pub fn gerber_solder_paste(mut reader: impl BufRead, side: Side) -> Result<Vec<BoardPad>> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .context("reading Gerber input")?;
    let mut parser = Parser::new(bytes, side);
    if let Err(error) = parser.run() {
        return Err(anyhow!(
            "ERROR: {}: Uncaught error: {error:#}",
            parser.line_number
        ));
    }
    Ok(parser.pads)
}

/// Write an OpenPnP board XML document containing only solder paste pads.
///
/// The XML uses the same element and attribute names as Java's Board,
/// BoardPad, Location and Pad serialization.
pub fn write_solder_paste_board(
    mut writer: impl std::io::Write,
    name: &str,
    pads: &[BoardPad],
) -> Result<()> {
    let mut xml = String::new();
    writeln!(
        xml,
        "<openpnp-board name=\"{}\">",
        xml::attribute_value(name)?
    )?;
    writeln!(
        xml,
        "   <dimensions units=\"Millimeters\" x=\"0\" y=\"0\" z=\"0\" rotation=\"0\"/>"
    )?;
    writeln!(xml, "   <placements/>")?;
    if !pads.is_empty() {
        writeln!(xml, "   <solder-paste-pads>")?;
        for pad in pads {
            ensure!(
                pad.location.x().is_finite()
                    && pad.location.y().is_finite()
                    && pad.location.z().is_finite()
                    && pad.location.rotation().is_finite(),
                "non-finite solder paste pad location"
            );
            let side = match pad.side {
                Side::Top => "Top",
                Side::Bottom => "Bottom",
            };
            write!(
                xml,
                "      <board-pad type=\"{}\" side=\"{side}\"",
                pad.pad_type.as_str()
            )?;
            if let Some(pad_name) = pad.name.as_deref() {
                write!(xml, " name=\"{}\"", xml::attribute_value(pad_name)?)?;
            }
            writeln!(xml, ">")?;
            let location_units = units_attribute(pad.location.units());
            writeln!(
                xml,
                "         <location{location_units} x=\"{}\" y=\"{}\" z=\"{}\" rotation=\"{}\"/>",
                pad.location.x(),
                pad.location.y(),
                pad.location.z(),
                pad.location.rotation(),
            )?;
            let pad_units = units_attribute(pad.units);
            match &pad.shape {
                BoardPadShape::RoundRectangle {
                    width,
                    height,
                    roundness,
                } => {
                    ensure!(
                        [*width, *height, *roundness]
                            .iter()
                            .all(|value| value.is_finite()),
                        "non-finite solder paste pad geometry"
                    );
                    writeln!(
                        xml,
                        "         <pad class=\"{}\"{pad_units} width=\"{width}\" height=\"{height}\" roundness=\"{roundness}\"/>",
                        pad.shape.java_class()
                    )?;
                }
                BoardPadShape::Circle { radius } => {
                    ensure!(radius.is_finite(), "non-finite solder paste pad geometry");
                    writeln!(
                        xml,
                        "         <pad class=\"{}\"{pad_units} radius=\"{radius}\"/>",
                        pad.shape.java_class()
                    )?;
                }
                BoardPadShape::Ellipse { width, height } => {
                    ensure!(
                        [*width, *height].iter().all(|value| value.is_finite()),
                        "non-finite solder paste pad geometry"
                    );
                    writeln!(
                        xml,
                        "         <pad class=\"{}\"{pad_units} width=\"{width}\" height=\"{height}\"/>",
                        pad.shape.java_class()
                    )?;
                }
            }
            writeln!(xml, "      </board-pad>")?;
        }
        writeln!(xml, "   </solder-paste-pads>")?;
    }
    writeln!(xml, "</openpnp-board>")?;
    writer.write_all(xml.as_bytes())?;
    Ok(())
}

fn units_attribute(units: Option<LengthUnit>) -> String {
    let Some(units) = units else {
        return String::new();
    };
    let name = match units {
        LengthUnit::Meters => "Meters",
        LengthUnit::Centimeters => "Centimeters",
        LengthUnit::Millimeters => "Millimeters",
        LengthUnit::Feet => "Feet",
        LengthUnit::Inches => "Inches",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns",
    };
    format!(" units=\"{name}\"")
}

#[derive(Clone, Copy, Debug)]
enum Aperture {
    Rectangle { index: i64, width: f64, height: f64 },
    Circle { index: i64, diameter: f64 },
}

impl Aperture {
    fn index(self) -> i64 {
        match self {
            Self::Rectangle { index, .. } | Self::Circle { index, .. } => index,
        }
    }

    fn shape(self) -> BoardPadShape {
        match self {
            Self::Rectangle { width, height, .. } => BoardPadShape::RoundRectangle {
                width,
                height,
                roundness: 0.0,
            },
            Self::Circle { diameter, .. } => BoardPadShape::Circle {
                radius: diameter / 2.0,
            },
        }
    }
}

struct Parser {
    bytes: Vec<u8>,
    pos: usize,
    line_number: usize,
    side: Side,
    pads: Vec<BoardPad>,
    unit: Option<LengthUnit>,
    current_aperture: Option<Aperture>,
    current_point: (f64, f64),
    apertures: HashMap<i64, Aperture>,
    aperture_use_counts: HashMap<i64, i64>,
    stopped: bool,
    region_mode: bool,
    region_started: bool,
    coordinate_format_integer_length: i32,
    coordinate_format_decimal_length: i32,
    coordinate_format_trailing_zero_omission: bool,
    coordinate_format_incremental: bool,
}

impl Parser {
    fn new(bytes: Vec<u8>, side: Side) -> Self {
        Self {
            bytes,
            pos: 0,
            line_number: 1,
            side,
            pads: Vec::new(),
            unit: None,
            current_aperture: None,
            current_point: (0.0, 0.0),
            apertures: HashMap::new(),
            aperture_use_counts: HashMap::new(),
            stopped: false,
            region_mode: false,
            region_started: false,
            coordinate_format_integer_length: -1,
            coordinate_format_decimal_length: -1,
            coordinate_format_trailing_zero_omission: false,
            coordinate_format_incremental: false,
        }
    }

    fn error(&self, message: impl AsRef<str>) -> anyhow::Error {
        anyhow!("ERROR: {}: {}", self.line_number, message.as_ref())
    }

    fn run(&mut self) -> Result<()> {
        while !self.stopped {
            self.read_command()?;
        }
        Ok(())
    }

    fn read_command(&mut self) -> Result<()> {
        if self.peek()? == b'%' {
            self.read_extended_code_command()
        } else {
            self.read_function_code_command()
        }
    }

    fn read_function_code_command(&mut self) -> Result<()> {
        let mut coordinate = self.current_point;
        let mut arc_coordinate = (0.0, 0.0);
        while !self.stopped {
            let ch = self.read()?;
            match ch {
                b'*' => return Ok(()),
                b'D' => {
                    self.read_dcode(coordinate, arc_coordinate)?;
                    return Ok(());
                }
                b'G' => {
                    self.read_gcode()?;
                    return Ok(());
                }
                b'M' => {
                    self.read_mcode()?;
                    return Ok(());
                }
                b'X' => coordinate.0 = self.read_coordinate_value()?,
                b'Y' => coordinate.1 = self.read_coordinate_value()?,
                b'I' => arc_coordinate.0 = self.read_coordinate_value()?,
                b'J' => arc_coordinate.1 = self.read_coordinate_value()?,
                other => {
                    return Err(self.error(format!("Unknown function code {}", other as char)));
                }
            }
        }
        Ok(())
    }

    fn read_gcode(&mut self) -> Result<()> {
        let code = self.read_integer()?;
        match code {
            1..=3 => {}
            4 => {
                // Comment: read up to the terminator. The terminator is seen
                // as an empty block by the next command, like in Java.
                self.read_until(b'*')?;
            }
            36 => {
                if self.region_mode {
                    return Err(self.error("Can't start region mode when already in region mode"));
                }
                self.region_mode = true;
                self.region_started = false;
            }
            37 => {
                if !self.region_mode {
                    return Err(self.error("Can't exit region mode, not in region mode"));
                }
                self.close_region()?;
                self.region_mode = false;
            }
            54 | 55 => {}
            70 => self.unit = Some(LengthUnit::Inches),
            71 => self.unit = Some(LengthUnit::Millimeters),
            74 | 75 => {}
            90 => self.coordinate_format_incremental = false,
            91 => self.coordinate_format_incremental = true,
            _ => {}
        }
        Ok(())
    }

    fn read_dcode(&mut self, coordinate: (f64, f64), _arc: (f64, f64)) -> Result<()> {
        let code = self.read_integer()?;
        match code {
            1 => self.perform_d01(coordinate),
            2 => self.perform_d02(coordinate),
            3 => self.perform_d03(coordinate),
            _ => {
                if code < 10 {
                    return Err(self.error(format!("Unknown reserved D code {code}")));
                }
                self.current_aperture = self.apertures.get(&code).copied();
                Ok(())
            }
        }
    }

    fn read_mcode(&mut self) -> Result<()> {
        let code = self.read_integer()?;
        match code {
            0 | 2 => self.stopped = true,
            1 => {}
            _ => {}
        }
        Ok(())
    }

    fn perform_d01(&mut self, coordinate: (f64, f64)) -> Result<()> {
        if self.region_mode {
            self.region_started = true;
        }
        self.current_point = coordinate;
        Ok(())
    }

    fn perform_d02(&mut self, coordinate: (f64, f64)) -> Result<()> {
        if self.region_mode {
            self.close_region()?;
        }
        self.current_point = coordinate;
        Ok(())
    }

    fn perform_d03(&mut self, coordinate: (f64, f64)) -> Result<()> {
        let Some(aperture) = self.current_aperture else {
            return Err(self.error("Can't flash, no current aperture"));
        };
        if self.region_mode {
            return Err(self.error("Can't flash in region mode"));
        }
        let index = aperture.index();
        let counter = self.aperture_use_counts.get(&index).copied().unwrap_or(0);
        let name = format!("D{index:02}-{counter:03}");
        self.aperture_use_counts.insert(index, counter + 1);
        self.pads.push(BoardPad {
            pad_type: BoardPadType::Paste,
            side: self.side,
            location: Location::from_optional_units(
                self.unit,
                coordinate.0,
                coordinate.1,
                0.0,
                0.0,
            ),
            name: Some(name),
            units: self.unit,
            shape: aperture.shape(),
        });
        self.current_point = coordinate;
        Ok(())
    }

    fn close_region(&mut self) -> Result<()> {
        if !self.region_mode {
            return Err(self.error("Can't end region when not in region mode"));
        }
        if self.region_started {
            self.region_started = false;
        }
        Ok(())
    }

    fn read_extended_code_command(&mut self) -> Result<()> {
        if self.read()? != b'%' {
            return Err(self.error("Expected start of extended code command"));
        }
        let high = self.read()? as char;
        let low = self.read()? as char;
        let code = format!("{high}{low}");
        match code.as_str() {
            "FS" => self.read_coordinate_format()?,
            "MO" => self.read_unit()?,
            "AD" => self.read_aperture_definition()?,
            "AM" => {
                while self.peek()? != b'%' {
                    self.read_until(b'*')?;
                    self.read()?;
                }
            }
            "SR" | "LP" | "AS" | "IN" | "IP" | "IR" | "LN" | "MI" | "OF" | "SF" => {
                self.read_until(b'*')?;
                self.read()?;
            }
            _ => {
                while self.peek()? != b'%' {
                    self.read()?;
                }
            }
        }
        if self.read()? != b'%' {
            return Err(self.error("Expected end of extended code command"));
        }
        Ok(())
    }

    fn read_aperture_definition(&mut self) -> Result<()> {
        if self.read()? != b'D' {
            return Err(self.error("Expected aperture D code"));
        }
        let code = self.read_integer()?;
        let kind = self.read()? as char;
        let aperture = match kind {
            'R' => {
                if self.read()? != b',' {
                    return Err(self.error("Expected , in rectangle aperture definition"));
                }
                let width = self.read_decimal()?;
                if self.read()? != b'X' {
                    return Err(self.error("Expected X in rectangle aperture definition"));
                }
                let height = self.read_decimal()?;
                if self.peek()? == b'X' {
                    self.read()?;
                    let _hole_diameter = self.read_decimal()?;
                }
                if self.read()? != b'*' {
                    return Err(self.error("Expected end of data block"));
                }
                Aperture::Rectangle {
                    index: code,
                    width,
                    height,
                }
            }
            'C' => {
                if self.read()? != b',' {
                    return Err(self.error("Expected , in circle aperture definition"));
                }
                let diameter = self.read_decimal()?;
                if self.peek()? == b'X' {
                    self.read()?;
                    let _hole_diameter = self.read_decimal()?;
                }
                if self.read()? != b'*' {
                    return Err(self.error("Expected end of data block"));
                }
                Aperture::Circle {
                    index: code,
                    diameter,
                }
            }
            'O' => {
                if self.read()? != b',' {
                    return Err(self.error("Expected , in obround aperture definition"));
                }
                let width = self.read_decimal()?;
                if self.read()? != b'X' {
                    return Err(self.error("Expected X in obround aperture definition"));
                }
                let height = self.read_decimal()?;
                if self.peek()? == b'X' {
                    self.read()?;
                    let _hole_diameter = self.read_decimal()?;
                }
                if self.read()? != b'*' {
                    return Err(self.error("Expected end of data block"));
                }
                Aperture::Rectangle {
                    index: code,
                    width,
                    height,
                }
            }
            'P' => {
                if self.read()? != b',' {
                    return Err(self.error("Expected , in circle aperture definition"));
                }
                let diameter = self.read_decimal()?;
                if self.read()? != b'X' {
                    return Err(self.error("Expected X in polygon aperture definition"));
                }
                let _number_of_vertices = self.read_integer()?;
                if self.peek()? == b'X' {
                    self.read()?;
                    let _rotation = self.read_decimal()?;
                }
                if self.peek()? == b'X' {
                    self.read()?;
                    let _hole_diameter = self.read_decimal()?;
                }
                if self.read()? != b'*' {
                    return Err(self.error("Expected end of data block"));
                }
                Aperture::Circle {
                    index: code,
                    diameter,
                }
            }
            other => {
                return Err(self.error(format!(
                    "Unhandled aperture definition type {other}, code {code}"
                )));
            }
        };
        self.apertures.insert(code, aperture);
        Ok(())
    }

    fn read_unit(&mut self) -> Result<()> {
        let unit_code = self.read_string(2)?;
        self.unit = match unit_code.as_str() {
            "MM" => Some(LengthUnit::Millimeters),
            "IN" => Some(LengthUnit::Inches),
            _ => return Err(self.error(format!("Unknown unit code {unit_code}"))),
        };
        if self.read()? != b'*' {
            return Err(self.error("Expected end of data block"));
        }
        Ok(())
    }

    fn read_coordinate_format(&mut self) -> Result<()> {
        loop {
            let ch = self.peek()?;
            if !matches!(ch, b'L' | b'T' | b'A' | b'I') {
                break;
            }
            match self.read()? {
                b'L' => self.coordinate_format_trailing_zero_omission = false,
                b'T' => self.coordinate_format_trailing_zero_omission = true,
                b'A' => self.coordinate_format_incremental = false,
                b'I' => self.coordinate_format_incremental = true,
                _ => {}
            }
        }
        if self.read()? != b'X' {
            return Err(self.error("Expected X coordinate format"));
        }
        let x_integer = self.read()? as i32 - b'0' as i32;
        let x_decimal = self.read()? as i32 - b'0' as i32;
        if self.read()? != b'Y' {
            return Err(self.error("Expected Y coordinate format"));
        }
        let y_integer = self.read()? as i32 - b'0' as i32;
        let y_decimal = self.read()? as i32 - b'0' as i32;
        if x_integer != y_integer || x_decimal != y_decimal {
            return Err(self.error(format!(
                "Coordinate format X does not match Y: {x_integer}.{x_decimal} != {y_integer}.{y_decimal}"
            )));
        }
        self.coordinate_format_integer_length = x_integer;
        self.coordinate_format_decimal_length = x_decimal;
        if self.read()? != b'*' {
            return Err(self.error("Expected end of data block"));
        }
        Ok(())
    }

    fn read_coordinate_value(&mut self) -> Result<f64> {
        if self.coordinate_format_incremental {
            return Err(self.error("Incremental coordinate format not supported"));
        }
        if self.coordinate_format_trailing_zero_omission {
            return Err(self.error("Trailing zero omission not supported"));
        }
        if self.coordinate_format_integer_length == -1
            || self.coordinate_format_decimal_length == -1
        {
            return Err(self.error("Coordinate format not specified."));
        }
        if self.coordinate_format_integer_length < 0 || self.coordinate_format_decimal_length <= 0 {
            return Err(self.error("Invalid coordinate format"));
        }
        let value = self.read_integer()?;
        let integer_length = self.coordinate_format_integer_length as usize;
        let decimal_length = self.coordinate_format_decimal_length as usize;
        let total_length = integer_length
            .checked_add(decimal_length)
            .ok_or_else(|| self.error("Invalid coordinate format"))?;
        let mut digits = value.unsigned_abs().to_string();
        while digits.len() < total_length {
            digits.insert(0, '0');
        }
        let decimal_part_length = decimal_length - 1;
        if integer_length + decimal_part_length > digits.len() {
            return Err(self.error("Invalid coordinate value"));
        }
        let integer_part = &digits[..integer_length];
        let decimal_part = &digits[integer_length..integer_length + decimal_part_length];
        let text = if decimal_part.is_empty() {
            format!("{integer_part}.0")
        } else {
            format!("{integer_part}.{decimal_part}")
        };
        let parsed = text
            .parse::<f64>()
            .map_err(|_| self.error("Invalid coordinate value"))?;
        if !parsed.is_finite() {
            return Err(self.error("Non-finite coordinate in Gerber file"));
        }
        Ok(if value < 0 { -parsed } else { parsed })
    }

    fn read_until(&mut self, ch: u8) -> Result<String> {
        let mut out = String::new();
        while self.peek()? != ch {
            out.push(self.read()? as char);
        }
        Ok(out)
    }

    fn read_string(&mut self, length: usize) -> Result<String> {
        let mut out = String::with_capacity(length);
        for _ in 0..length {
            out.push(self.read()? as char);
        }
        Ok(out)
    }

    fn read_decimal(&mut self) -> Result<f64> {
        let negative = match self.peek()? {
            b'-' => {
                self.read()?;
                true
            }
            b'+' => {
                self.read()?;
                false
            }
            _ => false,
        };
        let mut text = String::new();
        loop {
            let ch = self.peek()?;
            if !ch.is_ascii_digit() && ch != b'.' {
                break;
            }
            text.push(self.read()? as char);
        }
        if text.is_empty() {
            return Err(self.error("Invalid decimal number"));
        }
        if text.starts_with('.') {
            text.insert(0, '0');
        }
        if text.ends_with('.') {
            text.push('0');
        }
        let value = text
            .parse::<f64>()
            .map_err(|_| self.error(format!("Invalid decimal number {text:?}")))?;
        ensure!(
            value.is_finite(),
            "non-finite decimal number in Gerber file"
        );
        Ok(if negative { -value } else { value })
    }

    fn read_integer(&mut self) -> Result<i64> {
        let negative = match self.peek()? {
            b'-' => {
                self.read()?;
                true
            }
            b'+' => {
                self.read()?;
                false
            }
            _ => false,
        };
        let mut text = String::new();
        while self.peek()?.is_ascii_digit() {
            text.push(self.read()? as char);
        }
        if text.is_empty() {
            return Err(self.error("Invalid integer number"));
        }
        let value = text
            .parse::<i64>()
            .map_err(|_| self.error(format!("Invalid integer number {text:?}")))?;
        Ok(if negative { -value } else { value })
    }

    fn read(&mut self) -> Result<u8> {
        self.skip_crlf()?;
        let ch = self.peek_internal()?;
        self.pos += 1;
        Ok(ch)
    }

    fn peek(&mut self) -> Result<u8> {
        self.skip_crlf()?;
        self.peek_internal()
    }

    fn skip_crlf(&mut self) -> Result<()> {
        loop {
            let ch = self.peek_internal()?;
            if ch == b'\n' {
                self.line_number += 1;
                self.pos += 1;
            } else if ch == b'\r' {
                self.pos += 1;
            } else {
                return Ok(());
            }
        }
    }

    fn peek_internal(&self) -> Result<u8> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| self.error("Unexpected end of stream"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{gerber_solder_paste, write_solder_paste_board};
    use crate::geometry::Side;
    use crate::model::{Board, BoardPadShape, LengthUnit};

    fn parse(input: &str, side: Side) -> Vec<crate::model::BoardPad> {
        gerber_solder_paste(Cursor::new(input.as_bytes()), side).unwrap()
    }

    #[test]
    fn flashes_rect_circle_obround_and_polygon_apertures() {
        let gerber = "\
%FSLAX24Y24*%
%MOMM*%
%ADD10R,1.0X0.5*%
%ADD11C,0.6*%
%ADD12O,2.0X1.0*%
%ADD13P,1.0X6*%
D10*
X012500Y003400D03*
X020000Y003400D03*
D11*
X030000Y003400D03*
D12*
X040000Y003400D03*
D13*
X050000Y003400D03*
M02*
";
        let pads = parse(gerber, Side::Top);
        assert_eq!(pads.len(), 5);
        assert_eq!(pads[0].name.as_deref(), Some("D10-000"));
        assert_eq!(pads[1].name.as_deref(), Some("D10-001"));
        assert_eq!(pads[2].name.as_deref(), Some("D11-000"));
        assert_eq!(pads[3].name.as_deref(), Some("D12-000"));
        assert_eq!(pads[4].name.as_deref(), Some("D13-000"));
        assert_eq!(pads[0].location.x(), 1.25);
        assert_eq!(pads[0].location.y(), 0.34);
        assert_eq!(pads[0].location.z(), 0.0);
        assert_eq!(pads[0].location.rotation(), 0.0);
        assert_eq!(pads[0].location.units(), Some(LengthUnit::Millimeters));
        assert_eq!(pads[0].units, Some(LengthUnit::Millimeters));
        assert_eq!(
            pads[0].shape,
            BoardPadShape::RoundRectangle {
                width: 1.0,
                height: 0.5,
                roundness: 0.0,
            }
        );
        assert_eq!(pads[2].shape, BoardPadShape::Circle { radius: 0.3 });
        assert_eq!(
            pads[3].shape,
            BoardPadShape::RoundRectangle {
                width: 2.0,
                height: 1.0,
                roundness: 0.0,
            }
        );
        assert_eq!(pads[4].shape, BoardPadShape::Circle { radius: 0.5 });
        assert_eq!(pads[1].location.x(), 2.0);
    }

    #[test]
    fn uses_inches_and_java_coordinate_rounding() {
        let gerber = "\
%MOIN*%
%FSLAX25Y25*%
%ADD10R,0.5X0.25X0.1*%
D10*
X0125000Y0025000D03*
M02*
";
        let pads = parse(gerber, Side::Bottom);
        assert_eq!(pads.len(), 1);
        assert_eq!(pads[0].side, Side::Bottom);
        assert_eq!(pads[0].location.units(), Some(LengthUnit::Inches));
        assert_eq!(pads[0].units, Some(LengthUnit::Inches));
        // Java uses decimalLength - 1 digits and drops the last coordinate digit.
        assert_eq!(pads[0].location.x(), 1.25);
        assert_eq!(pads[0].location.y(), 0.25);
        assert_eq!(
            pads[0].shape,
            BoardPadShape::RoundRectangle {
                width: 0.5,
                height: 0.25,
                roundness: 0.0,
            }
        );
    }

    #[test]
    fn handles_negative_coordinates_comments_and_regions() {
        let gerber = "\
%FSLAX24Y24*%
%MOMM*%
%ADD10R,1.0X0.5*%
G04 comment*
D10*
G36*
X000000Y000000D02*
X010000Y000000D01*
G37*
X020000Y002000D03*
D10*
X-020000Y-002000D03*
M02*
";
        let pads = parse(gerber, Side::Top);
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[0].name.as_deref(), Some("D10-000"));
        assert_eq!((pads[0].location.x(), pads[0].location.y()), (2.0, 0.2));
        assert_eq!(pads[1].name.as_deref(), Some("D10-001"));
        assert_eq!((pads[1].location.x(), pads[1].location.y()), (-2.0, -0.2));
    }

    #[test]
    fn rejects_unsupported_and_invalid_gerber_input() {
        let unchanged = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10R,1.0X0.5*%\nB*\n";
        let error = gerber_solder_paste(Cursor::new(unchanged.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Unknown function code B"), "{error}");

        let incremental = "%FSLIX24Y24*%\n%MOMM*%\n%ADD10R,1.0X0.5*%\nD10*\nX125000D03*\n";
        let error = gerber_solder_paste(Cursor::new(incremental.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Incremental coordinate format not supported"),
            "{error}"
        );

        let trailing = "%FSTAX24Y24*%\n%MOMM*%\n%ADD10R,1.0X0.5*%\nD10*\nX125000D03*\n";
        let error = gerber_solder_paste(Cursor::new(trailing.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Trailing zero omission not supported"),
            "{error}"
        );

        let no_aperture = "%FSLAX24Y24*%\n%MOMM*%\nD10*\nX000000Y000000D03*\n";
        let error = gerber_solder_paste(Cursor::new(no_aperture.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Can't flash, no current aperture"),
            "{error}"
        );

        let reserved = "%FSLAX24Y24*%\n%MOMM*%\nD05*\n";
        let error = gerber_solder_paste(Cursor::new(reserved.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Unknown reserved D code 5"), "{error}");

        let bad_aperture = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10Q,1.0*%\n";
        let error = gerber_solder_paste(Cursor::new(bad_aperture.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Unhandled aperture definition type Q, code 10"),
            "{error}"
        );

        let region_flash =
            "%FSLAX24Y24*%\n%MOMM*%\n%ADD10R,1.0X0.5*%\nD10*\nG36*\nX010000Y000000D03*\n";
        let error = gerber_solder_paste(Cursor::new(region_flash.as_bytes()), Side::Top)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Can't flash in region mode"), "{error}");
    }

    #[test]
    fn parses_repository_gerber_samples() {
        let top = gerber_solder_paste(
            Cursor::new(include_bytes!("../samples/Demo Board/Demo Board v2.GTP").as_slice()),
            Side::Top,
        )
        .unwrap();
        assert!(!top.is_empty());
        assert!(top.iter().all(|pad| pad.side == Side::Top));
        assert!(top.iter().all(|pad| pad.units == Some(LengthUnit::Inches)));
        assert!(top.iter().all(|pad| pad.name.is_some()));
        assert!(top.windows(2).all(|pair| pair[0].name != pair[1].name));

        let bottom = gerber_solder_paste(
            Cursor::new(include_bytes!("../samples/Demo Board/Demo Board v2.GBP").as_slice()),
            Side::Bottom,
        )
        .unwrap();
        assert!(!bottom.is_empty());
        assert!(bottom.iter().all(|pad| pad.side == Side::Bottom));
        assert!(
            bottom
                .iter()
                .all(|pad| pad.units == Some(LengthUnit::Inches))
        );
        assert!(bottom.windows(2).all(|pair| pair[0].name != pair[1].name));
    }

    #[test]
    fn writes_board_xml_that_round_trips_through_the_board_model() {
        let gerber = "\
%FSLAX24Y24*%
%MOMM*%
%ADD10R,1.0X0.5*%
%ADD11C,0.6*%
D10*
X012500Y003400D03*
D11*
X030000Y003400D03*
M02*
";
        let pads = parse(gerber, Side::Top);
        let mut output = Vec::new();
        write_solder_paste_board(&mut output, "Paste & \"Test\"", &pads).unwrap();
        let output = String::from_utf8(output).unwrap();
        let board = Board::from_xml(&output).unwrap();
        assert_eq!(board.name.as_deref(), Some("Paste & \"Test\""));
        assert!(board.placements.is_empty());
        assert_eq!(board.solder_paste_pads.len(), pads.len());
        assert_eq!(board.solder_paste_pads[0].name.as_deref(), Some("D10-000"));
        assert_eq!(
            board.solder_paste_pads[0].shape,
            BoardPadShape::RoundRectangle {
                width: 1.0,
                height: 0.5,
                roundness: 0.0,
            }
        );
        assert_eq!(
            board.solder_paste_pads[1].shape,
            BoardPadShape::Circle { radius: 0.3 }
        );
        assert_eq!(board.solder_paste_pads[0].location.x(), 1.25);
        assert_eq!(board.solder_paste_pads[0].location.y(), 0.34);
        assert_eq!(
            board.solder_paste_pads[0].location.units(),
            Some(LengthUnit::Millimeters)
        );
    }
}
