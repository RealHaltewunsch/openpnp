//! Board model ported from `org.openpnp.model.Board`.
//!
//! A board is a placements holder with a name, physical dimensions and a list
//! of placements and fiducials. Legacy `<fiducials>` lists stay readable.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::{parse_dimensions, parse_location_node, parse_placement_lists};
use super::{Identifiable, LengthUnit, Location, Named, Placement};
use crate::geometry::Side;
use crate::xml::{self, Element};

/// A board definition loaded from an `openpnp-board` XML file.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub name: Option<String>,
    /// Legacy root `class` attribute, kept when present.
    pub class_name: Option<String>,
    pub version: Option<f64>,
    pub dimensions: Location,
    pub placements: Vec<Placement>,
    /// Solder paste pads imported from a Gerber paste layer.
    pub solder_paste_pads: Vec<BoardPad>,
}

impl Board {
    /// Load an `openpnp-board` XML file from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        xml::read(path, "openpnp-board", |root| {
            Self::parse_root(root).with_context(|| format!("reading board {}", path.display()))
        })
    }

    /// Parse an `openpnp-board` XML document from a string.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("openpnp-board.xml"),
            source,
            "openpnp-board",
            Self::parse_root,
        )
    }

    pub(crate) fn parse_root(root: Element<'_, '_>) -> Result<Self> {
        let name = root
            .attribute("name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let class_name = root
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let version = match root.attribute("version") {
            Some(raw) => {
                let value = raw
                    .trim()
                    .parse::<f64>()
                    .with_context(|| format!("invalid board version {raw:?}"))?;
                anyhow::ensure!(value.is_finite(), "non-finite board version");
                Some(value)
            }
            None => None,
        };
        let mut solder_paste_pads = Vec::new();
        for entry in xml::elements(root, "solder-paste-pads") {
            ensure!(
                entry.has_tag_name("board-pad"),
                "expected <board-pad> in <solder-paste-pads>, found <{}>",
                entry.tag_name().name()
            );
            solder_paste_pads
                .push(BoardPad::parse(entry).context("invalid board solder paste pad")?);
        }
        Ok(Self {
            name,
            class_name,
            version,
            dimensions: parse_dimensions(root).context("invalid board dimensions")?,
            placements: parse_placement_lists(root, &["placements", "fiducials"])
                .context("invalid board placements")?,
            solder_paste_pads,
        })
    }

    /// All placements that are fiducials, including legacy fiducial entries.
    pub fn fiducials(&self) -> impl Iterator<Item = &Placement> {
        self.placements
            .iter()
            .filter(|placement| placement.is_fiducial())
    }

    /// Look up a placement by ID and optional side filter.
    pub fn placement(&self, id: &str) -> Option<&Placement> {
        self.placements.iter().find(|placement| placement.id == id)
    }
}

/// Solder paste pad role, matching Java `BoardPad.Type`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoardPadType {
    #[default]
    Paste,
    Ignore,
}

impl BoardPadType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Paste => "Paste",
            Self::Ignore => "Ignore",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "Paste" => Some(Self::Paste),
            "Ignore" => Some(Self::Ignore),
            _ => None,
        }
    }
}

/// Pad geometry used by a solder paste pad, matching Java `Pad` subclasses.
#[derive(Clone, Debug, PartialEq)]
pub enum BoardPadShape {
    RoundRectangle {
        width: f64,
        height: f64,
        roundness: f64,
    },
    Circle {
        radius: f64,
    },
    Ellipse {
        width: f64,
        height: f64,
    },
}

impl BoardPadShape {
    /// Java class name written by SimpleXML for this pad shape.
    pub const fn java_class(&self) -> &'static str {
        match self {
            Self::RoundRectangle { .. } => "org.openpnp.model.Pad$RoundRectangle",
            Self::Circle { .. } => "org.openpnp.model.Pad$Circle",
            Self::Ellipse { .. } => "org.openpnp.model.Pad$Ellipse",
        }
    }

    fn parse(node: Element<'_, '_>) -> Result<Self> {
        let class_name = xml::required(node, "class")?;
        let shape = class_name.rsplit(['$', '.']).next().unwrap_or(class_name);
        let number = |name: &str| xml::number_attr(node, name, 0.0);
        match shape {
            "RoundRectangle" => Ok(Self::RoundRectangle {
                width: number("width")?,
                height: number("height")?,
                roundness: number("roundness")?,
            }),
            "Circle" => Ok(Self::Circle {
                radius: number("radius")?,
            }),
            "Ellipse" => Ok(Self::Ellipse {
                width: number("width")?,
                height: number("height")?,
            }),
            other => bail!("unsupported board pad class {other:?}"),
        }
    }
}

