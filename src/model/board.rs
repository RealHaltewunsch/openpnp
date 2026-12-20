//! Board model ported from `org.openpnp.model.Board`.
//!
//! A board is a placements holder with a name, physical dimensions and a list
//! of placements and fiducials. Legacy `<fiducials>` lists stay readable.

use std::path::Path;

use anyhow::{Context, Result};

use super::placement::{parse_dimensions, parse_placement_lists};
use super::{Identifiable, Location, Named, Placement};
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
        Ok(Self {
            name,
            class_name,
            version,
            dimensions: parse_dimensions(root).context("invalid board dimensions")?,
            placements: parse_placement_lists(root, &["placements", "fiducials"])
                .context("invalid board placements")?,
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
