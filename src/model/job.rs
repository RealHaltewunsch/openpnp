//! Job model ported from `org.openpnp.model.Job`.
//!
//! A job holds a modern `root-panel` tree, deprecated legacy array panels and
//! board locations, plus placement state maps. Legacy XML class names, element
//! names and map formats stay readable.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::panel::HolderKind;
use super::{ErrorHandling, Location, Panel};
use crate::geometry::Side;
use crate::xml::{self, Element};

/// Separator used by OpenPnP for composite state keys and unique holder IDs.
pub(crate) const ID_SEPARATOR: &str = "⇒";

/// Job-wide error handling, matching Java's `Job.ErrorHandling`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobErrorHandling {
    #[default]
    Alert,
    Defer,
}

/// A location from a deprecated job-level `<board-locations>` list.
///
/// Modern jobs store locations as `Panel.children`; this model keeps the old
/// flat list readable without rewriting legacy job files.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyJobLocation {
    pub kind: HolderKind,
    /// Saved ID. Legacy board locations often omit this; the planner assigns
    /// their effective job IDs.
    pub id: String,
    pub file_name: String,
    pub side: Side,
    pub location: Location,
    pub check_fiducials: bool,
    pub locally_enabled: bool,
    /// Deprecated per-location placed status, retained for old job files.
    pub placed: HashMap<String, bool>,
}

impl LegacyJobLocation {
    fn parse(element: Element<'_, '_>) -> Result<Self> {
        let kind = match (element.tag_name().name(), element.attribute("class")) {
            ("board-location", _) | ("object", Some("org.openpnp.model.BoardLocation")) => {
                HolderKind::Board
            }
            ("panel-location", _) | ("object", Some("org.openpnp.model.PanelLocation")) => {
                HolderKind::Panel
            }
            (name, class) => bail!("unsupported child element <{name}> with class {class:?}"),
        };
        let file_name = element
            .attribute("board-file")
            .filter(|_| matches!(kind, HolderKind::Board))
            .or_else(|| element.attribute("file-name"))
            .filter(|file| !file.trim().is_empty())
            .context("board or panel location needs a file name")?
            .to_owned();
        let locally_enabled = match element.attribute("enabled") {
            Some(legacy) => xml::boolean(legacy)?,
            None => xml::bool_attr(element, "locally-enabled", true)?,
        };
        Ok(Self {
            kind,
            id: element.attribute("id").unwrap_or_default().to_owned(),
            file_name,
            side: xml::side(element)?,
            location: Location::from_pose(xml::location(element, "location")?),
            check_fiducials: xml::bool_attr(element, "check-fiducials", false)?,
            locally_enabled,
            placed: xml::bool_map(element, "placed")?,
        })
    }
}

/// A job loaded from an `openpnp-job` XML file.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub version: Option<f64>,
    /// Modern root panel. `None` means the job uses the legacy layout.
    pub root_panel: Option<Panel>,
    /// Deprecated job-level `<panels>` entries. Current legacy files use one
    /// array panel.
    pub legacy_panels: Vec<Panel>,
    /// Deprecated flat `<board-locations>` list.
    pub legacy_board_locations: Vec<LegacyJobLocation>,
    pub placed_status_map: HashMap<String, bool>,
    pub enabled_state_map: HashMap<String, bool>,
    pub check_fiducials_state_map: HashMap<String, bool>,
    pub error_handling_state_map: HashMap<String, ErrorHandling>,
    pub error_handling: JobErrorHandling,
}

