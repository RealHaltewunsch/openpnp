//! Parts and Packages panels and edit dialogs.

use std::path::Path;

use openpnp::{
    configuration::{
        PackageValues, PartValues, add_package, add_part, remove_package, remove_part,
        update_package, update_part,
    },
    model::Length,
};

use super::*;

const PARTS_KEY: &str = "parts";
const PACKAGES_KEY: &str = "packages";
const PARTS_DIALOG_KEY: &str = "parts_edit_dialog";
const PARTS_WINDOW_KEY: &str = "parts_edit_window";
const PARTS_FRAME_KEY: &str = "parts_edit_dialog_frame";
const PACKAGES_DIALOG_KEY: &str = "packages_edit_dialog";
const PACKAGES_WINDOW_KEY: &str = "packages_edit_window";
const PACKAGES_FRAME_KEY: &str = "packages_edit_dialog_frame";
const LENGTH_UNITS: [LengthUnit; 7] = [
    LengthUnit::Meters,
    LengthUnit::Centimeters,
    LengthUnit::Millimeters,
    LengthUnit::Feet,
    LengthUnit::Inches,
    LengthUnit::Mils,
    LengthUnit::Microns,
];

#[derive(Clone)]
struct PartRow {
    id: String,
    package_id: String,
    height: String,
}

#[derive(Clone)]
struct PackageRow {
    id: String,
    description: String,
    size: String,
    tips: Vec<String>,
}

#[derive(Clone, Debug)]
struct PartDialogState {
    original_id: Option<String>,
    id: String,
    name: String,
    package_id: String,
    height: String,
    height_units: usize,
    through_board_depth: String,
    depth_units: usize,
    speed: String,
    pick_retry_count: String,
    error: Option<String>,
}

impl PartDialogState {
    fn new_add(default_package: Option<&str>) -> Self {
        Self {
            original_id: None,
            id: String::new(),
            name: String::new(),
            package_id: default_package.unwrap_or_default().to_owned(),
            height: "0".to_owned(),
            height_units: unit_index(LengthUnit::Millimeters),
            through_board_depth: "0".to_owned(),
            depth_units: unit_index(LengthUnit::Millimeters),
            speed: "1".to_owned(),
            pick_retry_count: "0".to_owned(),
            error: None,
        }
    }

