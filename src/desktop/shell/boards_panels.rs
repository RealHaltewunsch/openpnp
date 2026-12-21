//! Boards and Panels display panels.

use std::path::{Path, PathBuf};

use openpnp::{
    configuration::{
        BoardReference, LocationEdit, PanelReference, PlacementEdit, PlacementHolderEdit,
        add_board_reference, add_panel_reference, remove_board_reference, remove_panel_reference,
        update_board_file, update_panel_file,
    },
    model::{Board, ErrorHandling},
};

use super::*;
use crate::state::PanelState;

const DIALOG_KEY: &str = "boards_panels_edit_dialog";
const DIALOG_WINDOW_KEY: &str = "boards_panels_edit_window";
const DIALOG_FRAME_KEY: &str = "boards_panels_edit_dialog_frame";
const LENGTH_UNITS: [LengthUnit; 7] = [
    LengthUnit::Meters,
    LengthUnit::Centimeters,
    LengthUnit::Millimeters,
    LengthUnit::Feet,
    LengthUnit::Inches,
    LengthUnit::Mils,
    LengthUnit::Microns,
];

fn dialog_id() -> egui::Id {
    egui::Id::new(DIALOG_KEY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HolderDialogKind {
    Board,
    Panel,
}

impl HolderDialogKind {
    fn noun(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Panel => "panel",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Board => "Board",
            Self::Panel => "Panel",
        }
    }

    fn catalog_file(self) -> &'static str {
        match self {
            Self::Board => "boards.xml",
            Self::Panel => "panels.xml",
        }
    }

    fn panel_key(self) -> &'static str {
        match self {
            Self::Board => "boards",
            Self::Panel => "panels",
        }
    }
}

#[derive(Clone, Debug)]
struct ParsedLocation {
    units: LengthUnit,
    x: f64,
    y: f64,
    z: f64,
    rotation: f64,
}

#[derive(Clone, Debug)]
struct LocationForm {
    units: usize,
    x: String,
    y: String,
    z: String,
    rotation: String,
}

impl LocationForm {
    fn from_location(location: Location) -> Self {
        Self {
            units: unit_index(location.units().unwrap_or(LengthUnit::Millimeters)),
            x: format_edit_number(location.x()),
            y: format_edit_number(location.y()),
            z: format_edit_number(location.z()),
            rotation: format_edit_number(location.rotation()),
        }
    }

    fn parse(&self, label: &str) -> Result<ParsedLocation, String> {
        let units = *LENGTH_UNITS
            .get(self.units)
            .ok_or_else(|| format!("{label}: select valid units."))?;
        Ok(ParsedLocation {
            units,
            x: parse_number(&format!("{label} X"), &self.x)?,
            y: parse_number(&format!("{label} Y"), &self.y)?,
            z: parse_number(&format!("{label} Z"), &self.z)?,
            rotation: parse_number(&format!("{label} rotation"), &self.rotation)?,
        })
    }

    fn changes(&self, original: Location, label: &str) -> Result<Option<LocationEdit>, String> {
        let parsed = self.parse(label)?;
        let original_units = original.units().unwrap_or(LengthUnit::Millimeters);
        let edit = LocationEdit {
            units: (parsed.units != original_units).then_some(parsed.units),
            x: (parsed.x != original.x()).then_some(parsed.x),
            y: (parsed.y != original.y()).then_some(parsed.y),
            z: (parsed.z != original.z()).then_some(parsed.z),
            rotation: (parsed.rotation != original.rotation()).then_some(parsed.rotation),
        };
        if edit.units.is_none()
            && edit.x.is_none()
            && edit.y.is_none()
            && edit.z.is_none()
            && edit.rotation.is_none()
        {
            Ok(None)
        } else {
            Ok(Some(edit))
        }
    }

    fn show_fields(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        ui.push_id(("location_form", id_salt), |ui| {
            egui::Grid::new("grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Units");
                    let selected = LENGTH_UNITS
                        .get(self.units)
                        .copied()
                        .unwrap_or(LengthUnit::Millimeters);
                    egui::ComboBox::from_id_salt("units")
                        .selected_text(unit_label(selected))
                        .show_ui(ui, |ui| {
                            for (index, unit) in LENGTH_UNITS.iter().enumerate() {
                                ui.selectable_value(&mut self.units, index, unit_label(*unit));
                            }
                        });
                    ui.end_row();
                    number_row(ui, "X", &mut self.x);
                    number_row(ui, "Y", &mut self.y);
                    number_row(ui, "Z", &mut self.z);
                    number_row(ui, "Rotation", &mut self.rotation);
                });
        });
    }
}

fn number_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(120.0));
    ui.end_row();
}

fn unit_index(unit: LengthUnit) -> usize {
    LENGTH_UNITS
        .iter()
        .position(|candidate| *candidate == unit)
        .unwrap_or(2)
}

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Meters => "Meters (m)",
        LengthUnit::Centimeters => "Centimeters (cm)",
        LengthUnit::Millimeters => "Millimeters (mm)",
        LengthUnit::Feet => "Feet (ft)",
        LengthUnit::Inches => "Inches (in)",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns (µm)",
    }
}

fn format_edit_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn parse_number(label: &str, text: &str) -> Result<f64, String> {
    let value = text
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{label} must be a number."))?;
    if !value.is_finite() {
        return Err(format!("{label} must be a finite number."));
    }
    Ok(value)
}

fn reject_control_characters(label: &str, text: &str) -> Result<(), String> {
    if text.chars().any(char::is_control) {
        Err(format!("{label} must not contain control characters."))
    } else {
        Ok(())
    }
}

