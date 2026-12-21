//! Parts and Packages display panels.

use super::*;

impl Desktop {
    pub(super) fn show_parts_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Parts");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} part(s) in parts.xml",
                configuration.parts().len()
            ));
            if configuration.parts().is_empty() {
                ui.label(RichText::new("No parts are defined in parts.xml.").color(MUTED));
            } else {
                let mut parts: Vec<_> = configuration.parts().iter().collect();
                parts.sort_by(|left, right| left.0.cmp(right.0));
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("parts_table")
                        .striped(true)
                        .num_columns(3)
                        .show(ui, |ui| {
                            ui.label(RichText::new("ID").strong());
                            ui.label(RichText::new("Package").strong());
                            ui.label(RichText::new("Height").strong());
                            ui.end_row();
                            for (id, part) in parts {
                                ui.label(id);
                                ui.label(&part.package_id);
                                ui.label(match part.height_mm {
                                    Some(height) => format!("{height:.3} mm"),
                                    None => "unknown".to_owned(),
                                });
                                ui.end_row();
                            }
                        });
                });
            }
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }

    pub(super) fn show_packages_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Packages");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} package(s) in packages.xml",
                configuration.packages().len()
            ));
            if configuration.packages().is_empty() {
                ui.label(RichText::new("No packages are defined in packages.xml.").color(MUTED));
            } else {
                let mut packages: Vec<_> = configuration.packages().iter().collect();
                packages.sort_by(|left, right| left.0.cmp(right.0));
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("packages_table")
                        .striped(true)
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(RichText::new("ID").strong());
                            ui.label(RichText::new("Compatible nozzle tips").strong());
                            ui.end_row();
                            for (id, tips) in packages {
                                let mut tips: Vec<_> = tips.iter().map(String::as_str).collect();
                                tips.sort_unstable();
                                ui.label(id);
                                ui.label(if tips.is_empty() {
                                    "-".to_owned()
                                } else {
                                    tips.join(", ")
                                });
                                ui.end_row();
                            }
                        });
                });
            }
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }
}