    fn new_edit(part: &PartValues) -> Self {
        let height_units = part.height.units().unwrap_or(LengthUnit::Millimeters);
        let depth_units = part
            .through_board_depth
            .units()
            .unwrap_or(LengthUnit::Millimeters);
        Self {
            original_id: Some(part.id.clone()),
            id: part.id.clone(),
            name: part.name.clone().unwrap_or_default(),
            package_id: part.package_id.clone(),
            height: format_edit_number(part.height.value()),
            height_units: unit_index(height_units),
            through_board_depth: format_edit_number(part.through_board_depth.value()),
            depth_units: unit_index(depth_units),
            speed: format_edit_number(part.speed),
            pick_retry_count: part.pick_retry_count.to_string(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
struct PackageDialogState {
    original_id: Option<String>,
    id: String,
    description: String,
    tape_specification: String,
    pick_vacuum_level: String,
    place_blow_off_level: String,
    body_width: String,
    body_height: String,
    units: usize,
    tips: String,
    error: Option<String>,
}

impl PackageDialogState {
    fn new_add() -> Self {
        Self {
            original_id: None,
            id: String::new(),
            description: String::new(),
            tape_specification: String::new(),
            pick_vacuum_level: "0".to_owned(),
            place_blow_off_level: "0".to_owned(),
            body_width: "0".to_owned(),
            body_height: "0".to_owned(),
            units: unit_index(LengthUnit::Millimeters),
            tips: String::new(),
            error: None,
        }
    }

    fn new_edit(package: &PackageValues) -> Self {
        let units = package
            .body_width
            .units()
            .unwrap_or(LengthUnit::Millimeters);
        Self {
            original_id: Some(package.id.clone()),
            id: package.id.clone(),
            description: package.description.clone().unwrap_or_default(),
            tape_specification: package.tape_specification.clone().unwrap_or_default(),
            pick_vacuum_level: format_edit_number(package.pick_vacuum_level),
            place_blow_off_level: format_edit_number(package.place_blow_off_level),
            body_width: format_edit_number(package.body_width.value()),
            body_height: format_edit_number(package.body_height.value()),
            units: unit_index(units),
            tips: package.compatible_nozzle_tip_ids.join("\n"),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
struct DeleteDialogState {
    id: String,
    error: Option<String>,
}

impl DeleteDialogState {
    fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
enum PartsDialog {
    Edit(PartDialogState),
    Delete(DeleteDialogState),
}

impl PartsDialog {
    fn title(&self) -> String {
        match self {
            Self::Edit(state) if state.original_id.is_some() => "Edit part".to_owned(),
            Self::Edit(_) => "Add part".to_owned(),
            Self::Delete(_) => "Delete part".to_owned(),
        }
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Edit(state) => state.error.as_deref(),
            Self::Delete(state) => state.error.as_deref(),
        }
    }

    fn set_error(&mut self, error: String) {
        match self {
            Self::Edit(state) => state.error = Some(error),
            Self::Delete(state) => state.error = Some(error),
        }
    }
}

#[derive(Clone, Debug)]
enum PackagesDialog {
    Edit(PackageDialogState),
    Delete(DeleteDialogState),
}

impl PackagesDialog {
    fn title(&self) -> String {
        match self {
            Self::Edit(state) if state.original_id.is_some() => "Edit package".to_owned(),
            Self::Edit(_) => "Add package".to_owned(),
            Self::Delete(_) => "Delete package".to_owned(),
        }
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Edit(state) => state.error.as_deref(),
            Self::Delete(state) => state.error.as_deref(),
        }
    }

    fn set_error(&mut self, error: String) {
        match self {
            Self::Edit(state) => state.error = Some(error),
            Self::Delete(state) => state.error = Some(error),
        }
    }
}

fn parts_dialog_id() -> egui::Id {
    egui::Id::new(PARTS_DIALOG_KEY)
}

fn packages_dialog_id() -> egui::Id {
    egui::Id::new(PACKAGES_DIALOG_KEY)
}

fn set_parts_dialog(ui: &egui::Ui, dialog: PartsDialog) {
    ui.data_mut(|data| data.insert_temp(parts_dialog_id(), dialog));
}

fn set_packages_dialog(ui: &egui::Ui, dialog: PackagesDialog) {
    ui.data_mut(|data| data.insert_temp(packages_dialog_id(), dialog));
}

fn unit_index(unit: LengthUnit) -> usize {
    LENGTH_UNITS
        .iter()
        .position(|candidate| *candidate == unit)
        .unwrap_or(2)
}

fn unit_for_index(index: usize) -> Result<LengthUnit, String> {
    LENGTH_UNITS
        .get(index)
        .copied()
        .ok_or_else(|| "Select valid length units.".to_owned())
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

fn parse_length_field(label: &str, text: &str, unit_index: usize) -> Result<Length, String> {
    let units = unit_for_index(unit_index).map_err(|error| format!("{label}: {error}"))?;
    Ok(Length::new(parse_number(label, text)?, units))
}

fn trimmed_option(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn sort_tips(tips: Vec<String>) -> Vec<String> {
    let mut tips = tips;
    tips.sort_unstable();
    tips.dedup();
    tips
}

fn parse_tips(text: &str) -> Vec<String> {
    text.split(['\n', ','])
        .map(str::trim)
        .filter(|tip| !tip.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_part_dialog(state: &PartDialogState) -> Result<PartValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Part ID must not be empty.".to_owned());
    }
    let speed = parse_number("Speed", &state.speed)?;
    let pick_retry_count = state
        .pick_retry_count
        .trim()
        .parse::<u32>()
        .map_err(|_| "Pick retry count must be a whole number.".to_owned())?;
    let values = PartValues {
        id,
        name: trimmed_option(&state.name),
        package_id: trimmed_option(&state.package_id).unwrap_or_default(),
        height: parse_length_field("Height", &state.height, state.height_units)?,
        through_board_depth: parse_length_field(
            "Through-board depth",
            &state.through_board_depth,
            state.depth_units,
        )?,
        speed,
        pick_retry_count,
    };
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

fn parse_package_dialog(state: &PackageDialogState) -> Result<PackageValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Package ID must not be empty.".to_owned());
    }
    let units = unit_for_index(state.units)?;
    let values = PackageValues {
        id,
        description: trimmed_option(&state.description),
        tape_specification: trimmed_option(&state.tape_specification),
        pick_vacuum_level: parse_number("Pick vacuum level", &state.pick_vacuum_level)?,
        place_blow_off_level: parse_number("Place blow-off level", &state.place_blow_off_level)?,
        compatible_nozzle_tip_ids: parse_tips(&state.tips),
        body_width: Length::new(parse_number("Body width", &state.body_width)?, units),
        body_height: Length::new(parse_number("Body height", &state.body_height)?, units),
    };
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

fn part_form_warnings(values: &PartValues, configuration: &Configuration) -> Vec<String> {
    let mut warnings = Vec::new();
    if values.package_id.trim().is_empty() {
        warnings.push("No package is assigned.".to_owned());
    } else if configuration.package(&values.package_id).is_none() {
        warnings.push(format!(
            "Package {:?} is not defined in packages.xml.",
            values.package_id
        ));
    }
    if values.height.value() <= 0.0 {
        warnings.push("Part height is zero or less, so the height is unknown.".to_owned());
    }
    warnings
}

fn package_form_warnings(values: &PackageValues) -> Vec<String> {
    let mut warnings = Vec::new();
    if values.compatible_nozzle_tip_ids.is_empty() {
        warnings.push("No compatible nozzle tips listed.".to_owned());
    }
    warnings
}

fn sorted_catalog_package_ids(configuration: &Configuration) -> Vec<String> {
    let mut ids: Vec<String> = configuration.packages_catalog().keys().cloned().collect();
    ids.sort_unstable();
    ids
}

fn package_delete_guard(configuration: &Configuration, id: &str) -> Result<(), String> {
    let used_by = used_by_parts(configuration, id);
    if !used_by.is_empty() {
        return Err(format!(
            "Cannot delete package {id:?}: used by part(s) {}.",
            used_by.join(", ")
        ));
    }
    if configuration.package(id).is_none() {
        return Err(format!(
            "Package {id:?} is not defined in packages.xml; only legacy tip data is loaded."
        ));
    }
    Ok(())
}

impl Desktop {
    pub(super) fn show_parts_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Parts");
            ui.add_space(8.0);
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                self.show_parts_dialog(ui.ctx());
                return;
            };
            let package_ids = sorted_catalog_package_ids(configuration);
            let total = configuration.parts().len();
            let query = if total > 0 {
                search_field(ui, &mut self.ui.panels, PARTS_KEY, "Filter parts…")
            } else {
                String::new()
            };
            ui.label(format!("{total} part(s) in parts.xml"));
            let mut rows: Vec<PartRow> = if total == 0 {
                Vec::new()
            } else {
                configuration
                    .parts()
                    .iter()
                    .filter_map(|(id, part)| {
                        let name = part.name.clone().unwrap_or_default();
                        let package_id = part.package_id.clone();
                        let height = match part.height_mm {
                            Some(height) => format!("{height:.3} mm"),
                            None => "unknown".to_owned(),
                        };
                        let fields = [id.as_str(), name.as_str(), package_id.as_str()];
                        matches_filter(&query, &fields).then(|| PartRow {
                            id: id.clone(),
                            package_id,
                            height,
                        })
                    })
                    .collect()
            };
            rows.sort_by(|left, right| left.id.cmp(&right.id));
            let selected = self
                .ui
                .panels
                .selected(PARTS_KEY)
                .map(str::to_owned)
                .filter(|id| rows.iter().any(|row| &row.id == id))
                .or_else(|| rows.first().map(|row| row.id.clone()));
            let selected_part = selected.as_deref().and_then(|id| configuration.part(id));
            let add_enabled = !package_ids.is_empty();
            ui.horizontal_wrapped(|ui| {
                let add = ui.add_enabled(add_enabled, egui::Button::new("Add part…"));
                let add = if add_enabled {
                    add
                } else {
                    add.on_disabled_hover_text("Create at least one package before adding a part.")
                };
                if add.clicked() {
                    set_parts_dialog(
                        ui,
                        PartsDialog::Edit(PartDialogState::new_add(
                            package_ids.first().map(String::as_str),
                        )),
                    );
                }
                let edit = ui.add_enabled(selected_part.is_some(), egui::Button::new("Edit part…"));
                if edit.clicked() {
                    if let Some(part) = selected_part {
                        set_parts_dialog(
                            ui,
                            PartsDialog::Edit(PartDialogState::new_edit(&PartValues::from(part))),
                        );
                    }
                }
                let delete =
                    ui.add_enabled(selected_part.is_some(), egui::Button::new("Delete part…"));
                if delete.clicked() {
                    if let Some(part) = selected_part {
                        set_parts_dialog(
                            ui,
                            PartsDialog::Delete(DeleteDialogState::new(part.id.clone())),
                        );
                    }
                }
            });
            if !query.is_empty() {
                ui.small(format!("{} of {total} part(s) match", rows.len()));
            }
            if total == 0 {
                ui.label(RichText::new("No parts are defined in parts.xml.").color(MUTED));
                if add_enabled {
                    ui.label(
                        RichText::new("Use Add part… to create a new part.")
                            .small()
                            .color(MUTED),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "Create a package before adding a part. Packages are required for new parts.",
                        )
                        .small()
                        .color(MUTED),
                    );
                }
            } else if rows.is_empty() {
                no_matches_note(ui);
            } else {
                let columns = [
                    TableColumn::remainder("ID"),
                    TableColumn::initial("Package", 62.0),
                    TableColumn::initial("Height", 62.0),
                ];
                let table_height = table_max_height(ui);
                let clicked = text_table(
                    ui,
                    "parts_table",
                    &columns,
                    &rows,
                    selected.as_deref(),
                    |row| row.id.clone(),
                    |row| {
                        vec![
                            row.id.clone(),
                            or_dash(Some(row.package_id.as_str())).to_owned(),
                            row.height.clone(),
                        ]
                    },
                    table_height,
                );
                if let Some(key) = &clicked {
                    self.ui.panels.select(PARTS_KEY, key.clone());
                }
                let active = clicked.as_deref().or(selected.as_deref());
                ui.add_space(4.0);
                ui.label(RichText::new("Part details").strong());
                detail_area(ui, PARTS_KEY, |ui| {
                    let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                    else {
                        ui.label(
                            RichText::new("Select a part to inspect its details.").color(MUTED),
                        );
                        return;
                    };
                    let Some(part) = configuration.part(&row.id) else {
                        ui.label(
                            RichText::new("The selected part is no longer in parts.xml.")
                                .color(MUTED),
                        );
                        return;
                    };
                    let package = configuration.package(&part.package_id);
                    let package_tips = package
                        .map(|package| sort_tips(package.compatible_nozzle_tip_ids.clone()))
                        .or_else(|| {
                            configuration
                                .package_tips(&part.package_id)
                                .map(|tips| sort_tips(tips.iter().cloned().collect()))
                        })
                        .unwrap_or_default();
                    let mut fields = vec![
                        ("ID", part.id.clone()),
                        (
                            "Name",
                            part.name
                                .clone()
                                .filter(|name| !name.is_empty())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        (
                            "Package",
                            if part.package_id.trim().is_empty() {
                                "-".to_owned()
                            } else {
                                part.package_id.clone()
                            },
                        ),
                        (
                            "Package status",
                            if part.package_id.trim().is_empty() {
                                "not assigned".to_owned()
                            } else if package.is_some() {
                                "defined in packages.xml".to_owned()
                            } else {
                                "missing from packages.xml".to_owned()
                            },
                        ),
                    ];
                    if let Some(package) = package {
                        fields.push((
                            "Package description",
                            package
                                .description
                                .clone()
                                .unwrap_or_else(|| "-".to_owned()),
                        ));
                        fields.push((
                            "Tape specification",
                            package
                                .tape_specification
                                .clone()
                                .unwrap_or_else(|| "-".to_owned()),
                        ));
                    }
                    fields.extend([
                        (
                            "Compatible nozzle tips",
                            if package_tips.is_empty() {
                                "none".to_owned()
                            } else {
                                package_tips.join(", ")
                            },
                        ),
                        ("Height (saved)", format_optional_length(Some(part.height))),
                        (
                            "Height (mm)",
                            part.height_mm
                                .map(|height| format!("{height:.3} mm"))
                                .unwrap_or_else(|| "unknown".to_owned()),
                        ),
                        (
                            "Through-board depth",
                            format_optional_length(Some(part.through_board_depth)),
                        ),
                        ("Speed", part.speed.to_string()),
                        ("Pick retries", part.pick_retry_count.to_string()),
                    ]);
                    detail_form(ui, &row.id, &fields);
                    for warning in part_validation_messages(
                        &part.package_id,
                        package.is_some(),
                        !part.is_part_height_unknown(),
                    ) {
                        validation_warning(ui, &warning);
                    }
                });
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        self.show_parts_dialog(ui.ctx());
    }

    pub(super) fn show_packages_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Packages");
            ui.add_space(8.0);
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                self.show_packages_dialog(ui.ctx());
                return;
            };
            let mut ids: Vec<String> = configuration
                .packages_catalog()
                .keys()
                .chain(configuration.packages().keys())
                .cloned()
                .collect();
            ids.sort_unstable();
            ids.dedup();
            let total = ids.len();
            let query = if total > 0 {
                search_field(ui, &mut self.ui.panels, PACKAGES_KEY, "Filter packages…")
            } else {
                String::new()
            };
            ui.label(format!("{total} package(s) in packages.xml"));
            let rows: Vec<PackageRow> = ids
                .iter()
                .map(|id| package_row(configuration, id))
                .filter(|row| {
                    let catalog = configuration.package(&row.id);
                    let tape = catalog
                        .and_then(|package| package.tape_specification.as_deref())
                        .unwrap_or("");
                    let tips = row.tips.join(" ");
                    let fields = [
                        row.id.as_str(),
                        row.description.as_str(),
                        tape,
                        row.size.as_str(),
                        tips.as_str(),
                    ];
                    matches_filter(&query, &fields)
                })
                .collect();
            let selected = self
                .ui
                .panels
                .selected(PACKAGES_KEY)
                .map(str::to_owned)
                .filter(|id| rows.iter().any(|row| &row.id == id))
                .or_else(|| rows.first().map(|row| row.id.clone()));
            let selected_package = selected.as_deref().and_then(|id| configuration.package(id));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Add package…").clicked() {
                    set_packages_dialog(ui, PackagesDialog::Edit(PackageDialogState::new_add()));
                }
                let edit = ui.add_enabled(
                    selected_package.is_some(),
                    egui::Button::new("Edit package…"),
                );
                let edit = if selected_package.is_some() {
                    edit
                } else {
                    edit.on_disabled_hover_text(
                        "Only packages defined in packages.xml can be edited here.",
                    )
                };
                if edit.clicked() {
                    if let Some(package) = selected_package {
                        set_packages_dialog(
                            ui,
                            PackagesDialog::Edit(PackageDialogState::new_edit(
                                &PackageValues::from(package),
                            )),
                        );
                    }
                }
                let delete = ui.add_enabled(
                    selected_package.is_some(),
                    egui::Button::new("Delete package…"),
                );
                let delete = if selected_package.is_some() {
                    delete
                } else {
                    delete.on_disabled_hover_text(
                        "Only packages defined in packages.xml can be deleted here.",
                    )
                };
                if delete.clicked() {
                    if let Some(package) = selected_package {
                        set_packages_dialog(
                            ui,
                            PackagesDialog::Delete(DeleteDialogState::new(package.id.clone())),
                        );
                    }
                }
            });
            if !query.is_empty() {
                ui.small(format!(
                    "{} of {total} package(s) match the filter",
                    rows.len()
                ));
            }
            if total == 0 {
                ui.label(RichText::new("No packages are defined in packages.xml.").color(MUTED));
                ui.label(
                    RichText::new("Use Add package… to create a new package.")
                        .small()
                        .color(MUTED),
                );
            } else if rows.is_empty() {
                no_matches_note(ui);
            } else {
                let columns = [
                    TableColumn::remainder("ID"),
                    TableColumn::initial("Description", 64.0),
                    TableColumn::initial("Size", 58.0),
                    TableColumn::initial("Tips", 36.0),
                ];
                let table_height = table_max_height(ui);
                let clicked = text_table(
                    ui,
                    "packages_table",
                    &columns,
                    &rows,
                    selected.as_deref(),
                    |row| row.id.clone(),
                    |row| {
                        vec![
                            row.id.clone(),
                            row.description.clone(),
                            row.size.clone(),
                            if row.tips.is_empty() {
                                "-".to_owned()
                            } else {
                                row.tips.len().to_string()
                            },
                        ]
                    },
                    table_height,
                );
                if let Some(key) = &clicked {
                    self.ui.panels.select(PACKAGES_KEY, key.clone());
                }
                let active = clicked.as_deref().or(selected.as_deref());
                ui.add_space(4.0);
                ui.label(RichText::new("Package details").strong());
                detail_area(ui, PACKAGES_KEY, |ui| {
                    let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                    else {
                        ui.label(
                            RichText::new("Select a package to inspect its details.").color(MUTED),
                        );
                        return;
                    };
                    let package = configuration.package(&row.id);
                    let catalog_present = package.is_some();
                    let tips = if row.tips.is_empty() {
                        "none".to_owned()
                    } else {
                        row.tips.join(", ")
                    };
                    let used_by = used_by_parts(configuration, &row.id);
                    let mut fields = vec![
                        ("ID", row.id.clone()),
                        (
                            "Description",
                            package
                                .and_then(|package| package.description.clone())
                                .filter(|description| !description.is_empty())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        (
                            "Tape specification",
                            package
                                .and_then(|package| package.tape_specification.clone())
                                .filter(|tape| !tape.is_empty())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        ("Body size", row.size.clone()),
                        (
                            "Pads",
                            package
                                .map(|package| package.footprint.pads.len().to_string())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        (
                            "Pick vacuum level",
                            package
                                .map(|package| package.pick_vacuum_level.to_string())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        (
                            "Place blow-off level",
                            package
                                .map(|package| package.place_blow_off_level.to_string())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        ("Compatible nozzle tips", tips),
                        (
                            "Used by",
                            if used_by.is_empty() {
                                "no parts".to_owned()
                            } else {
                                format!("{} part(s): {}", used_by.len(), used_by.join(", "))
                            },
                        ),
                    ];
                    if !catalog_present {
                        fields.push((
                            "Catalog status",
                            "missing from packages catalog; only legacy tip data is loaded"
                                .to_owned(),
                        ));
                    }
                    detail_form(ui, &row.id, &fields);
                    for warning in package_validation_messages(catalog_present, row.tips.len()) {
                        validation_warning(ui, &warning);
                    }
                    if !catalog_present {
                        ui.label(
                            RichText::new(
                                "This legacy package has no entry in packages.xml. Edit and delete are disabled; add a catalog package with the same ID to migrate it.",
                            )
                            .small()
                            .color(MUTED),
                        );
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Description, tape data, vacuum levels, body size and compatible tips can be edited. Footprint pads and outline geometry are kept as saved; pad editing is not connected yet.",
                        )
                        .small()
                        .color(MUTED),
                    );
                });
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        self.show_packages_dialog(ui.ctx());
    }

    fn show_parts_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = ctx.data(|data| data.get_temp::<PartsDialog>(parts_dialog_id()))
        else {
            return;
        };
        let frame_key = egui::Id::new(PARTS_FRAME_KEY);
        let pass = ctx.cumulative_pass_nr();
        if ctx.data(|data| data.get_temp::<u64>(frame_key)) == Some(pass) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_key, pass));
        let package_ids = self
            .session
            .configuration
            .as_ref()
            .map(sorted_catalog_package_ids)
            .unwrap_or_default();
        let title = dialog.title();
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new(title)
            .id(egui::Id::new(PARTS_WINDOW_KEY))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(440.0);
                match &mut dialog {
                    PartsDialog::Edit(state) => {
                        let form_key = state
                            .original_id
                            .clone()
                            .unwrap_or_else(|| "new".to_owned());
                        ui.push_id(("part_dialog_form", form_key), |ui| {
                                egui::Grid::new("part_dialog_grid")
                                    .num_columns(2)
                                    .spacing([10.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.label("ID");
                                        if let Some(id) = &state.original_id {
                                            ui.label(RichText::new(id).strong());
                                        } else {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.id)
                                                    .desired_width(300.0)
                                                    .hint_text("Required unique part ID"),
                                            );
                                        }
                                        ui.end_row();
                                        ui.label("Name");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.name)
                                                .desired_width(300.0)
                                                .hint_text("Optional"),
                                        );
                                        ui.end_row();
                                        ui.label("Package ID");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.package_id)
                                                    .desired_width(210.0)
                                                    .hint_text("Package from packages.xml"),
                                            );
                                            egui::ComboBox::from_id_salt("part_package_pick")
                                                .selected_text("Choose…")
                                                .show_ui(ui, |ui| {
                                                    for id in &package_ids {
                                                        if ui
                                                            .selectable_label(
                                                                state.package_id == *id,
                                                                id,
                                                            )
                                                            .clicked()
                                                        {
                                                            state.package_id = id.clone();
                                                        }
                                                    }
                                                });
                                        });
                                        ui.end_row();
                                        ui.label("Height");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.height)
                                                    .desired_width(120.0),
                                            );
                                            egui::ComboBox::from_id_salt("part_height_units")
                                                .selected_text(unit_label(
                                                    LENGTH_UNITS
                                                        .get(state.height_units)
                                                        .copied()
                                                        .unwrap_or(LengthUnit::Millimeters),
                                                ))
                                                .show_ui(ui, |ui| {
                                                    for (index, unit) in
                                                        LENGTH_UNITS.iter().enumerate()
                                                    {
                                                        ui.selectable_value(
                                                            &mut state.height_units,
                                                            index,
                                                            unit_label(*unit),
                                                        );
                                                    }
                                                });
                                        });
                                        ui.end_row();
                                        ui.label("Through-board depth");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut state.through_board_depth,
                                                )
                                                .desired_width(120.0),
                                            );
                                            egui::ComboBox::from_id_salt("part_depth_units")
                                                .selected_text(unit_label(
                                                    LENGTH_UNITS
                                                        .get(state.depth_units)
                                                        .copied()
                                                        .unwrap_or(LengthUnit::Millimeters),
                                                ))
                                                .show_ui(ui, |ui| {
                                                    for (index, unit) in
                                                        LENGTH_UNITS.iter().enumerate()
                                                    {
                                                        ui.selectable_value(
                                                            &mut state.depth_units,
                                                            index,
                                                            unit_label(*unit),
                                                        );
                                                    }
                                                });
                                        });
                                        ui.end_row();
                                        ui.label("Speed");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.speed)
                                                .desired_width(120.0),
                                        );
                                        ui.end_row();
                                        ui.label("Pick retries");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.pick_retry_count)
                                                .desired_width(120.0),
                                        );
                                        ui.end_row();
                                    });
                                if let Some(configuration) = self.session.configuration.as_ref() {
                                    if let Ok(values) = parse_part_dialog(state) {
                                        ui.add_space(6.0);
                                        for warning in part_form_warnings(&values, configuration) {
                                            validation_warning(ui, &warning);
                                        }
                                    }
                                }
                            });
                    }
                    PartsDialog::Delete(state) => {
                        ui.label(format!(
                            "Delete part {:?} from parts.xml?",
                            state.id
                        ));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Existing placements and feeders are not rewritten. They keep the part ID and will show missing-part warnings until they are updated.",
                            )
                            .small()
                            .color(MUTED),
                        );
                    }
                }
                if let Some(error) = dialog.error() {
                    ui.add_space(6.0);
                    ui.colored_label(AMBER, wrap_value(error));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let submit_label = match &dialog {
                        PartsDialog::Edit(state) if state.original_id.is_some() => "Save",
                        PartsDialog::Edit(_) => "Add part",
                        PartsDialog::Delete(_) => "Delete part",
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
            ctx.data_mut(|data| data.remove::<PartsDialog>(parts_dialog_id()));
            return;
        }
        if submit {
            match self.apply_parts_dialog(&mut dialog) {
                Ok(selection) => {
                    ctx.data_mut(|data| data.remove::<PartsDialog>(parts_dialog_id()));
                    if let Some(id) = selection {
                        self.ui.panels.select(PARTS_KEY, id);
                    }
                }
                Err(error) => {
                    dialog.set_error(error);
                    ctx.data_mut(|data| data.insert_temp(parts_dialog_id(), dialog));
                }
            }
        } else {
            ctx.data_mut(|data| data.insert_temp(parts_dialog_id(), dialog));
        }
    }

    fn apply_parts_dialog(&mut self, dialog: &mut PartsDialog) -> Result<Option<String>, String> {
        let directory = self
            .config_directory
            .clone()
            .ok_or_else(|| "No configuration folder is loaded.".to_owned())?;
        let parts_path = directory.join("parts.xml");
        match dialog {
            PartsDialog::Edit(state) => {
                let values = parse_part_dialog(state)?;
                let adding = state.original_id.is_none();
                if adding
                    && self
                        .session
                        .configuration
                        .as_ref()
                        .is_some_and(|configuration| configuration.part(&values.id).is_some())
                {
                    return Err(format!(
                        "Part ID {:?} already exists in parts.xml.",
                        values.id
                    ));
                }
                if adding {
                    add_part(&parts_path, &values)
                        .map_err(|error| format!("Saving parts.xml:\n{error:#}"))?;
                    self.ui.panels.search_mut(PARTS_KEY).clear();
                } else {
                    update_part(&parts_path, &values)
                        .map_err(|error| format!("Saving parts.xml:\n{error:#}"))?;
                }
                Ok(self.reload_after_edit(&directory, Some(values.id)))
            }
            PartsDialog::Delete(state) => {
                let id = state.id.trim().to_owned();
                remove_part(&parts_path, &id)
                    .map_err(|error| format!("Saving parts.xml:\n{error:#}"))?;
                Ok(self.reload_after_edit(&directory, None))
            }
        }
    }

    fn show_packages_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) =
            ctx.data(|data| data.get_temp::<PackagesDialog>(packages_dialog_id()))
        else {
            return;
        };
        let frame_key = egui::Id::new(PACKAGES_FRAME_KEY);
        let pass = ctx.cumulative_pass_nr();
        if ctx.data(|data| data.get_temp::<u64>(frame_key)) == Some(pass) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_key, pass));
        let title = dialog.title();
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new(title)
            .id(egui::Id::new(PACKAGES_WINDOW_KEY))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(460.0);
                match &mut dialog {
                    PackagesDialog::Edit(state) => {
                        let form_key = state
                            .original_id
                            .clone()
                            .unwrap_or_else(|| "new".to_owned());
                        ui.push_id(("package_dialog_form", form_key), |ui| {
                                egui::Grid::new("package_dialog_grid")
                                    .num_columns(2)
                                    .spacing([10.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.label("ID");
                                        if let Some(id) = &state.original_id {
                                            ui.label(RichText::new(id).strong());
                                        } else {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.id)
                                                    .desired_width(320.0)
                                                    .hint_text("Required unique package ID"),
                                            );
                                        }
                                        ui.end_row();
                                        ui.label("Description");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.description)
                                                .desired_width(320.0),
                                        );
                                        ui.end_row();
                                        ui.label("Tape specification");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.tape_specification,
                                            )
                                            .desired_width(320.0)
                                            .hint_text("For example 8mm"),
                                        );
                                        ui.end_row();
                                        ui.label("Pick vacuum level");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.pick_vacuum_level)
                                                .desired_width(120.0),
                                        );
                                        ui.end_row();
                                        ui.label("Place blow-off level");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.place_blow_off_level,
                                            )
                                            .desired_width(120.0),
                                        );
                                        ui.end_row();
                                        ui.label("Body width");
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.body_width)
                                                    .desired_width(120.0),
                                            );
                                            egui::ComboBox::from_id_salt("package_body_units")
                                                .selected_text(unit_label(
                                                    LENGTH_UNITS
                                                        .get(state.units)
                                                        .copied()
                                                        .unwrap_or(LengthUnit::Millimeters),
                                                ))
                                                .show_ui(ui, |ui| {
                                                    for (index, unit) in
                                                        LENGTH_UNITS.iter().enumerate()
                                                    {
                                                        ui.selectable_value(
                                                            &mut state.units,
                                                            index,
                                                            unit_label(*unit),
                                                        );
                                                    }
                                                });
                                        });
                                        ui.end_row();
                                        ui.label("Body height");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.body_height)
                                                .desired_width(120.0),
                                        );
                                        ui.end_row();
                                        ui.label("Compatible nozzle tips");
                                        ui.add(
                                            egui::TextEdit::multiline(&mut state.tips)
                                                .desired_width(320.0)
                                                .desired_rows(3)
                                                .hint_text("One ID per line or comma-separated"),
                                        );
                                        ui.end_row();
                                    });
                                ui.small(
                                    "Body width and height share the selected units. Footprint pads and outline geometry stay unchanged.",
                                );
                                if let Ok(values) = parse_package_dialog(state) {
                                    ui.add_space(6.0);
                                    for warning in package_form_warnings(&values) {
                                        validation_warning(ui, &warning);
                                    }
                                }
                            });
                    }
                    PackagesDialog::Delete(state) => {
                        ui.label(format!(
                            "Delete package {:?} from packages.xml?",
                            state.id
                        ));
                        ui.add_space(4.0);
                        let guard = self
                            .session
                            .configuration
                            .as_ref()
                            .map(|configuration| package_delete_guard(configuration, &state.id));
                        match guard {
                            Some(Err(reason)) => {
                                ui.colored_label(AMBER, wrap_value(&reason));
                            }
                            _ => {
                                ui.label(
                                    RichText::new(
                                        "The package entry is removed from packages.xml. Referenced files are not deleted.",
                                    )
                                    .small()
                                    .color(MUTED),
                                );
                            }
                        }
                    }
                }
                if let Some(error) = dialog.error() {
                    ui.add_space(6.0);
                    ui.colored_label(AMBER, wrap_value(error));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let submit_label = match &dialog {
                        PackagesDialog::Edit(state) if state.original_id.is_some() => "Save",
                        PackagesDialog::Edit(_) => "Add package",
                        PackagesDialog::Delete(_) => "Delete package",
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
            ctx.data_mut(|data| data.remove::<PackagesDialog>(packages_dialog_id()));
            return;
        }
        if submit {
            match self.apply_packages_dialog(&mut dialog) {
                Ok(selection) => {
                    ctx.data_mut(|data| data.remove::<PackagesDialog>(packages_dialog_id()));
                    if let Some(id) = selection {
                        self.ui.panels.select(PACKAGES_KEY, id);
                    }
                }
                Err(error) => {
                    dialog.set_error(error);
                    ctx.data_mut(|data| data.insert_temp(packages_dialog_id(), dialog));
                }
            }
        } else {
            ctx.data_mut(|data| data.insert_temp(packages_dialog_id(), dialog));
        }
    }

    fn apply_packages_dialog(
        &mut self,
        dialog: &mut PackagesDialog,
    ) -> Result<Option<String>, String> {
        let directory = self
            .config_directory
            .clone()
            .ok_or_else(|| "No configuration folder is loaded.".to_owned())?;
        let packages_path = directory.join("packages.xml");
        match dialog {
            PackagesDialog::Edit(state) => {
                let values = parse_package_dialog(state)?;
                let adding = state.original_id.is_none();
                if adding
                    && self
                        .session
                        .configuration
                        .as_ref()
                        .is_some_and(|configuration| configuration.package(&values.id).is_some())
                {
                    return Err(format!(
                        "Package ID {:?} already exists in packages.xml.",
                        values.id
                    ));
                }
                if adding {
                    add_package(&packages_path, &values)
                        .map_err(|error| format!("Saving packages.xml:\n{error:#}"))?;
                    self.ui.panels.search_mut(PACKAGES_KEY).clear();
                } else {
                    update_package(&packages_path, &values)
                        .map_err(|error| format!("Saving packages.xml:\n{error:#}"))?;
                }
                Ok(self.reload_after_edit(&directory, Some(values.id)))
            }
            PackagesDialog::Delete(state) => {
                let id = state.id.trim().to_owned();
                if let Some(configuration) = self.session.configuration.as_ref() {
                    package_delete_guard(configuration, &id)?;
                }
                remove_package(&packages_path, &id)
                    .map_err(|error| format!("Saving packages.xml:\n{error:#}"))?;
                Ok(self.reload_after_edit(&directory, None))
            }
        }
    }

    fn reload_after_edit(&mut self, directory: &Path, selection: Option<String>) -> Option<String> {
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

fn package_row(configuration: &Configuration, id: &str) -> PackageRow {
    let package = configuration.package(id);
    let description = package
        .and_then(|package| package.description.clone())
        .unwrap_or_default();
    let size = package
        .map(|package| {
            let width = package.body_width();
            let height = package.body_height();
            let units = width.units().map(LengthUnit::short_name).unwrap_or("?");
            format!("{:.2} × {:.2} {units}", width.value(), height.value())
        })
        .unwrap_or_else(|| "-".to_owned());
    let tips = package
        .map(|package| sort_tips(package.compatible_nozzle_tip_ids.clone()))
        .or_else(|| {
            configuration
                .packages()
                .get(id)
                .map(|tips| sort_tips(tips.iter().cloned().collect()))
        })
        .unwrap_or_default();
    PackageRow {
        id: id.to_owned(),
        description,
        size,
        tips,
    }
}

fn used_by_parts(configuration: &Configuration, package_id: &str) -> Vec<String> {
    let mut parts: Vec<String> = configuration
        .parts()
        .iter()
        .filter(|(_, part)| part.package_id == package_id)
        .map(|(id, _)| id.clone())
        .collect();
    parts.sort_unstable();
    parts
}

fn part_validation_messages(
    package_id: &str,
    package_defined: bool,
    height_known: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if package_id.trim().is_empty() {
        warnings.push("No package is assigned.".to_owned());
    } else if !package_defined {
        warnings.push(format!(
            "Package {package_id:?} is not defined in packages.xml."
        ));
    }
    if !height_known {
        warnings.push("Part height is unknown or not positive.".to_owned());
    }
    warnings
}

fn package_validation_messages(catalog_present: bool, tip_count: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    if !catalog_present {
        warnings.push(
            "Only legacy compatible-tip data is loaded; package details are missing from packages.xml."
                .to_owned(),
        );
    }
    if tip_count == 0 {
        warnings.push("No compatible nozzle tips listed.".to_owned());
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::path::PathBuf;

    fn fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest")
    }

    #[test]
    fn part_validation_flags_missing_package_and_unknown_height() {
        let warnings = part_validation_messages("MISSING", false, false);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("MISSING"));
        assert!(warnings[1].contains("height"));
        assert_eq!(part_validation_messages("", false, true).len(), 1);
        assert!(part_validation_messages("R0805", true, true).is_empty());
    }

    #[test]
    fn package_validation_flags_missing_catalog_and_empty_tips() {
        let warnings = package_validation_messages(false, 0);
        assert_eq!(warnings.len(), 2);
        assert_eq!(package_validation_messages(true, 1).len(), 0);
        assert_eq!(package_validation_messages(true, 0).len(), 1);
    }

    #[test]
    fn part_dialog_parses_fields_units_and_validation_errors() {
        let mut state = PartDialogState::new_add(Some("R0805"));
        assert_eq!(state.package_id, "R0805");
        state.id = "  NEW-PART  ".to_owned();
        state.name = "  New part  ".to_owned();
        state.height = "1.5".to_owned();
        state.height_units = unit_index(LengthUnit::Millimeters);
        state.through_board_depth = "250".to_owned();
        state.depth_units = unit_index(LengthUnit::Microns);
        state.speed = "2.5".to_owned();
        state.pick_retry_count = "3".to_owned();
        let values = parse_part_dialog(&state).unwrap();
        assert_eq!(values.id, "NEW-PART");
        assert_eq!(values.name.as_deref(), Some("New part"));
        assert_eq!(values.package_id, "R0805");
        assert_eq!(values.height, Length::new(1.5, LengthUnit::Millimeters));
        assert_eq!(
            values.through_board_depth,
            Length::new(250.0, LengthUnit::Microns)
        );
        assert_eq!(values.speed, 2.5);
        assert_eq!(values.pick_retry_count, 3);

        let edit = PartDialogState::new_edit(&values);
        state = edit;
        state.id = "ignored".to_owned();
        assert_eq!(parse_part_dialog(&state).unwrap().id, "NEW-PART");

        let mut invalid = PartDialogState::new_add(Some("R0805"));
        assert!(parse_part_dialog(&invalid).unwrap_err().contains("ID"));
        invalid.id = "P1".to_owned();
        invalid.speed = "0".to_owned();
        assert!(parse_part_dialog(&invalid).unwrap_err().contains("speed"));
        invalid.speed = "1".to_owned();
        invalid.pick_retry_count = "-1".to_owned();
        assert!(
            parse_part_dialog(&invalid)
                .unwrap_err()
                .contains("Pick retry")
        );
        invalid.pick_retry_count = "0".to_owned();
        invalid.height = "NaN".to_owned();
        assert!(parse_part_dialog(&invalid).unwrap_err().contains("finite"));
        invalid.height = "0".to_owned();
        invalid.height_units = 99;
        assert!(parse_part_dialog(&invalid).unwrap_err().contains("units"));
        invalid.height_units = unit_index(LengthUnit::Millimeters);
        invalid.name = "bad\nname".to_owned();
        assert!(
            parse_part_dialog(&invalid)
                .unwrap_err()
                .contains("control character")
        );
    }

    #[test]
    fn package_dialog_parses_tips_units_and_validation_errors() {
        let mut state = PackageDialogState::new_add();
        state.id = "  NEW-PKG ".to_owned();
        state.description = " New package ".to_owned();
        state.tape_specification = " 12mm ".to_owned();
        state.pick_vacuum_level = "0.5".to_owned();
        state.place_blow_off_level = "0.25".to_owned();
        state.body_width = "2.0".to_owned();
        state.body_height = "1.25".to_owned();
        state.units = unit_index(LengthUnit::Millimeters);
        state.tips = " NT1, \nNT2\n\n".to_owned();
        let values = parse_package_dialog(&state).unwrap();
        assert_eq!(values.id, "NEW-PKG");
        assert_eq!(values.description.as_deref(), Some("New package"));
        assert_eq!(values.tape_specification.as_deref(), Some("12mm"));
        assert_eq!(values.compatible_nozzle_tip_ids, vec!["NT1", "NT2"]);
        assert_eq!(values.body_width, Length::new(2.0, LengthUnit::Millimeters));
        assert_eq!(
            values.body_height,
            Length::new(1.25, LengthUnit::Millimeters)
        );

        let mut edit = PackageDialogState::new_edit(&values);
        assert_eq!(edit.tips, "NT1\nNT2");
        edit.id = "ignored".to_owned();
        assert_eq!(parse_package_dialog(&edit).unwrap().id, "NEW-PKG");

        let mut invalid = PackageDialogState::new_add();
        invalid.id = "PK1".to_owned();
        invalid.tips = "NT1, NT1".to_owned();
        assert!(
            parse_package_dialog(&invalid)
                .unwrap_err()
                .contains("duplicate")
        );
        invalid.tips.clear();
        invalid.body_width = "-1".to_owned();
        assert!(
            parse_package_dialog(&invalid)
                .unwrap_err()
                .contains("negative")
        );
        invalid.body_width = "NaN".to_owned();
        assert!(
            parse_package_dialog(&invalid)
                .unwrap_err()
                .contains("finite")
        );
        invalid.body_width = "0".to_owned();
        invalid.units = 99;
        assert!(
            parse_package_dialog(&invalid)
                .unwrap_err()
                .contains("units")
        );
        invalid.units = unit_index(LengthUnit::Millimeters);
        invalid.description = "bad\u{7}".to_owned();
        assert!(
            parse_package_dialog(&invalid)
                .unwrap_err()
                .contains("control character")
        );
    }

    #[test]
    fn dialog_warnings_and_package_delete_guard_use_current_catalog() {
        let configuration = Configuration::load(fixture_dir()).unwrap();
        let mut values = PartValues::from(configuration.part("R0805-1K").unwrap());
        assert!(part_form_warnings(&values, &configuration).is_empty());
        values.package_id = "MISSING".to_owned();
        values.height = Length::new(0.0, LengthUnit::Millimeters);
        let warnings = part_form_warnings(&values, &configuration);
        assert!(warnings.iter().any(|warning| warning.contains("MISSING")));
        assert!(warnings.iter().any(|warning| warning.contains("height")));

        let package_values = PackageValues::from(configuration.package("R0805").unwrap());
        assert!(package_form_warnings(&package_values).is_empty());
        let mut empty_tips = package_values.clone();
        empty_tips.compatible_nozzle_tip_ids.clear();
        assert_eq!(package_form_warnings(&empty_tips).len(), 1);

        let error = package_delete_guard(&configuration, "R0805").unwrap_err();
        assert!(error.contains("used by part(s)"));
        assert!(error.contains("R0805-1K"));
        assert!(package_delete_guard(&configuration, "R0201").is_err());
        assert!(package_delete_guard(&configuration, "MISSING").is_err());
    }

    #[test]
    fn parsed_forms_round_trip_through_copied_catalog_files() {
        let directory = tempfile::tempdir().unwrap();
        let fixtures = fixture_dir();
        for file in ["machine.xml", "parts.xml", "packages.xml"] {
            fs::copy(fixtures.join(file), directory.path().join(file)).unwrap();
        }
        let configuration = Configuration::load(directory.path()).unwrap();
        let package_ids = sorted_catalog_package_ids(&configuration);
        assert_eq!(package_ids.first().map(String::as_str), Some("R0201"));

        let mut package_state = PackageDialogState::new_add();
        package_state.id = "UI-PKG".to_owned();
        package_state.description = "UI package".to_owned();
        package_state.body_width = "1.5".to_owned();
        package_state.body_height = "0.8".to_owned();
        package_state.units = unit_index(LengthUnit::Millimeters);
        package_state.tips = "NT1\nNT2".to_owned();
        let package = parse_package_dialog(&package_state).unwrap();
        add_package(directory.path().join("packages.xml"), &package).unwrap();
        let configuration = Configuration::load(directory.path()).unwrap();
        assert_eq!(
            PackageValues::from(configuration.package("UI-PKG").unwrap()),
            package
        );

        let mut part_state = PartDialogState::new_add(Some("UI-PKG"));
        part_state.id = "UI-PART".to_owned();
        part_state.name = "UI part".to_owned();
        part_state.height = "0.8".to_owned();
        part_state.height_units = unit_index(LengthUnit::Millimeters);
        part_state.speed = "1.2".to_owned();
        part_state.pick_retry_count = "2".to_owned();
        let part = parse_part_dialog(&part_state).unwrap();
        add_part(directory.path().join("parts.xml"), &part).unwrap();
        let configuration = Configuration::load(directory.path()).unwrap();
        assert_eq!(
            PartValues::from(configuration.part("UI-PART").unwrap()),
            part
        );

        package_state.original_id = Some("UI-PKG".to_owned());
        package_state.id = "UI-PKG".to_owned();
        package_state.description = "Edited UI package".to_owned();
        let package = parse_package_dialog(&package_state).unwrap();
        update_package(directory.path().join("packages.xml"), &package).unwrap();
        part_state.original_id = Some("UI-PART".to_owned());
        part_state.id = "UI-PART".to_owned();
        part_state.name = "Edited UI part".to_owned();
        let part = parse_part_dialog(&part_state).unwrap();
        update_part(directory.path().join("parts.xml"), &part).unwrap();
        let configuration = Configuration::load(directory.path()).unwrap();
        assert_eq!(
            configuration
                .package("UI-PKG")
                .unwrap()
                .description
                .as_deref(),
            Some("Edited UI package")
        );
        assert_eq!(
            configuration.part("UI-PART").unwrap().name.as_deref(),
            Some("Edited UI part")
        );

        remove_part(directory.path().join("parts.xml"), "UI-PART").unwrap();
        remove_package(directory.path().join("packages.xml"), "UI-PKG").unwrap();
        let configuration = Configuration::load(directory.path()).unwrap();
        assert!(configuration.part("UI-PART").is_none());
        assert!(configuration.package("UI-PKG").is_none());
    }
}