fn trimmed_option(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[derive(Clone, Debug)]
struct HolderDialogState {
    kind: HolderDialogKind,
    reference: String,
    path: PathBuf,
    original_name: Option<String>,
    name: String,
    original_dimensions: Location,
    dimensions: LocationForm,
    error: Option<String>,
}

impl HolderDialogState {
    fn new(
        kind: HolderDialogKind,
        reference: String,
        path: PathBuf,
        name: Option<String>,
        dimensions: Location,
    ) -> Self {
        Self {
            kind,
            reference,
            path,
            original_name: name.clone(),
            name: name.unwrap_or_default(),
            original_dimensions: dimensions,
            dimensions: LocationForm::from_location(dimensions),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
struct PlacementDialogState {
    kind: HolderDialogKind,
    reference: String,
    path: PathBuf,
    original: Placement,
    enabled: bool,
    part_id: String,
    rank: String,
    comments: String,
    error_handling: ErrorHandling,
    location: LocationForm,
    error: Option<String>,
}

impl PlacementDialogState {
    fn new(
        kind: HolderDialogKind,
        reference: String,
        path: PathBuf,
        placement: &Placement,
    ) -> Self {
        Self {
            kind,
            reference,
            path,
            original: placement.clone(),
            enabled: placement.enabled,
            part_id: placement.part_id.clone().unwrap_or_default(),
            rank: placement.rank.to_string(),
            comments: placement.comments.clone().unwrap_or_default(),
            error_handling: placement.error_handling,
            location: LocationForm::from_location(placement.location),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
struct AddReferenceDialogState {
    kind: HolderDialogKind,
    reference: String,
    error: Option<String>,
}

impl AddReferenceDialogState {
    fn new(kind: HolderDialogKind) -> Self {
        Self {
            kind,
            reference: String::new(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
struct RemoveReferenceDialogState {
    kind: HolderDialogKind,
    reference: String,
    error: Option<String>,
}

impl RemoveReferenceDialogState {
    fn new(kind: HolderDialogKind, reference: String) -> Self {
        Self {
            kind,
            reference,
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
enum ActiveDialog {
    Holder(HolderDialogState),
    Placement(PlacementDialogState),
    AddReference(AddReferenceDialogState),
    RemoveReference(RemoveReferenceDialogState),
}

impl ActiveDialog {
    fn title(&self) -> String {
        match self {
            Self::Holder(state) => format!("Edit {}", state.kind.noun()),
            Self::Placement(state) => format!(
                "Edit {} {}",
                state.kind.noun(),
                if state.original.is_fiducial() {
                    "fiducial"
                } else {
                    "placement"
                }
            ),
            Self::AddReference(state) => format!("Add {} reference", state.kind.noun()),
            Self::RemoveReference(state) => format!("Remove {} reference", state.kind.noun()),
        }
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Holder(state) => state.error.as_deref(),
            Self::Placement(state) => state.error.as_deref(),
            Self::AddReference(state) => state.error.as_deref(),
            Self::RemoveReference(state) => state.error.as_deref(),
        }
    }

    fn set_error(&mut self, error: String) {
        match self {
            Self::Holder(state) => state.error = Some(error),
            Self::Placement(state) => state.error = Some(error),
            Self::AddReference(state) => state.error = Some(error),
            Self::RemoveReference(state) => state.error = Some(error),
        }
    }
}

fn set_dialog(ui: &egui::Ui, dialog: ActiveDialog) {
    ui.data_mut(|data| data.insert_temp(dialog_id(), dialog));
}

fn parse_holder_dialog(state: &HolderDialogState) -> Result<Option<PlacementHolderEdit>, String> {
    reject_control_characters("Name", &state.name)?;
    let new_name = trimmed_option(&state.name);
    let name = (new_name != state.original_name).then_some(new_name);
    let dimensions = state
        .dimensions
        .changes(state.original_dimensions, "Dimensions")?;
    if name.is_none() && dimensions.is_none() {
        return Ok(None);
    }
    Ok(Some(PlacementHolderEdit {
        name,
        dimensions,
        placements: Vec::new(),
    }))
}

fn parse_placement_dialog(state: &PlacementDialogState) -> Result<Option<PlacementEdit>, String> {
    reject_control_characters("Part ID", &state.part_id)?;
    reject_control_characters("Comments", &state.comments)?;
    let rank: i32 = state
        .rank
        .trim()
        .parse()
        .map_err(|_| "Rank must be a whole number.".to_owned())?;
    let new_part = trimmed_option(&state.part_id);
    let new_comments = if state.comments.trim().is_empty() {
        None
    } else {
        Some(state.comments.clone())
    };
    let location = state
        .location
        .changes(state.original.location, "Location")?;
    let enabled = (state.enabled != state.original.enabled).then_some(state.enabled);
    let part_id = (new_part != state.original.part_id).then_some(new_part);
    let rank = (rank != state.original.rank).then_some(rank);
    let comments = (new_comments != state.original.comments).then_some(new_comments);
    let error_handling =
        (state.error_handling != state.original.error_handling).then_some(state.error_handling);
    if enabled.is_none()
        && part_id.is_none()
        && rank.is_none()
        && comments.is_none()
        && error_handling.is_none()
        && location.is_none()
    {
        return Ok(None);
    }
    Ok(Some(PlacementEdit {
        id: state.original.id.clone(),
        side: state.original.side,
        enabled,
        part_id,
        rank,
        comments,
        error_handling,
        location,
    }))
}

fn catalog_reference_for_path(directory: Option<&Path>, path: &Path) -> String {
    if let Some(directory) = directory {
        if let Ok(relative) = path.strip_prefix(directory) {
            let normalized = relative.to_string_lossy().replace('\\', "/");
            if !normalized.is_empty() {
                return normalized;
            }
        }
    }
    path.display().to_string()
}

fn validate_reference(reference: &str) -> Result<(), String> {
    if reference.is_empty() {
        return Err("Enter a file path or choose Browse….".to_owned());
    }
    reject_control_characters("Reference path", reference)
}

fn resolve_reference_path(directory: &Path, reference: &str) -> PathBuf {
    let path = Path::new(reference);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        directory.join(path)
    }
}

impl Desktop {
    pub(super) fn show_boards_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Boards");
            ui.add_space(8.0);
            let query = search_field(ui, &mut self.ui.panels, "boards", "Filter boards…");
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                return;
            };
            let total = configuration.boards().len();
            ui.label(format!("{total} board reference(s) in boards.xml"));
            ui.horizontal(|ui| {
                if ui.button("Add board…").clicked() {
                    set_dialog(
                        ui,
                        ActiveDialog::AddReference(AddReferenceDialogState::new(
                            HolderDialogKind::Board,
                        )),
                    );
                }
            });
            if total == 0 {
                ui.label(RichText::new("No boards are listed in boards.xml.").color(MUTED));
                ui.label(
                    RichText::new("Use Add board… to add an existing board file to the catalog.")
                        .small()
                        .color(MUTED),
                );
            } else {
                let rows: Vec<&BoardReference> = configuration
                    .boards()
                    .iter()
                    .filter(|reference| board_matches(reference, &query))
                    .collect();
                if !query.is_empty() {
                    ui.small(format!("{} of {total} board(s) match", rows.len()));
                }
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    let mut selected = self.ui.panels.selected("boards").map(str::to_owned);
                    if !selected
                        .as_deref()
                        .is_some_and(|key| rows.iter().any(|reference| board_key(reference) == key))
                    {
                        selected = rows.first().map(|reference| board_key(reference));
                    }
                    let columns = [
                        TableColumn::remainder("Board"),
                        TableColumn::initial("Size", 76.0),
                        TableColumn::initial("Plc", 38.0),
                        TableColumn::initial("Fid", 36.0),
                    ];
                    if let Some(clicked) = text_table(
                        ui,
                        "boards_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |reference: &&BoardReference| board_key(reference),
                        |reference: &&BoardReference| board_cells(reference),
                        table_max_height(ui),
                    ) {
                        self.ui.panels.select("boards", clicked.clone());
                        selected = Some(clicked);
                    }
                    let selected_reference = rows.iter().copied().find(|reference| {
                        selected
                            .as_deref()
                            .is_some_and(|key| board_key(reference) == key)
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    let panels = &mut self.ui.panels;
                    detail_area(ui, "boards", |ui| {
                        if let Some(reference) = selected_reference {
                            show_board_details(ui, configuration, panels, reference);
                        } else {
                            ui.label(
                                RichText::new("Select a board reference to see details.")
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Existing board details, placements and fiducials can be edited. Adding or removing placements or fiducials and editing solder paste pads are not supported by the Rust edit helpers yet.",
                            )
                            .color(MUTED),
                        );
                    });
                }
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        self.show_boards_panels_dialog(ui.ctx());
    }

    pub(super) fn show_panels_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Panels");
            ui.add_space(8.0);
            let query = search_field(ui, &mut self.ui.panels, "panels", "Filter panels…");
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                return;
            };
            let total = configuration.panels().len();
            ui.label(format!("{total} panel reference(s) in panels.xml"));
            ui.horizontal(|ui| {
                if ui.button("Add panel…").clicked() {
                    set_dialog(
                        ui,
                        ActiveDialog::AddReference(AddReferenceDialogState::new(
                            HolderDialogKind::Panel,
                        )),
                    );
                }
            });
            if total == 0 {
                ui.label(RichText::new("No panels are listed in panels.xml.").color(MUTED));
                ui.label(
                    RichText::new("Use Add panel… to add an existing panel file to the catalog.")
                        .small()
                        .color(MUTED),
                );
            } else {
                let rows: Vec<&PanelReference> = configuration
                    .panels()
                    .iter()
                    .filter(|reference| panel_matches(reference, &query))
                    .collect();
                if !query.is_empty() {
                    ui.small(format!("{} of {total} panel(s) match", rows.len()));
                }
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    let mut selected = self.ui.panels.selected("panels").map(str::to_owned);
                    if !selected
                        .as_deref()
                        .is_some_and(|key| rows.iter().any(|reference| panel_key(reference) == key))
                    {
                        selected = rows.first().map(|reference| panel_key(reference));
                    }
                    let columns = [
                        TableColumn::remainder("Panel"),
                        TableColumn::initial("Size", 76.0),
                        TableColumn::initial("Plc", 38.0),
                        TableColumn::initial("Fid", 36.0),
                    ];
                    if let Some(clicked) = text_table(
                        ui,
                        "panels_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |reference: &&PanelReference| panel_key(reference),
                        |reference: &&PanelReference| panel_cells(reference),
                        table_max_height(ui),
                    ) {
                        self.ui.panels.select("panels", clicked.clone());
                        selected = Some(clicked);
                    }
                    let selected_reference = rows.iter().copied().find(|reference| {
                        selected
                            .as_deref()
                            .is_some_and(|key| panel_key(reference) == key)
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    let panels = &mut self.ui.panels;
                    detail_area(ui, "panels", |ui| {
                        if let Some(reference) = selected_reference {
                            show_panel_details(ui, configuration, panels, reference);
                        } else {
                            ui.label(
                                RichText::new("Select a panel reference to see details.")
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Existing panel details, placements and fiducials can be edited. Adding or removing placements or fiducials, editing panel children, pseudo-placement IDs or legacy fields, and editing solder paste pads are not supported by the Rust edit helpers yet.",
                            )
                            .color(MUTED),
                        );
                    });
                }
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        self.show_boards_panels_dialog(ui.ctx());
    }
}

fn board_key(reference: &BoardReference) -> String {
    reference.reference.clone()
}

fn panel_key(reference: &PanelReference) -> String {
    reference.reference.clone()
}

fn reference_title(name: Option<&str>, reference: &str) -> String {
    let file_name = reference.rsplit(['/', '\\']).next().unwrap_or(reference);
    match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) if name != file_name => format!("{name} ({file_name})"),
        Some(name) => name.to_owned(),
        None => file_name.to_owned(),
    }
}

fn placement_counts(placements: &[Placement]) -> (usize, usize) {
    let fiducials = placements
        .iter()
        .filter(|placement| placement.is_fiducial())
        .count();
    (placements.len().saturating_sub(fiducials), fiducials)
}

fn board_cells(reference: &BoardReference) -> Vec<String> {
    let (placements, fiducials) = placement_counts(&reference.board.placements);
    vec![
        reference_title(reference.name.as_deref(), &reference.reference),
        format_dimensions(reference.board.dimensions),
        placements.to_string(),
        fiducials.to_string(),
    ]
}

fn panel_cells(reference: &PanelReference) -> Vec<String> {
    let (placements, fiducials) = placement_counts(&reference.panel.placements);
    vec![
        reference_title(reference.name.as_deref(), &reference.reference),
        format_dimensions(reference.panel.dimensions),
        placements.to_string(),
        fiducials.to_string(),
    ]
}

fn board_matches(reference: &BoardReference, query: &str) -> bool {
    let title = reference_title(reference.name.as_deref(), &reference.reference);
    let path = reference.path.display().to_string();
    matches_filter(
        query,
        &[
            &title,
            reference.reference.as_str(),
            path.as_str(),
            reference.name.as_deref().unwrap_or(""),
            reference.class_name.as_deref().unwrap_or(""),
            reference.board.name.as_deref().unwrap_or(""),
        ],
    )
}

fn panel_matches(reference: &PanelReference, query: &str) -> bool {
    let title = reference_title(reference.name.as_deref(), &reference.reference);
    let path = reference.path.display().to_string();
    matches_filter(
        query,
        &[
            &title,
            reference.reference.as_str(),
            path.as_str(),
            reference.name.as_deref().unwrap_or(""),
            reference.class_name.as_deref().unwrap_or(""),
            reference.panel.name.as_deref().unwrap_or(""),
        ],
    )
}

fn show_board_details(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    reference: &BoardReference,
) {
    let board = &reference.board;
    let (placements, fiducials) = placement_counts(&board.placements);
    ui.label(
        RichText::new(format!(
            "Board: {}",
            reference_title(reference.name.as_deref(), &reference.reference)
        ))
        .strong(),
    );
    ui.horizontal_wrapped(|ui| {
        if ui.button("Edit board…").clicked() {
            set_dialog(
                ui,
                ActiveDialog::Holder(HolderDialogState::new(
                    HolderDialogKind::Board,
                    reference.reference.clone(),
                    reference.path.clone(),
                    board.name.clone(),
                    board.dimensions,
                )),
            );
        }
        if ui.button("Remove from catalog…").clicked() {
            set_dialog(
                ui,
                ActiveDialog::RemoveReference(RemoveReferenceDialogState::new(
                    HolderDialogKind::Board,
                    reference.reference.clone(),
                )),
            );
        }
    });
    ui.add_space(4.0);
    let fields = vec![
        (
            "Catalog name",
            reference.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Board name",
            board.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Reference", reference.reference.clone()),
        ("Path", reference.path.display().to_string()),
        (
            "Catalog class",
            reference
                .class_name
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Board class",
            board.class_name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Version",
            board
                .version
                .map(|version| version.to_string())
                .unwrap_or_else(|| "-".to_owned()),
        ),
        ("Dimensions", format_dimensions(board.dimensions)),
        ("Placements", placements.to_string()),
        ("Fiducials", fiducials.to_string()),
        (
            "Solder paste pads",
            board.solder_paste_pads.len().to_string(),
        ),
    ];
    detail_form(ui, ("board_details", &reference.reference), &fields);

    ui.add_space(8.0);
    show_placements_section(
        ui,
        configuration,
        panels,
        "board_placements",
        &board.placements,
        PlacementEditTarget {
            kind: HolderDialogKind::Board,
            reference: &reference.reference,
            path: &reference.path,
        },
    );
}

fn show_panel_details(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    reference: &PanelReference,
) {
    let panel = &reference.panel;
    let (placements, fiducials) = placement_counts(&panel.placements);
    ui.label(
        RichText::new(format!(
            "Panel: {}",
            reference_title(reference.name.as_deref(), &reference.reference)
        ))
        .strong(),
    );
    ui.horizontal_wrapped(|ui| {
        if ui.button("Edit panel…").clicked() {
            set_dialog(
                ui,
                ActiveDialog::Holder(HolderDialogState::new(
                    HolderDialogKind::Panel,
                    reference.reference.clone(),
                    reference.path.clone(),
                    panel.name.clone(),
                    panel.dimensions,
                )),
            );
        }
        if ui.button("Remove from catalog…").clicked() {
            set_dialog(
                ui,
                ActiveDialog::RemoveReference(RemoveReferenceDialogState::new(
                    HolderDialogKind::Panel,
                    reference.reference.clone(),
                )),
            );
        }
    });
    ui.add_space(4.0);
    let pseudo_ids = if panel.pseudo_placement_ids.is_empty() {
        "-".to_owned()
    } else {
        panel.pseudo_placement_ids.join(", ")
    };
    let mut fields = vec![
        (
            "Catalog name",
            reference.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Panel name",
            panel.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Reference", reference.reference.clone()),
        ("Path", reference.path.display().to_string()),
        (
            "Catalog class",
            reference
                .class_name
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Panel class",
            panel.class_name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Version",
            panel
                .version
                .map(|version| version.to_string())
                .unwrap_or_else(|| "-".to_owned()),
        ),
        ("Dimensions", format_dimensions(panel.dimensions)),
        ("Placements", placements.to_string()),
        ("Fiducials", fiducials.to_string()),
        ("Child locations", panel.children.len().to_string()),
        ("Pseudo-placement IDs", pseudo_ids),
    ];
    if let Some(legacy) = legacy_panel_summary(panel) {
        fields.push(("Legacy data", legacy));
    }
    detail_form(ui, ("panel_details", &reference.reference), &fields);

    ui.add_space(8.0);
    show_panel_children_section(ui, panels, panel);

    ui.add_space(8.0);
    show_catalog_references(ui, configuration, panel);

    ui.add_space(8.0);
    show_placements_section(
        ui,
        configuration,
        panels,
        "panel_placements",
        &panel.placements,
        PlacementEditTarget {
            kind: HolderDialogKind::Panel,
            reference: &reference.reference,
            path: &reference.path,
        },
    );
}

fn show_panel_children_section(ui: &mut egui::Ui, panels: &mut PanelState, panel: &Panel) {
    ui.label(RichText::new("Child locations").strong());
    if panel.children.is_empty() {
        ui.label(RichText::new("No child board or panel locations.").color(MUTED));
        return;
    }
    let query = search_field(ui, panels, "panel_children", "Filter child locations…");
    let rows: Vec<_> = panel
        .children
        .iter()
        .filter(|child| child_matches(child, &query))
        .collect();
    if !query.is_empty() {
        ui.small(format!(
            "{} of {} child location(s) match",
            rows.len(),
            panel.children.len()
        ));
    }
    if rows.is_empty() {
        no_matches_note(ui);
        return;
    }
    let mut selected = panels.selected("panel_children").map(str::to_owned);
    if !selected
        .as_deref()
        .is_some_and(|key| rows.iter().any(|child| child_key(child) == key))
    {
        selected = rows.first().map(|child| child_key(child));
    }
    let columns = [
        TableColumn::remainder("ID"),
        TableColumn::initial("Kind", 46.0),
        TableColumn::initial("File", 68.0),
        TableColumn::initial("On", 36.0),
    ];
    if let Some(clicked) = text_table(
        ui,
        "panel_children",
        &columns,
        &rows,
        selected.as_deref(),
        |child: &&openpnp::model::HolderLocation| child_key(child),
        |child: &&openpnp::model::HolderLocation| {
            vec![
                child.id.clone(),
                holder_kind_label(child.kind).to_owned(),
                child.file_name.clone(),
                if child.locally_enabled { "yes" } else { "no" }.to_owned(),
            ]
        },
        table_max_height(ui).min(170.0),
    ) {
        panels.select("panel_children", clicked.clone());
        selected = Some(clicked);
    }
    if let Some(child) = rows.iter().copied().find(|child| {
        selected
            .as_deref()
            .is_some_and(|key| child_key(child) == key)
    }) {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Child location: {}", child.id)).strong());
        let fields = vec![
            ("ID", child.id.clone()),
            ("Kind", holder_kind_label(child.kind).to_owned()),
            ("File", child.file_name.clone()),
            (
                "Panel ID",
                child.panel_id.clone().unwrap_or_else(|| "-".to_owned()),
            ),
            ("Side", side_label(child.side).to_owned()),
            (
                "Enabled",
                if child.locally_enabled { "yes" } else { "no" }.to_owned(),
            ),
            (
                "Check fiducials",
                if child.check_fiducials { "yes" } else { "no" }.to_owned(),
            ),
            ("Location", format_model_location(child.location)),
            ("Saved location", format_saved_location(child.location)),
        ];
        detail_form(ui, ("panel_child", &child.id), &fields);
    }
}

fn show_catalog_references(ui: &mut egui::Ui, configuration: &Configuration, panel: &Panel) {
    let mut child_references = Vec::new();
    for child in &panel.children {
        if let Some(board) = configuration.board(&child.file_name) {
            child_references.push((child.id.clone(), format!("Board: {}", board.reference)));
        }
    }
    if child_references.is_empty() {
        return;
    }
    ui.label(RichText::new("Catalog references").strong());
    for (child_id, text) in child_references {
        let line = format!("{child_id}: {text}");
        ui.add(egui::Label::new(wrap_value(&line)).wrap_mode(egui::TextWrapMode::Wrap))
            .on_hover_text(line);
    }
}

struct PlacementEditTarget<'a> {
    kind: HolderDialogKind,
    reference: &'a str,
    path: &'a Path,
}

fn show_placements_section(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    key: &'static str,
    placements: &[Placement],
    target: PlacementEditTarget<'_>,
) {
    ui.label(RichText::new("Placements and fiducials").strong());
    if placements.is_empty() {
        ui.label(RichText::new("No placements or fiducials.").color(MUTED));
        return;
    }
    let query = search_field(ui, panels, key, "Filter placements…");
    let rows: Vec<&Placement> = placements
        .iter()
        .filter(|placement| placement_matches(placement, &query))
        .collect();
    if !query.is_empty() {
        ui.small(format!(
            "{} of {} placement(s)/fiducial(s) match",
            rows.len(),
            placements.len()
        ));
    }
    if rows.is_empty() {
        no_matches_note(ui);
        return;
    }
    let mut selected = panels.selected(key).map(str::to_owned);
    if !selected.as_deref().is_some_and(|selected| {
        rows.iter()
            .any(|placement| placement_key(placement) == selected)
    }) {
        selected = rows.first().map(|placement| placement_key(placement));
    }
    let columns = [
        TableColumn::remainder("ID"),
        TableColumn::initial("Part", 56.0),
        TableColumn::initial("Side", 42.0),
        TableColumn::initial("Type", 54.0),
    ];
    if let Some(clicked) = text_table(
        ui,
        key,
        &columns,
        &rows,
        selected.as_deref(),
        |placement: &&Placement| placement_key(placement),
        |placement: &&Placement| placement_cells(placement),
        table_max_height(ui).min(170.0),
    ) {
        panels.select(key, clicked.clone());
        selected = Some(clicked);
    }
    if let Some(placement) = rows.iter().copied().find(|placement| {
        selected
            .as_deref()
            .is_some_and(|selected| placement_key(placement) == selected)
    }) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Placement: {} ({})",
                placement.id,
                side_label(placement.side)
            ))
            .strong(),
        );
        let fields = placement_fields(placement);
        detail_form(ui, (key, placement_key(placement)), &fields);
        for warning in placement_warnings(configuration, placement) {
            validation_warning(ui, &warning);
        }
        if ui
            .button(if placement.is_fiducial() {
                "Edit fiducial…"
            } else {
                "Edit placement…"
            })
            .clicked()
        {
            set_dialog(
                ui,
                ActiveDialog::Placement(PlacementDialogState::new(
                    target.kind,
                    target.reference.to_owned(),
                    target.path.to_path_buf(),
                    placement,
                )),
            );
        }
    }
}

fn placement_key(placement: &Placement) -> String {
    format!("{}|{}", placement.id, side_label(placement.side))
}

fn child_key(child: &openpnp::model::HolderLocation) -> String {
    child.id.clone()
}

fn placement_type_label(placement: &Placement) -> &'static str {
    if placement.is_fiducial() {
        "Fiducial"
    } else {
        "Placement"
    }
}

fn error_handling_label(handling: ErrorHandling) -> &'static str {
    match handling {
        ErrorHandling::Default => "Default",
        ErrorHandling::Alert => "Alert",
        ErrorHandling::Defer => "Defer",
    }
}

fn format_saved_location(location: Location) -> String {
    format!(
        "x {:.3} y {:.3} z {:.3} rotation {:.2} ({})",
        location.x(),
        location.y(),
        location.z(),
        location.rotation(),
        location.units().map(LengthUnit::short_name).unwrap_or("?")
    )
}

fn placement_cells(placement: &Placement) -> Vec<String> {
    vec![
        placement.id.clone(),
        or_dash(placement.part_id.as_deref()).to_owned(),
        side_label(placement.side).to_owned(),
        placement_type_label(placement).to_owned(),
    ]
}

fn placement_fields(placement: &Placement) -> Vec<(&'static str, String)> {
    vec![
        ("ID", placement.id.clone()),
        (
            "Part",
            placement.part_id.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Side", side_label(placement.side).to_owned()),
        ("Type", placement_type_label(placement).to_owned()),
        (
            "Enabled",
            if placement.enabled { "yes" } else { "no" }.to_owned(),
        ),
        ("Location", format_model_location(placement.location)),
        ("Saved location", format_saved_location(placement.location)),
        (
            "Comments",
            placement.comments.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Rank", placement.rank.to_string()),
        (
            "Error handling",
            error_handling_label(placement.error_handling).to_owned(),
        ),
    ]
}

fn placement_matches(placement: &Placement, query: &str) -> bool {
    let location = format_model_location(placement.location);
    matches_filter(
        query,
        &[
            placement.id.as_str(),
            placement.part_id.as_deref().unwrap_or(""),
            placement_type_label(placement),
            side_label(placement.side),
            placement.comments.as_deref().unwrap_or(""),
            error_handling_label(placement.error_handling),
            location.as_str(),
        ],
    )
}

fn child_matches(child: &openpnp::model::HolderLocation, query: &str) -> bool {
    let location = format_model_location(child.location);
    matches_filter(
        query,
        &[
            child.id.as_str(),
            holder_kind_label(child.kind),
            child.file_name.as_str(),
            side_label(child.side),
            child.panel_id.as_deref().unwrap_or(""),
            location.as_str(),
        ],
    )
}

fn placement_warnings(configuration: &Configuration, placement: &Placement) -> Vec<String> {
    let mut warnings = Vec::new();
    let part_id = placement
        .part_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    match part_id {
        Some(part_id) if configuration.part(part_id).is_none() => {
            warnings.push(format!("Part {part_id:?} is not defined in parts.xml."));
        }
        None if placement.enabled && !placement.is_fiducial() => {
            warnings.push("Enabled placement has no part assigned.".to_owned());
        }
        _ => {}
    }
    warnings
}

impl Desktop {
    fn show_boards_panels_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = ctx.data(|data| data.get_temp::<ActiveDialog>(dialog_id())) else {
            return;
        };
        let frame_key = egui::Id::new(DIALOG_FRAME_KEY);
        let pass = ctx.cumulative_pass_nr();
        if ctx.data(|data| data.get_temp::<u64>(frame_key)) == Some(pass) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_key, pass));
        let title = dialog.title();
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        let mut pick_file = false;
        egui::Window::new(title)
            .id(egui::Id::new(DIALOG_WINDOW_KEY))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(420.0);
                match &mut dialog {
                    ActiveDialog::Holder(state) => {
                        ui.label(
                            RichText::new(format!(
                                "{} reference: {}",
                                state.kind.title(),
                                state.reference
                            ))
                            .strong(),
                        );
                        ui.small(wrap_value(&state.path.display().to_string()));
                        ui.add_space(6.0);
                        egui::Grid::new("holder_details_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Name");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.name)
                                        .desired_width(300.0)
                                        .hint_text("Optional name"),
                                );
                                ui.end_row();
                            });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Dimensions").strong());
                        state.dimensions.show_fields(ui, "holder_dimensions");
                    }
                    ActiveDialog::Placement(state) => {
                        ui.label(
                            RichText::new(format!(
                                "{} {}: {} ({})",
                                state.kind.title(),
                                if state.original.is_fiducial() {
                                    "fiducial"
                                } else {
                                    "placement"
                                },
                                state.original.id,
                                side_label(state.original.side)
                            ))
                            .strong(),
                        );
                        ui.small(wrap_value(&state.path.display().to_string()));
                        ui.add_space(6.0);
                        ui.checkbox(&mut state.enabled, "Enabled");
                        ui.add_space(4.0);
                        egui::Grid::new("placement_details_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Part ID");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.part_id)
                                        .desired_width(300.0)
                                        .hint_text("Empty for no part"),
                                );
                                ui.end_row();
                                ui.label("Rank");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.rank)
                                        .desired_width(120.0),
                                );
                                ui.end_row();
                                ui.label("Comments");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.comments)
                                        .desired_width(300.0),
                                );
                                ui.end_row();
                                ui.label("Error handling");
                                egui::ComboBox::from_id_salt("placement_error_handling")
                                    .selected_text(error_handling_label(state.error_handling))
                                    .show_ui(ui, |ui| {
                                        for handling in [
                                            ErrorHandling::Default,
                                            ErrorHandling::Alert,
                                            ErrorHandling::Defer,
                                        ] {
                                            ui.selectable_value(
                                                &mut state.error_handling,
                                                handling,
                                                error_handling_label(handling),
                                            );
                                        }
                                    });
                                ui.end_row();
                            });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Location").strong());
                        state.location.show_fields(ui, "placement_location");
                    }
                    ActiveDialog::AddReference(state) => {
                        ui.label(format!("Add a reference to {}.", state.kind.catalog_file()));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("File");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.reference)
                                    .desired_width(270.0)
                                    .hint_text("Relative or absolute path"),
                            );
                            if ui.button("Browse…").clicked() {
                                pick_file = true;
                            }
                        });
                        ui.small("Relative paths are resolved against the configuration folder.");
                    }
                    ActiveDialog::RemoveReference(state) => {
                        ui.label(format!(
                            "Remove this {} reference from {}?",
                            state.kind.noun(),
                            state.kind.catalog_file()
                        ));
                        ui.add_space(4.0);
                        ui.label(RichText::new(wrap_value(&state.reference)).strong());
                        ui.small("The referenced file is not deleted.");
                    }
                }
                if let Some(error) = dialog.error() {
                    ui.add_space(6.0);
                    ui.colored_label(AMBER, wrap_value(error));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let submit_label = match &dialog {
                        ActiveDialog::AddReference(_) => "Add reference",
                        ActiveDialog::RemoveReference(_) => "Remove reference",
                        _ => "Save",
                    };
                    if ui.button(submit_label).clicked() {
                        submit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || !open {
            ctx.data_mut(|data| data.remove::<ActiveDialog>(dialog_id()));
            return;
        }
        if pick_file {
            if let ActiveDialog::AddReference(state) = &mut dialog {
                let mut picker =
                    rfd::FileDialog::new().set_title(format!("Select {} file", state.kind.noun()));
                picker = match state.kind {
                    HolderDialogKind::Board => picker.add_filter("OpenPnP board XML", &["xml"]),
                    HolderDialogKind::Panel => picker.add_filter("OpenPnP panel XML", &["xml"]),
                };
                if let Some(directory) = &self.config_directory {
                    picker = picker.set_directory(directory);
                }
                if let Some(path) = picker.pick_file() {
                    state.reference =
                        catalog_reference_for_path(self.config_directory.as_deref(), &path);
                    state.error = None;
                }
            }
            ctx.data_mut(|data| data.insert_temp(dialog_id(), dialog));
            ctx.request_repaint();
            return;
        }
        if submit {
            match self.apply_boards_panels_dialog(&mut dialog) {
                Ok(selection) => {
                    ctx.data_mut(|data| data.remove::<ActiveDialog>(dialog_id()));
                    if let Some((key, value)) = selection {
                        self.ui.panels.select(key, value);
                    }
                }
                Err(error) => {
                    dialog.set_error(error);
                    ctx.data_mut(|data| data.insert_temp(dialog_id(), dialog));
                }
            }
        } else {
            ctx.data_mut(|data| data.insert_temp(dialog_id(), dialog));
        }
    }

    fn apply_boards_panels_dialog(
        &mut self,
        dialog: &mut ActiveDialog,
    ) -> Result<Option<(&'static str, String)>, String> {
        let directory = self
            .config_directory
            .clone()
            .ok_or_else(|| "No configuration folder is loaded.".to_owned())?;
        match dialog {
            ActiveDialog::Holder(state) => {
                let Some(edit) = parse_holder_dialog(state)? else {
                    return Ok(None);
                };
                let result = match state.kind {
                    HolderDialogKind::Board => update_board_file(&state.path, &state.path, &edit),
                    HolderDialogKind::Panel => update_panel_file(&state.path, &state.path, &edit),
                };
                result.map_err(|error| format!("Saving {}:\n{error:#}", state.path.display()))?;
                Ok(self.reload_after_config_edit(
                    &directory,
                    Some((state.kind.panel_key(), state.reference.clone())),
                ))
            }
            ActiveDialog::Placement(state) => {
                let Some(edit) = parse_placement_dialog(state)? else {
                    return Ok(None);
                };
                let holder_edit = PlacementHolderEdit {
                    placements: vec![edit],
                    ..PlacementHolderEdit::default()
                };
                let result = match state.kind {
                    HolderDialogKind::Board => {
                        update_board_file(&state.path, &state.path, &holder_edit)
                    }
                    HolderDialogKind::Panel => {
                        update_panel_file(&state.path, &state.path, &holder_edit)
                    }
                };
                result.map_err(|error| format!("Saving {}:\n{error:#}", state.path.display()))?;
                Ok(self.reload_after_config_edit(
                    &directory,
                    Some((state.kind.panel_key(), state.reference.clone())),
                ))
            }
            ActiveDialog::AddReference(state) => {
                let reference = state.reference.trim().to_owned();
                validate_reference(&reference)?;
                let resolved = resolve_reference_path(&directory, &reference);
                let parsed = match state.kind {
                    HolderDialogKind::Board => Board::load(&resolved).map(|_| ()),
                    HolderDialogKind::Panel => Panel::load(&resolved).map(|_| ()),
                };
                parsed.map_err(|error| {
                    format!(
                        "Cannot add {} reference {:?}:\n{error:#}",
                        state.kind.noun(),
                        reference
                    )
                })?;
                let catalog = directory.join(state.kind.catalog_file());
                let result = match state.kind {
                    HolderDialogKind::Board => add_board_reference(catalog, &reference),
                    HolderDialogKind::Panel => add_panel_reference(catalog, &reference),
                };
                result.map_err(|error| {
                    format!("Updating {}:\n{error:#}", state.kind.catalog_file())
                })?;
                Ok(self.reload_after_config_edit(
                    &directory,
                    Some((state.kind.panel_key(), reference)),
                ))
            }
            ActiveDialog::RemoveReference(state) => {
                let reference = state.reference.trim().to_owned();
                if reference.is_empty() {
                    return Err("No reference is selected.".to_owned());
                }
                let catalog = directory.join(state.kind.catalog_file());
                let result = match state.kind {
                    HolderDialogKind::Board => remove_board_reference(catalog, &reference),
                    HolderDialogKind::Panel => remove_panel_reference(catalog, &reference),
                };
                result.map_err(|error| {
                    format!("Updating {}:\n{error:#}", state.kind.catalog_file())
                })?;
                Ok(self.reload_after_config_edit(
                    &directory,
                    Some((state.kind.panel_key(), String::new())),
                ))
            }
        }
    }

    fn reload_after_config_edit(
        &mut self,
        directory: &Path,
        selection: Option<(&'static str, String)>,
    ) -> Option<(&'static str, String)> {
        match self.session.load_configuration(directory) {
            Ok(()) => selection,
            Err(error) => {
                self.session.error = Some(format!(
                    "Configuration was saved, but reloading {}\n{error:#}",
                    directory.display()
                ));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use openpnp::model::{Board, Panel, PlacementType};

    fn board_reference(xml: &str) -> BoardReference {
        let board = Board::from_xml(xml).unwrap();
        BoardReference {
            reference: "boards/demo.board.xml".to_owned(),
            path: Path::new("boards/demo.board.xml").to_path_buf(),
            name: Some("Demo".to_owned()),
            class_name: None,
            board,
        }
    }

    #[test]
    fn filters_board_references_by_title_reference_and_class() {
        let reference = board_reference(
            r#"<openpnp-board name="Demo"><placements>
                <placement id="R1" side="Top" part-id="P1"/>
            </placements></openpnp-board>"#,
        );
        assert!(board_matches(&reference, "demo"));
        assert!(board_matches(&reference, "boards/demo"));
        assert!(!board_matches(&reference, "missing"));
        assert_eq!(
            board_cells(&reference),
            vec![
                "Demo (demo.board.xml)".to_owned(),
                format_dimensions(reference.board.dimensions),
                "1".to_owned(),
                "0".to_owned(),
            ]
        );
    }

    #[test]
    fn placement_keys_include_side_and_warnings_flag_missing_parts() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let placement = Placement {
            id: "R1".to_owned(),
            part_id: Some("missing-part".to_owned()),
            placement_type: PlacementType::Placement,
            comments: None,
            error_handling: ErrorHandling::Default,
            enabled: true,
            rank: 0,
            side: Side::Top,
            location: Location::origin(),
        };
        assert_eq!(placement_key(&placement), "R1|Top");
        assert!(placement_matches(&placement, "missing-part"));
        let warnings = placement_warnings(&configuration, &placement);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("missing-part"));

        let fiducial = Placement {
            id: "F1".to_owned(),
            part_id: None,
            placement_type: PlacementType::Fiducial,
            ..placement
        };
        assert!(placement_warnings(&configuration, &fiducial).is_empty());
    }

    #[test]
    fn formats_panel_details_and_filters_children() {
        let panel = Panel::from_xml(
            r#"<openpnp-panel name="Array">
                <children>
                    <board-location id="B1" file-name="demo.board.xml" side="Top"/>
                </children>
            </openpnp-panel>"#,
        )
        .unwrap();
        assert_eq!(panel.children.len(), 1);
        let child = &panel.children[0];
        assert!(child_matches(child, "b1"));
        assert!(child_matches(child, "demo.board"));
        assert!(!child_matches(child, "missing"));
        assert_eq!(child_key(child), "B1");
    }

    fn sample_placement() -> Placement {
        Placement {
            id: "R1".to_owned(),
            part_id: Some("P1".to_owned()),
            placement_type: PlacementType::Placement,
            comments: Some("old".to_owned()),
            error_handling: ErrorHandling::Default,
            enabled: true,
            rank: 0,
            side: Side::Top,
            location: Location::new(LengthUnit::Millimeters, 1.0, 2.0, 0.0, 0.0),
        }
    }

    #[test]
    fn holder_dialog_only_emits_changed_fields() {
        let dimensions = Location::new(LengthUnit::Millimeters, 40.0, 30.0, 0.0, 0.0);
        let mut state = HolderDialogState::new(
            HolderDialogKind::Board,
            "boards/demo.board.xml".to_owned(),
            Path::new("boards/demo.board.xml").to_path_buf(),
            Some("Demo".to_owned()),
            dimensions,
        );
        assert_eq!(parse_holder_dialog(&state).unwrap(), None);

        state.name = "  New name  ".to_owned();
        state.dimensions.x = "42.5".to_owned();
        let edit = parse_holder_dialog(&state).unwrap().unwrap();
        assert_eq!(edit.name, Some(Some("New name".to_owned())));
        let location = edit.dimensions.unwrap();
        assert_eq!(location.x, Some(42.5));
        assert_eq!(location.y, None);
        assert_eq!(location.units, None);

        state.name.clear();
        state.dimensions.x = "40".to_owned();
        let edit = parse_holder_dialog(&state).unwrap().unwrap();
        assert_eq!(edit.name, Some(None));
        assert!(edit.dimensions.is_none());

        state.name = "bad\nname".to_owned();
        assert!(parse_holder_dialog(&state).unwrap_err().contains("control"));

        state.name = "Demo".to_owned();
        state.dimensions.x = "not-a-number".to_owned();
        assert!(parse_holder_dialog(&state).unwrap_err().contains("X"));
        state.dimensions.x = "NaN".to_owned();
        assert!(parse_holder_dialog(&state).unwrap_err().contains("finite"));
        state.dimensions.units = 99;
        state.dimensions.x = "1".to_owned();
        assert!(parse_holder_dialog(&state).unwrap_err().contains("units"));
    }

    #[test]
    fn placement_dialog_emits_field_changes_and_validates_input() {
        let placement = sample_placement();
        let mut state = PlacementDialogState::new(
            HolderDialogKind::Board,
            "boards/demo.board.xml".to_owned(),
            Path::new("boards/demo.board.xml").to_path_buf(),
            &placement,
        );
        assert_eq!(parse_placement_dialog(&state).unwrap(), None);

        state.enabled = false;
        state.part_id.clear();
        state.rank = "5".to_owned();
        state.comments.clear();
        state.error_handling = ErrorHandling::Alert;
        state.location.units = unit_index(LengthUnit::Inches);
        state.location.y = "4.5".to_owned();
        let edit = parse_placement_dialog(&state).unwrap().unwrap();
        assert_eq!(edit.id, "R1");
        assert_eq!(edit.side, Side::Top);
        assert_eq!(edit.enabled, Some(false));
        assert_eq!(edit.part_id, Some(None));
        assert_eq!(edit.rank, Some(5));
        assert_eq!(edit.comments, Some(None));
        assert_eq!(edit.error_handling, Some(ErrorHandling::Alert));
        let location = edit.location.unwrap();
        assert_eq!(location.units, Some(LengthUnit::Inches));
        assert_eq!(location.y, Some(4.5));
        assert_eq!(location.x, None);

        state.rank = "not-a-rank".to_owned();
        assert!(parse_placement_dialog(&state).unwrap_err().contains("Rank"));
        state.rank = "0".to_owned();
        state.part_id = "bad\tpart".to_owned();
        assert!(
            parse_placement_dialog(&state)
                .unwrap_err()
                .contains("control")
        );
    }

    #[test]
    fn reference_paths_normalize_and_validate() {
        let directory = Path::new("config");
        let inside = directory.join("boards").join("a.board.xml");
        assert_eq!(
            catalog_reference_for_path(Some(directory), &inside),
            "boards/a.board.xml"
        );
        let outside = Path::new("other").join("b.panel.xml");
        assert_eq!(
            catalog_reference_for_path(Some(directory), &outside),
            outside.display().to_string()
        );
        assert_eq!(
            catalog_reference_for_path(None, &inside),
            inside.display().to_string()
        );
        assert!(validate_reference("").is_err());
        assert!(validate_reference("a\nb").is_err());
        assert!(validate_reference("boards/a.board.xml").is_ok());
        assert_eq!(
            resolve_reference_path(directory, "boards/a.board.xml"),
            inside
        );
        let absolute = if cfg!(windows) {
            Path::new("C:\\boards\\a.board.xml")
        } else {
            Path::new("/boards/a.board.xml")
        };
        assert_eq!(
            resolve_reference_path(directory, &absolute.display().to_string()),
            absolute
        );
    }

    #[test]
    fn dialogs_round_trip_edits_on_tempfile_board() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("demo.board.xml");
        let source = r#"<openpnp-board name="Demo">
   <!-- keep this comment -->
   <dimensions units="Millimeters" x="40" y="30"/>
   <placements>
      <placement id="R1" side="Top" part-id="P1" enabled="true">
         <location units="Millimeters" x="1" y="2" z="0" rotation="0"/>
      </placement>
   </placements>
</openpnp-board>
"#;
        std::fs::write(&path, source).unwrap();
        let board = Board::load(&path).unwrap();

        let mut holder = HolderDialogState::new(
            HolderDialogKind::Board,
            "demo.board.xml".to_owned(),
            path.clone(),
            board.name.clone(),
            board.dimensions,
        );
        holder.name = "Renamed".to_owned();
        let holder_edit = parse_holder_dialog(&holder).unwrap().unwrap();
        update_board_file(&path, &path, &holder_edit).unwrap();

        let board = Board::load(&path).unwrap();
        assert_eq!(board.name.as_deref(), Some("Renamed"));
        let placement = board.placement("R1").unwrap().clone();
        let mut placement_state = PlacementDialogState::new(
            HolderDialogKind::Board,
            "demo.board.xml".to_owned(),
            path.clone(),
            &placement,
        );
        placement_state.enabled = false;
        placement_state.rank = "4".to_owned();
        placement_state.location.x = "3.5".to_owned();
        let placement_edit = parse_placement_dialog(&placement_state).unwrap().unwrap();
        let holder_edit = PlacementHolderEdit {
            placements: vec![placement_edit],
            ..PlacementHolderEdit::default()
        };
        update_board_file(&path, &path, &holder_edit).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("<!-- keep this comment -->"));
        let board = Board::load(&path).unwrap();
        let placement = board.placement("R1").unwrap();
        assert!(!placement.enabled);
        assert_eq!(placement.rank, 4);
        assert_eq!(placement.location.x(), 3.5);
        assert_eq!(placement.location.y(), 2.0);
    }
}
