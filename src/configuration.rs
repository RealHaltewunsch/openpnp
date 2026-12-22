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
use crate::model::{
    Board, NozzleTip, Panel, ReferenceActuator, ReferenceAxis, ReferenceCamera, ReferenceDriver,
    ReferenceHead, ReferenceNozzle, ReferencePnpJobProcessor, VisionSettings,
};
use crate::xml;

pub mod edit;
pub use edit::{
    FeederLocation, FeederSettings, FeederValues, LocationEdit, PackageValues, PartValues,
    PlacementEdit, PlacementHolderEdit, add_board_reference, add_board_reference_xml, add_feeder,
    add_feeder_xml, add_package, add_package_xml, add_panel_reference, add_panel_reference_xml,
    add_part, add_part_xml, feeder_values_file, feeder_values_xml, remove_board_reference,
    remove_board_reference_xml, remove_feeder, remove_feeder_xml, remove_package,
    remove_package_xml, remove_panel_reference, remove_panel_reference_xml, remove_part,
    remove_part_xml, update_board_file, update_board_xml, update_feeder, update_feeder_xml,
    update_package, update_package_xml, update_panel_file, update_panel_xml, update_part,
    update_part_xml, write_configuration_xml,
};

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

/// Backward-compatible name for the ported [`VisionSettings`] model.
pub type VisionSettingsRecord = VisionSettings;

/// Loaded OpenPnP configuration directory.
#[derive(Debug)]
pub struct Configuration {
    directory: PathBuf,
    machine: MachineConfiguration,
    boards: Vec<BoardReference>,
    panels: Vec<PanelReference>,
    vision_settings: Vec<VisionSettings>,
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

    pub fn reference_nozzles(&self) -> &std::collections::HashMap<String, ReferenceNozzle> {
        self.machine.reference_nozzles()
    }

    pub fn reference_nozzle(&self, id: &str) -> Option<&ReferenceNozzle> {
        self.machine.reference_nozzle(id)
    }

    pub fn reference_cameras(&self) -> &std::collections::HashMap<String, ReferenceCamera> {
        self.machine.reference_cameras()
    }

    pub fn reference_camera(&self, id: &str) -> Option<&ReferenceCamera> {
        self.machine.reference_camera(id)
    }

    pub fn reference_heads(&self) -> &std::collections::HashMap<String, ReferenceHead> {
        self.machine.reference_heads()
    }

    pub fn reference_head(&self, id: &str) -> Option<&ReferenceHead> {
        self.machine.reference_head(id)
    }

    pub fn reference_actuators(&self) -> &std::collections::HashMap<String, ReferenceActuator> {
        self.machine.reference_actuators()
    }

    pub fn reference_actuator(&self, id: &str) -> Option<&ReferenceActuator> {
        self.machine.reference_actuator(id)
    }

    pub fn reference_drivers(&self) -> &std::collections::HashMap<String, ReferenceDriver> {
        self.machine.reference_drivers()
    }

    pub fn reference_driver(&self, id: &str) -> Option<&ReferenceDriver> {
        self.machine.reference_driver(id)
    }

    pub fn reference_axes(&self) -> &std::collections::HashMap<String, ReferenceAxis> {
        self.machine.reference_axes()
    }

    pub fn reference_axis(&self, id: &str) -> Option<&ReferenceAxis> {
        self.machine.reference_axis(id)
    }

    pub fn job_processor(&self) -> Option<&ReferencePnpJobProcessor> {
        self.machine.job_processor()
    }

    pub fn nozzle_tips(&self) -> &std::collections::HashMap<String, NozzleTip> {
        self.machine.nozzle_tips()
    }

    pub fn nozzle_tip(&self, id: &str) -> Option<&NozzleTip> {
        self.machine.nozzle_tip(id)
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

    pub fn vision_settings(&self) -> &[VisionSettings] {
        &self.vision_settings
    }

    /// Look up a vision-settings record with Java's case-insensitive ID match.
    pub fn vision_settings_by_id(&self, id: &str) -> Option<&VisionSettings> {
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

fn load_vision_settings(directory: &Path) -> Result<Vec<VisionSettings>> {
    let path = directory.join("vision-settings.xml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    VisionSettings::load(&path)
}