impl Job {
    /// Load an `openpnp-job` XML file from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        xml::read(path, "openpnp-job", |root| {
            Self::parse_root(root).with_context(|| format!("reading job {}", path.display()))
        })
    }

    /// Parse an `openpnp-job` XML document from a string.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("openpnp-job.xml"),
            source,
            "openpnp-job",
            Self::parse_root,
        )
    }

    pub(crate) fn parse_root(root: Element<'_, '_>) -> Result<Self> {
        let version = parse_version(root)?;
        let mut legacy_panels = Vec::new();
        for entry in xml::elements(root, "panels") {
            ensure!(
                entry.has_tag_name("panel"),
                "expected <panel> in legacy <panels>"
            );
            ensure!(
                legacy_panels.is_empty(),
                "legacy jobs support one array panel"
            );
            legacy_panels.push(parse_validated_panel(entry)?);
        }

        let legacy_elements = xml::elements(root, "board-locations").collect::<Vec<_>>();
        let root_panel_element = xml::child(root, "root-panel");
        let mut root_panel = None;
        let mut legacy_board_locations = Vec::new();
        if let Some(element) = root_panel_element {
            ensure!(
                legacy_elements.is_empty() && legacy_panels.is_empty(),
                "job contains both root-panel and legacy board-locations or panels"
            );
            root_panel = Some(parse_validated_panel(element)?);
        } else {
            for element in legacy_elements {
                legacy_board_locations.push(LegacyJobLocation::parse(element)?);
            }
        }

        Ok(Self {
            version,
            root_panel,
            legacy_panels,
            legacy_board_locations,
            placed_status_map: xml::bool_map(root, "placed-status-map")?,
            enabled_state_map: xml::bool_map(root, "enabled-state-map")?,
            check_fiducials_state_map: xml::bool_map(root, "check-fiducials-state-map")?,
            error_handling_state_map: error_handling_map(root, "error-handling-state-map")?,
            error_handling: parse_error_handling(root)?,
        })
    }

    pub fn is_legacy_layout(&self) -> bool {
        self.root_panel.is_none()
    }

    pub fn legacy_array_panel(&self) -> Option<&Panel> {
        self.legacy_panels.first()
    }

    pub fn retrieve_placed_status(&self, holder_id: &str, placement_id: &str) -> bool {
        self.placed_status_map
            .get(&placement_status_key(holder_id, placement_id))
            .copied()
            .unwrap_or(false)
    }

    pub fn store_placed_status(&mut self, holder_id: &str, placement_id: &str, placed: bool) {
        self.placed_status_map
            .insert(placement_status_key(holder_id, placement_id), placed);
    }

    pub fn remove_placed_status(&mut self, holder_id: &str, placement_id: &str) {
        self.placed_status_map
            .remove(&placement_status_key(holder_id, placement_id));
    }

    pub fn remove_all_placed_status(&mut self) {
        self.placed_status_map.clear();
    }

    pub fn retrieve_enabled_state(
        &self,
        holder_id: &str,
        placement_id: Option<&str>,
        default: bool,
    ) -> bool {
        self.enabled_state_map
            .get(&holder_state_key(holder_id, placement_id))
            .copied()
            .unwrap_or(default)
    }

    pub fn store_enabled_state(
        &mut self,
        holder_id: &str,
        placement_id: Option<&str>,
        enabled: bool,
    ) {
        self.enabled_state_map
            .insert(holder_state_key(holder_id, placement_id), enabled);
    }

    pub fn remove_enabled_state(&mut self, holder_id: &str, placement_id: Option<&str>) {
        self.enabled_state_map
            .remove(&holder_state_key(holder_id, placement_id));
    }

    pub fn remove_all_enabled_state(&mut self) {
        self.enabled_state_map.clear();
    }

    pub fn retrieve_check_fiducials_state(&self, holder_id: &str, default: bool) -> bool {
        self.check_fiducials_state_map
            .get(holder_id)
            .copied()
            .unwrap_or(default)
    }

    pub fn store_check_fiducials_state(&mut self, holder_id: &str, enabled: bool) {
        self.check_fiducials_state_map
            .insert(holder_id.to_owned(), enabled);
    }

    pub fn remove_check_fiducials_state(&mut self, holder_id: &str) {
        self.check_fiducials_state_map.remove(holder_id);
    }

    pub fn remove_all_check_fiducials_state(&mut self) {
        self.check_fiducials_state_map.clear();
    }

    pub fn retrieve_error_handling_state(
        &self,
        holder_id: &str,
        placement_id: &str,
        default: ErrorHandling,
    ) -> ErrorHandling {
        self.error_handling_state_map
            .get(&placement_status_key(holder_id, placement_id))
            .copied()
            .unwrap_or(default)
    }

    pub fn store_error_handling_state(
        &mut self,
        holder_id: &str,
        placement_id: &str,
        error_handling: ErrorHandling,
    ) {
        self.error_handling_state_map.insert(
            placement_status_key(holder_id, placement_id),
            error_handling,
        );
    }

    pub fn remove_error_handling_state(&mut self, holder_id: &str, placement_id: &str) {
        self.error_handling_state_map
            .remove(&placement_status_key(holder_id, placement_id));
    }

    pub fn remove_all_error_handling_state(&mut self) {
        self.error_handling_state_map.clear();
    }
}

fn placement_status_key(holder_id: &str, placement_id: &str) -> String {
    format!("{holder_id}{ID_SEPARATOR}{placement_id}")
}

fn holder_state_key(holder_id: &str, placement_id: Option<&str>) -> String {
    match placement_id {
        Some(placement_id) => placement_status_key(holder_id, placement_id),
        None => holder_id.to_owned(),
    }
}

fn parse_version(root: Element<'_, '_>) -> Result<Option<f64>> {
    let Some(raw) = root.attribute("version") else {
        return Ok(None);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid job version {raw:?}"))?;
    ensure!(value.is_finite(), "non-finite job version");
    Ok(Some(value))
}

fn parse_error_handling(root: Element<'_, '_>) -> Result<JobErrorHandling> {
    match xml::child(root, "error-handling")
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None | Some("Alert") => Ok(JobErrorHandling::Alert),
        Some("Defer") => Ok(JobErrorHandling::Defer),
        Some(other) => bail!("invalid job error-handling {other:?}"),
    }
}

fn error_handling_map(root: Element<'_, '_>, name: &str) -> Result<HashMap<String, ErrorHandling>> {
    let mut result = HashMap::new();
    for entry in xml::elements(root, name) {
        let key = xml::child(entry, "string")
            .and_then(|node| node.text())
            .with_context(|| format!("missing key in <{name}>"))?;
        let value = entry
            .children()
            .find(|node| node.is_element() && !node.has_tag_name("string"))
            .with_context(|| format!("missing value for {key:?} in <{name}>"))?;
        let raw = value.text().unwrap_or_default().trim();
        let parsed = match raw {
            "Default" => ErrorHandling::Default,
            "Alert" => ErrorHandling::Alert,
            "Defer" => ErrorHandling::Defer,
            other => bail!("invalid error-handling {other:?} for {key:?} in <{name}>"),
        };
        ensure!(
            result.insert(key.to_owned(), parsed).is_none(),
            "duplicate key {key:?} in <{name}>"
        );
    }
    Ok(result)
}

fn parse_validated_panel(element: Element<'_, '_>) -> Result<Panel> {
    let panel = Panel::parse_root(element)?;
    for placement in &panel.placements {
        ensure!(
            !placement.id.contains(ID_SEPARATOR),
            "ambiguous placement ID {:?} on {:?}",
            placement.id,
            placement.side
        );
    }
    for id in &panel.pseudo_placement_ids {
        ensure!(
            id.contains(ID_SEPARATOR),
            "invalid or duplicate pseudo-placement ID {id:?}"
        );
    }
    Ok(panel)
}
