//! Central OpenPnP configuration directory model.
//!
//! Mirrors `org.openpnp.model.Configuration` for the top-level resource files:
//! the machine/parts/packages load through [`MachineConfiguration`], while
//! boards, panels and vision settings are catalogued here with their saved
//! legacy class names and references.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::machine::{MachineConfiguration, MachineStructure, Nozzle, Package, Part};
use crate::model::{Board, Panel};
use crate::xml::{self, Element};

/// A board referenced from `boards.xml`.
///
/// Java's `BoardsConfigurationHolder` stores only file paths. The referenced
/// `<openpnp-board>` file is loaded as a [`Board`] model; relative references
/// are resolved against the configuration directory.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardReference {
    pub reference: String,
    pub path: PathBuf,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub board: Board,
}

/// A panel referenced from `panels.xml`.
///
/// Java's `PanelsConfigurationHolder` stores only file paths. The referenced
/// `<openpnp-panel>` file is loaded as a [`Panel`] model; relative references
/// are resolved against the configuration directory.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelReference {
    pub reference: String,
    pub path: PathBuf,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub panel: Panel,
}

/// A vision-settings entry from `vision-settings.xml`.
///
/// Keeps the XML class name so legacy `BottomVisionSettings` and
/// `FiducialVisionSettings` entries remain distinguishable until their
/// pipeline payloads are ported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisionSettingsRecord {
    pub id: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub class_name: Option<String>,
}

/// Loaded OpenPnP configuration directory.
#[derive(Debug)]
pub struct Configuration {
    directory: PathBuf,
    machine: MachineConfiguration,
    boards: Vec<BoardReference>,
    panels: Vec<PanelReference>,
    vision_settings: Vec<VisionSettingsRecord>,
    warnings: Vec<String>,
}

impl Configuration {
    /// Load the configuration directory.
    ///
    /// `machine.xml`, `parts.xml` and `packages.xml` are required by the
    /// existing [`MachineConfiguration`] loader. `boards.xml`, `panels.xml`
    /// and `vision-settings.xml` are optional: missing files yield empty
    /// lists, as OpenPnP falls back to its empty default resource files.
    /// Missing or corrupt referenced board/panel files are skipped with a
    /// warning, matching Java's catalog loading.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self> {
        let directory = directory.as_ref();
        let machine = MachineConfiguration::load(directory)?;
        let mut warnings = Vec::new();
        let boards = load_boards(directory, &mut warnings)?;
        let panels = load_panels(directory, &mut warnings)?;
        let vision_settings = load_vision_settings(directory)?;
        Ok(Self {
            directory: directory.to_path_buf(),
            machine,
            boards,
            panels,
            vision_settings,
            warnings,
        })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Path to the machine file in this configuration directory.
    pub fn machine_xml_path(&self) -> PathBuf {
        self.directory.join("machine.xml")
    }

    pub fn machine_configuration(&self) -> &MachineConfiguration {
        &self.machine
    }

    pub fn machine_structure(&self) -> &MachineStructure {
        self.machine.structure()
    }

    pub fn parts(&self) -> &std::collections::HashMap<String, Part> {
        self.machine.parts()
    }

    /// Compatible nozzle tip IDs by package ID, kept for existing callers.
    pub fn packages(&self) -> &std::collections::HashMap<String, HashSet<String>> {
        self.machine.packages()
    }

    pub fn package(&self, id: &str) -> Option<&Package> {
        self.machine.package(id)
    }

    pub fn packages_catalog(&self) -> &std::collections::HashMap<String, Package> {
        self.machine.packages_catalog()
    }

    pub fn nozzles(&self) -> &[Nozzle] {
        self.machine.nozzles()
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.machine.part(id)
    }

    pub fn package_tips(&self, id: &str) -> Option<&HashSet<String>> {
        self.machine.package_tips(id)
    }

    pub fn nozzle(&self, id: &str) -> Option<&Nozzle> {
        self.machine.nozzle(id)
    }

    pub fn feeder_ids(&self) -> impl Iterator<Item = (&str, &str)> {
        self.machine.feeder_ids()
    }

    pub fn boards(&self) -> &[BoardReference] {
        &self.boards
    }

    pub fn panels(&self) -> &[PanelReference] {
        &self.panels
    }

    pub fn vision_settings(&self) -> &[VisionSettingsRecord] {
        &self.vision_settings
    }

    /// Look up a vision-settings record with Java's case-insensitive ID match.
    pub fn vision_settings_by_id(&self, id: &str) -> Option<&VisionSettingsRecord> {
        let id = id.to_lowercase();
        self.vision_settings
            .iter()
            .find(|settings| settings.id.to_lowercase() == id)
    }

