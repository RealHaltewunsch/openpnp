//! Shared read-only UI helpers used by desktop shell panels.

use super::*;

pub(super) fn show_no_configuration(
    ui: &mut egui::Ui,
    directory: Option<&Path>,
    select_config: &mut bool,
) {
    ui.label(RichText::new("No configuration is loaded.").color(MUTED));
    if let Some(directory) = directory {
        ui.small(directory.display().to_string());
    }
    if ui.button("Select configuration folder…").clicked() {
        *select_config = true;
    }
}

pub(super) fn show_warnings(ui: &mut egui::Ui, configuration: &Configuration) {
    if configuration.warnings().is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(RichText::new("Load warnings").strong().color(AMBER));
    for warning in configuration.warnings() {
        ui.colored_label(AMBER, warning);
    }
}