/// One solder paste pad from a board's `<solder-paste-pads>` list.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardPad {
    pub pad_type: BoardPadType,
    pub side: Side,
    pub location: Location,
    pub name: Option<String>,
    /// Units of the pad geometry. Missing only for Gerber files without a unit command.
    pub units: Option<LengthUnit>,
    pub shape: BoardPadShape,
}

impl BoardPad {
    fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let pad_type = match entry.attribute("type") {
            Some(raw) => BoardPadType::parse(raw.trim())
                .with_context(|| format!("invalid board pad type {raw:?}"))?,
            None => BoardPadType::Paste,
        };
        let side = xml::side(entry)?;
        let location = match xml::child(entry, "location") {
            Some(node) => parse_location_node(node).context("invalid board pad location")?,
            None => Location::origin(),
        };
        let name = entry
            .attribute("name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let pad_node = xml::child(entry, "pad").context("<board-pad> requires <pad>")?;
        let units = match pad_node.attribute("units") {
            Some(raw) => {
                Some(LengthUnit::parse(raw).with_context(|| format!("invalid pad units {raw:?}"))?)
            }
            None => Some(LengthUnit::Millimeters),
        };
        let shape = BoardPadShape::parse(pad_node).context("invalid solder paste pad geometry")?;
        ensure!(
            location.x().is_finite()
                && location.y().is_finite()
                && location.z().is_finite()
                && location.rotation().is_finite(),
            "non-finite solder paste pad location"
        );
        Ok(Self {
            pad_type,
            side,
            location,
            name,
            units,
            shape,
        })
    }
}

impl Identifiable for Board {
    fn id(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }
}

impl Named for Board {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

#[cfg(test)]
mod tests {
    use super::{Board, BoardPadShape, BoardPadType};
    use crate::geometry::Side;
    use crate::model::LengthUnit;

    #[test]
    fn parses_and_preserves_solder_paste_pads() {
        let board = Board::from_xml(
            r#"<openpnp-board name="paste">
                <dimensions units="Millimeters" x="20" y="10"/>
                <placements/>
                <solder-paste-pads>
                    <board-pad type="Paste" side="Bottom" name="D10-000">
                        <location units="Inches" x="1.25" y="0.5" z="0.0" rotation="0.0"/>
                        <pad class="org.openpnp.model.Pad$RoundRectangle" units="Inches"
                             width="0.5" height="0.25" roundness="10.0"/>
                    </board-pad>
                    <board-pad name="circle">
                        <location units="Millimeters" x="3" y="4"/>
                        <pad class="org.openpnp.model.Pad$Circle" units="Millimeters" radius="0.75"/>
                    </board-pad>
                </solder-paste-pads>
            </openpnp-board>"#,
        )
        .unwrap();
        assert_eq!(board.solder_paste_pads.len(), 2);
        let first = &board.solder_paste_pads[0];
        assert_eq!(first.pad_type, BoardPadType::Paste);
        assert_eq!(first.side, Side::Bottom);
        assert_eq!(first.name.as_deref(), Some("D10-000"));
        assert_eq!(first.location.units(), Some(LengthUnit::Inches));
        assert_eq!((first.location.x(), first.location.y()), (1.25, 0.5));
        assert_eq!(
            first.shape,
            BoardPadShape::RoundRectangle {
                width: 0.5,
                height: 0.25,
                roundness: 10.0,
            }
        );
        let second = &board.solder_paste_pads[1];
        assert_eq!(second.pad_type, BoardPadType::Paste);
        assert_eq!(second.side, Side::Top);
        assert_eq!(second.shape, BoardPadShape::Circle { radius: 0.75 });
    }

    #[test]
    fn rejects_unknown_board_pad_details() {
        let bad_type = r#"<openpnp-board><solder-paste-pads>
            <board-pad type="Glue"><pad class="Circle" radius="1"/></board-pad>
        </solder-paste-pads></openpnp-board>"#;
        assert!(Board::from_xml(bad_type).is_err());
        let bad_shape = r#"<openpnp-board><solder-paste-pads>
            <board-pad><pad class="Polygon"/></board-pad>
        </solder-paste-pads></openpnp-board>"#;
        assert!(Board::from_xml(bad_shape).is_err());
    }
}