    pub fn board(&self, path: impl AsRef<Path>) -> Option<&BoardReference> {
        let path = resolve_lookup_path(&self.directory, path.as_ref());
        self.boards.iter().find(|board| board.path == path)
    }

    pub fn panel(&self, path: impl AsRef<Path>) -> Option<&PanelReference> {
        let path = resolve_lookup_path(&self.directory, path.as_ref());
        self.panels.iter().find(|panel| panel.path == path)
    }

    /// Non-fatal problems found while loading referenced board/panel files.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

fn resolve_lookup_path(directory: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        directory.join(path)
    }
}

fn load_boards(directory: &Path, warnings: &mut Vec<String>) -> Result<Vec<BoardReference>> {
    let references = load_reference_list(directory, "boards.xml", "openpnp-boards", "board")?;
    let mut seen = HashSet::new();
    let mut boards = Vec::new();
    for reference in references {
        let path = resolve_lookup_path(directory, Path::new(&reference));
        if !seen.insert(path.clone()) {
            continue;
        }
        if let Some(board) = load_board_model(&path, warnings) {
            boards.push(BoardReference {
                reference,
                path,
                name: board.name.clone(),
                class_name: board.class_name.clone(),
                board,
            });
        }
    }
    Ok(boards)
}

fn load_panels(directory: &Path, warnings: &mut Vec<String>) -> Result<Vec<PanelReference>> {
    let references = load_reference_list(directory, "panels.xml", "openpnp-panels", "panel")?;
    let mut seen = HashSet::new();
    let mut panels = Vec::new();
    for reference in references {
        let path = resolve_lookup_path(directory, Path::new(&reference));
        if !seen.insert(path.clone()) {
            continue;
        }
        if let Some(panel) = load_panel_model(&path, warnings) {
            panels.push(PanelReference {
                reference,
                path,
                name: panel.name.clone(),
                class_name: panel.class_name.clone(),
                panel,
            });
        }
    }
    Ok(panels)
}

fn load_reference_list(
    directory: &Path,
    filename: &str,
    root_name: &str,
    entry_name: &str,
) -> Result<Vec<String>> {
    let path = directory.join(filename);
    if !path.exists() {
        return Ok(Vec::new());
    }
    xml::read(&path, root_name, |root| {
        let mut references = Vec::new();
        for entry in root.children().filter(|node| node.is_element()) {
            ensure!(
                entry.has_tag_name(entry_name),
                "unexpected element <{}> in {filename}",
                entry.tag_name().name()
            );
            let reference = entry
                .text()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .with_context(|| format!("{entry_name} entry requires a file path"))?;
            references.push(reference.to_owned());
        }
        Ok(references)
    })
}

fn load_board_model(path: &Path, warnings: &mut Vec<String>) -> Option<Board> {
    load_model(path, "board", |path| Board::load(path), warnings)
}

fn load_panel_model(path: &Path, warnings: &mut Vec<String>) -> Option<Panel> {
    load_model(path, "panel", |path| Panel::load(path), warnings)
}

fn load_model<T>(
    path: &Path,
    kind: &str,
    load: impl FnOnce(&Path) -> Result<T>,
    warnings: &mut Vec<String>,
) -> Option<T> {
    if !path.exists() {
        warnings.push(format!(
            "Could not load {kind} {}: file is missing",
            path.display()
        ));
        return None;
    }
    match load(path) {
        Ok(model) => Some(model),
        Err(error) => {
            warnings.push(format!(
                "Could not load {kind} {}: file may be corrupt ({error:#})",
                path.display()
            ));
            None
        }
    }
}

fn load_vision_settings(directory: &Path) -> Result<Vec<VisionSettingsRecord>> {
    let path = directory.join("vision-settings.xml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    xml::read(&path, "openpnp-vision-settings", |root| {
        let mut records = Vec::new();
        let mut ids = HashSet::new();
        for entry in root.children().filter(|node| node.is_element()) {
            ensure!(
                entry.has_tag_name("visionSettings") || entry.has_tag_name("vision-settings"),
                "unexpected element <{}> in vision-settings.xml",
                entry.tag_name().name()
            );
            let id = xml::required(entry, "id")?.trim().to_owned();
            ensure!(
                ids.insert(id.to_lowercase()),
                "duplicate vision settings ID {id:?}"
            );
            records.push(VisionSettingsRecord {
                id,
                name: name_attribute(entry),
                enabled: xml::bool_attr(entry, "enabled", false)?,
                class_name: class_name(entry),
            });
        }
        Ok(records)
    })
}

fn name_attribute(node: Element<'_, '_>) -> Option<String> {
    node.attribute("name")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn class_name(node: Element<'_, '_>) -> Option<String> {
    node.attribute("class")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
