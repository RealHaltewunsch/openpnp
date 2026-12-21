//! Boards and Panels display panels.

use super::*;

impl Desktop {
    pub(super) fn show_boards_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Boards");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} board reference(s) in boards.xml",
                configuration.boards().len()
            ));
            if configuration.boards().is_empty() {
                ui.label(RichText::new("No boards are listed in boards.xml.").color(MUTED));
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    for (index, reference) in configuration.boards().iter().enumerate() {
                        let board = &reference.board;
                        let title =
                            reference_title(reference.name.as_deref(), &reference.reference);
                        ui.push_id(("board_model", index), |ui| {
                            egui::CollapsingHeader::new(title)
                                .default_open(true)
                                .show(ui, |ui| {
                                    show_board_model(
                                        ui,
                                        index,
                                        board,
                                        reference.class_name.as_deref(),
                                        Some((&reference.reference, &reference.path)),
                                    );
                                });
                        });
                    }
                });
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }

    pub(super) fn show_panels_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Panels");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} panel reference(s) in panels.xml",
                configuration.panels().len()
            ));
            if configuration.panels().is_empty() {
                ui.label(RichText::new("No panels are listed in panels.xml.").color(MUTED));
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    for (index, reference) in configuration.panels().iter().enumerate() {
                        let panel = &reference.panel;
                        let title =
                            reference_title(reference.name.as_deref(), &reference.reference);
                        ui.push_id(("panel_model", index), |ui| {
                            egui::CollapsingHeader::new(title)
                                .default_open(true)
                                .show(ui, |ui| {
                                    show_panel_details(
                                        ui,
                                        configuration,
                                        index,
                                        panel,
                                        reference.class_name.as_deref(),
                                        Some((&reference.reference, &reference.path)),
                                    );
                                });
                        });
                    }
                });
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }
}

fn reference_title(name: Option<&str>, reference: &str) -> String {
    let file_name = reference.rsplit(['/', '\\']).next().unwrap_or(reference);
    match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) if name != file_name => format!("{name} ({file_name})"),
        Some(name) => name.to_owned(),
        None => file_name.to_owned(),
    }
}

fn show_board_model(
    ui: &mut egui::Ui,
    index: usize,
    board: &openpnp::model::Board,
    class_name: Option<&str>,
    reference: Option<(&str, &Path)>,
) {
    if let Some((reference, path)) = reference {
        ui.add(egui::Label::new(format!("Reference: {reference}")).truncate())
            .on_hover_text(reference.to_owned());
        ui.add(egui::Label::new(format!("Path: {}", path.display())).truncate())
            .on_hover_text(path.display().to_string());
    }
    ui.label(format!("Class: {}", or_dash(class_name)));
    if let Some(version) = board.version {
        ui.label(format!("Version: {version}"));
    }
    ui.label(format!(
        "Dimensions: {}",
        format_dimensions(board.dimensions)
    ));
    let fiducials = board.fiducials().count();
    let placements = board.placements.len() - fiducials;
    ui.label(format!(
        "{placements} placement(s), {fiducials} fiducial(s)"
    ));
    show_placements(ui, &format!("board_placements_{index}"), &board.placements);
}

fn show_panel_details(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    index: usize,
    panel: &Panel,
    class_name: Option<&str>,
    reference: Option<(&str, &Path)>,
) {
    if let Some((reference, path)) = reference {
        ui.add(egui::Label::new(format!("Reference: {reference}")).truncate())
            .on_hover_text(reference.to_owned());
        ui.add(egui::Label::new(format!("Path: {}", path.display())).truncate())
            .on_hover_text(path.display().to_string());
    }
    ui.label(format!("Class: {}", or_dash(class_name)));
    if let Some(version) = panel.version {
        ui.label(format!("Version: {version}"));
    }
    ui.label(format!(
        "Dimensions: {}",
        format_dimensions(panel.dimensions)
    ));
    let fiducials = panel.fiducials().count();
    let placements = panel.placements.len() - fiducials;
    ui.label(format!(
        "{placements} placement(s), {fiducials} fiducial(s), {} pseudo-placement ID(s)",
        panel.pseudo_placement_ids.len()
    ));
    if let Some(legacy) = legacy_panel_summary(panel) {
        ui.label(legacy);
    }

    ui.add_space(6.0);
    ui.label(RichText::new("Child locations").strong());
    if panel.children.is_empty() {
        ui.label(RichText::new("No child board or panel locations.").color(MUTED));
    } else {
        egui::Grid::new(format!("panel_children_{index}"))
            .striped(true)
            .num_columns(6)
            .show(ui, |ui| {
                for header in ["ID", "Kind", "File", "Side", "Enabled", "Location"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for child in &panel.children {
                    ui.label(&child.id);
                    ui.label(holder_kind_label(child.kind));
                    ui.label(&child.file_name);
                    ui.label(side_label(child.side));
                    ui.label(if child.locally_enabled { "yes" } else { "no" });
                    ui.label(format_model_location(child.location));
                    ui.end_row();
                }
            });
    }

    if !panel.pseudo_placement_ids.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("Pseudo-placement IDs").strong());
        ui.label(panel.pseudo_placement_ids.join(", "));
    }

    let mut child_references = Vec::new();
    for child in &panel.children {
        if let Some(board) = configuration.board(&child.file_name) {
            child_references.push((child.id.clone(), format!("Board: {}", board.reference)));
        }
    }
    if !child_references.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("Catalog references").strong());
        for (child_id, text) in child_references {
            ui.label(format!("{child_id}: {text}"));
        }
    }

    ui.add_space(6.0);
    show_placements(ui, &format!("panel_placements_{index}"), &panel.placements);
}

fn show_placements(ui: &mut egui::Ui, id: &str, placements: &[Placement]) {
    ui.add_space(6.0);
    ui.label(RichText::new("Placements").strong());
    if placements.is_empty() {
        ui.label(RichText::new("No placements or fiducials.").color(MUTED));
        return;
    }
    egui::Grid::new(id)
        .striped(true)
        .num_columns(6)
        .show(ui, |ui| {
            for header in ["ID", "Part", "Side", "Type", "Enabled", "Location"] {
                ui.label(RichText::new(header).strong());
            }
            ui.end_row();
            for placement in placements {
                ui.label(&placement.id);
                ui.label(or_dash(placement.part_id.as_deref()));
                ui.label(side_label(placement.side));
                ui.label(if placement.is_fiducial() {
                    "Fiducial"
                } else {
                    "Placement"
                });
                ui.label(if placement.enabled { "yes" } else { "no" });
                ui.label(format_model_location(placement.location));
                ui.end_row();
            }
        });
}
