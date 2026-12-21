//! Issues and Solutions and Log panels.

use super::*;

impl Desktop {
    pub(super) fn show_issues_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Issues and Solutions");
            ui.add_space(8.0);
            let has_error = self.error.is_some();
            let warnings: Vec<String> = self
                .configuration
                .as_ref()
                .map(|configuration| configuration.warnings().to_vec())
                .unwrap_or_default();
            if has_error {
                ui.label(
                    RichText::new("Current application error")
                        .strong()
                        .color(AMBER),
                );
                if let Some(error) = &self.error {
                    ui.colored_label(AMBER, error);
                }
                ui.add_space(8.0);
            }
            if !warnings.is_empty() {
                ui.label(
                    RichText::new("Configuration load warnings")
                        .strong()
                        .color(AMBER),
                );
                for warning in &warnings {
                    ui.colored_label(AMBER, warning);
                }
            }
            if !has_error && warnings.is_empty() {
                if self.configuration.is_some() {
                    ui.label(RichText::new("No configuration issues found.").strong());
                } else {
                    show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                }
            }
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "This panel shows real configuration load warnings and current desktop errors. Full Java Issues and Solutions checks are not ported yet.",
                )
                .color(MUTED),
            );
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }

    pub(super) fn show_log_panel(&mut self, ui: &mut egui::Ui, _commands: &mut CommandQueue) {
        {
            ui.heading("Log");
            ui.add_space(8.0);
            ui.label(RichText::new("Current application state").strong());
            match &self.configuration {
                Some(configuration) => {
                    ui.label(format!(
                        "Configuration: {}",
                        configuration.directory().display()
                    ));
                }
                None => {
                    ui.label(RichText::new("No configuration is loaded.").color(MUTED));
                }
            }
            match &self.error {
                Some(error) => ui.colored_label(AMBER, format!("Current error: {error}")),
                None => ui.label(RichText::new("No current application error.").color(MUTED)),
            };
            if let Some(configuration) = &self.configuration {
                ui.add_space(8.0);
                ui.label(format!(
                    "Configuration warnings: {}",
                    configuration.warnings().len()
                ));
                for warning in configuration.warnings() {
                    ui.colored_label(AMBER, warning);
                }
            }
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "File logging is not ported to this desktop panel yet. Only current errors and configuration warnings are shown.",
                )
                .color(MUTED),
            );
        }
    }
}
