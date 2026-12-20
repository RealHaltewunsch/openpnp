use std::path::Path;

use eframe::egui::{self, RichText};
use openpnp::{
    configuration::Configuration,
    geometry::Side,
    model::{HolderKind, LengthUnit, Location, Panel, Placement},
    spi::{
        AxisType, Looking,
        concrete::{ConfigActuator, ConfigCamera, ConfigHead, ConfigMachine},
    },
};

use super::{AMBER, Desktop, MUTED, SURFACE};
#[cfg(feature = "controller")]
use super::{live_run, setup};

/// Top-level sections matching the Java `MainFrame` tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MainPanel {
    #[default]
    Job,
    Panels,
    Boards,
    Parts,
    Packages,
    Vision,
    Feeders,
    MachineSetup,
    IssuesAndSolutions,
    Log,
}

impl MainPanel {
    pub(super) const ALL: [Self; 10] = [
        Self::Job,
        Self::Panels,
        Self::Boards,
        Self::Parts,
        Self::Packages,
        Self::Vision,
        Self::Feeders,
        Self::MachineSetup,
        Self::IssuesAndSolutions,
        Self::Log,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Job => "Job",
            Self::Panels => "Panels",
            Self::Boards => "Boards",
            Self::Parts => "Parts",
            Self::Packages => "Packages",
            Self::Vision => "Vision",
            Self::Feeders => "Feeders",
            Self::MachineSetup => "Machine Setup",
            Self::IssuesAndSolutions => "Issues and Solutions",
            Self::Log => "Log",
        }
    }
}

impl Desktop {
    pub(super) fn show_shell(&mut self, ctx: &egui::Context) {
        self.show_toolbar(ctx);
        self.show_section_tabs(ctx);
        self.show_error(ctx);
        match self.panel {
            MainPanel::Job => self.show_job_panel(ctx),
            MainPanel::Boards => self.show_boards_panel(ctx),
            MainPanel::Panels => self.show_panels_panel(ctx),
            MainPanel::Parts => self.show_parts_panel(ctx),
            MainPanel::Packages => self.show_packages_panel(ctx),
            MainPanel::Vision => self.show_vision_panel(ctx),
            MainPanel::Feeders => self.show_feeders_panel(ctx),
            MainPanel::MachineSetup => self.show_machine_setup_panel(ctx),
            MainPanel::IssuesAndSolutions => self.show_issues_panel(ctx),
            MainPanel::Log => self.show_log_panel(ctx),
        }
    }

    fn show_toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("job_toolbar")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("OpenPnP").size(23.0).strong());
                    ui.separator();
                    ui.menu_button("Job", |ui| {
                        if ui.button("Open job…").clicked() {
                            ui.close_menu();
                            self.select_file();
                        }
                        if ui
                            .add_enabled(!self.edits.is_empty(), egui::Button::new("Save copy…"))
                            .clicked()
                        {
                            ui.close_menu();
                            self.save_copy();
                        }
                        if ui
                            .add_enabled(
                                !self.edits.is_empty(),
                                egui::Button::new("Discard changes"),
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            self.discard_edits();
                        }
                        if ui
                            .add_enabled(self.job.is_some(), egui::Button::new("Simulate…"))
                            .clicked()
                        {
                            ui.close_menu();
                            self.simulate_job(ui.ctx(), false);
                        }
                        #[cfg(feature = "controller")]
                        if ui
                            .button("Recover interrupted job…")
                            .on_hover_text(
                                "Export confirmed placements. The machine reservation stays in place.",
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            self.recover_live_job();
                        }
                        #[cfg(feature = "controller")]
                        if let Some((_, plan)) = &self.job {
                            let enabled = self.edits.is_empty()
                                && !plan.simulated
                                && plan.pending().next().is_some();
                            if ui
                                .add_enabled(enabled, egui::Button::new("Run on machine…"))
                                .clicked()
                            {
                                ui.close_menu();
                                if self.config_directory.is_none() {
                                    self.select_config(ui.ctx());
                                }
                                if let (Some((source, plan)), Some(config)) =
                                    (&self.job, &self.config_directory)
                                {
                                    self.live_run = Some(live_run::LiveRun::new(
                                        source.clone(),
                                        config.clone(),
                                        plan.clone(),
                                        self.serial_port.trim().to_owned(),
                                    ));
                                }
                            }
                        }
                        if ui
                            .add_enabled(
                                self.job.is_some(),
                                egui::Button::new("Simulate with measured fiducials…"),
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            self.simulate_job(ui.ctx(), true);
                        }
                    });
                    ui.menu_button("Machine", |ui| {
                        if let Some(directory) = &self.config_directory {
                            ui.label(directory.display().to_string());
                        }
                        if ui.button("Select configuration folder…").clicked() {
                            ui.close_menu();
                            self.select_config(ui.ctx());
                        }
                        #[cfg(feature = "controller")]
                        if let Some(directory) = &self.config_directory {
                            ui.label("Serial port override");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.serial_port)
                                    .hint_text("Use configured connection"),
                            );
                            if ui.button("Machine setup…").clicked() {
                                ui.close_menu();
                                self.setup_jog = Some(setup::SetupJog::new(
                                    directory.clone(),
                                    self.serial_port.trim().to_owned(),
                                ));
                            }
                        }
                    });
                    if ui.button("Camera…").clicked() {
                        self.camera.open();
                        if let Some(path) = self
                            .configuration
                            .as_ref()
                            .map(Configuration::machine_xml_path)
                        {
                            self.camera.load_default_profiles(ui.ctx(), path);
                        }
                    }
                    if let Some((path, job)) = &self.job {
                        ui.separator();
                        ui.label(
                            RichText::new(
                                path.file_name()
                                    .unwrap_or(path.as_os_str())
                                    .to_string_lossy(),
                            )
                            .strong(),
                        )
                        .on_hover_text(path.display().to_string());
                        if !self.edits.is_empty() {
                            ui.label(
                                RichText::new(format!("{} unsaved", self.edits.len())).color(AMBER),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} boards  ·  {} pending  ·  {} fiducials",
                                    job.board_count,
                                    job.pending().count(),
                                    job.fiducials.len()
                                ))
                                .color(MUTED),
                            );
                        });
                    }
                });
            });
    }

    fn show_section_tabs(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("main_sections")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(8))
            .show(ctx, |ui| {
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for panel in MainPanel::ALL {
                                if ui
                                    .selectable_label(self.panel == panel, panel.label())
                                    .clicked()
                                {
                                    self.panel = panel;
                                }
                            }
                        });
                    });
            });
    }

    fn show_error(&mut self, ctx: &egui::Context) {
        let Some(error) = &self.error else {
            return;
        };
        let dismiss = egui::TopBottomPanel::top("job_error")
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let dismiss = ui.button("Dismiss").clicked();
                    ui.label(RichText::new(error).color(AMBER));
                    dismiss
                })
                .inner
            })
            .inner;
        if dismiss {
            self.error = None;
        }
    }

    fn show_machine_setup_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Machine Setup");
            ui.add_space(8.0);
            #[cfg(feature = "controller")]
            {
                if let Some(directory) = self.config_directory.clone() {
                    ui.label(format!("Configuration: {}", directory.display()));
                    if ui.button("Open machine setup…").clicked() {
                        self.setup_jog = Some(setup::SetupJog::new(
                            directory,
                            self.serial_port.trim().to_owned(),
                        ));
                    }
                    ui.small(
                        "Safe-Z jog, visual homing, fiducial measurement and passive tip change are available in the setup window.",
                    );
                } else {
                    ui.label("No configuration folder selected.");
                    if ui.button("Select configuration folder…").clicked() {
                        select_config = true;
                    }
                }
            }
            #[cfg(not(feature = "controller"))]
            {
                ui.label(
                    "Machine setup actions are not available in this build because the controller feature is disabled.",
                );
            }
            ui.add_space(12.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            let machine = ConfigMachine::from_configuration(configuration);
            egui::ScrollArea::both().show(ui, |ui| {
                show_configured_machine(ui, &machine);
            });
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "Component wizards and editing are not ported to Rust yet. This view is read-only.",
                )
                .color(MUTED),
            );
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_boards_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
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
                        let title = format!(
                            "{} ({})",
                            reference.name.as_deref().unwrap_or(&reference.reference),
                            reference.reference
                        );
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
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_panels_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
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
                        let title = format!(
                            "{} ({})",
                            reference.name.as_deref().unwrap_or(&reference.reference),
                            reference.reference
                        );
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
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_parts_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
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
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_packages_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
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
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_vision_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        let mut open_camera = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Vision");
            ui.add_space(8.0);
            if ui.button("Open camera window…").clicked() {
                open_camera = true;
            }
            ui.small("The camera window contains the existing camera preview and fiducial measurement tools.");
            ui.add_space(12.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} vision setting(s) in vision-settings.xml",
                configuration.vision_settings().len()
            ));
            if configuration.vision_settings().is_empty() {
                ui.label(
                    RichText::new("No vision settings are defined in vision-settings.xml.").color(MUTED),
                );
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("vision_settings_table")
                        .striped(true)
                        .num_columns(4)
                        .show(ui, |ui| {
                            ui.label(RichText::new("ID").strong());
                            ui.label(RichText::new("Name").strong());
                            ui.label(RichText::new("Enabled").strong());
                            ui.label(RichText::new("Class").strong());
                            ui.end_row();
                            for settings in configuration.vision_settings() {
                                ui.label(&settings.id);
                                ui.label(settings.name.as_deref().unwrap_or("-"));
                                ui.label(if settings.enabled { "yes" } else { "no" });
                                ui.label(settings.class_name.as_deref().unwrap_or("-"));
                                ui.end_row();
                            }
                        });
                });
            }
            show_warnings(ui, configuration);
            ui.add_space(8.0);
            ui.label(
                RichText::new("Vision pipeline editing and bottom-vision settings are not ported to Rust yet.")
                    .color(MUTED),
            );
        });
        if select_config {
            self.select_config(ctx);
        }
        if open_camera {
            self.camera.open();
            if let Some(path) = self
                .configuration
                .as_ref()
                .map(Configuration::machine_xml_path)
            {
                self.camera.load_default_profiles(ctx, path);
            }
        }
    }

    fn show_feeders_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Feeders");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            let feeders = sorted_feeders(configuration);
            ui.label(format!("{} enabled feeder(s)", feeders.len()));
            if feeders.is_empty() {
                ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("feeders_table")
                        .striped(true)
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(RichText::new("Feeder ID").strong());
                            ui.label(RichText::new("Part ID").strong());
                            ui.end_row();
                            for (feeder_id, part_id) in feeders {
                                ui.label(feeder_id);
                                ui.label(part_id);
                                ui.end_row();
                            }
                        });
                });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("Feeder configuration and editing are not ported to Rust yet.")
                    .color(MUTED),
            );
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_issues_panel(&mut self, ctx: &egui::Context) {
        let mut select_config = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Issues and Solutions");
            ui.add_space(8.0);
            let has_error = self.error.is_some();
            let warnings: Vec<String> = self
                .configuration
                .as_ref()
                .map(|configuration| configuration.warnings().to_vec())
                .unwrap_or_default();
            if has_error {
                ui.label(RichText::new("Current application error").strong().color(AMBER));
                if let Some(error) = &self.error {
                    ui.colored_label(AMBER, error);
                }
                ui.add_space(8.0);
            }
            if !warnings.is_empty() {
                ui.label(RichText::new("Configuration load warnings").strong().color(AMBER));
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
        });
        if select_config {
            self.select_config(ctx);
        }
    }

    fn show_log_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Log");
            ui.add_space(8.0);
            ui.label(RichText::new("Current application state").strong());
            match &self.configuration {
                Some(configuration) => {
                    ui.label(format!("Configuration: {}", configuration.directory().display()));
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
        });
    }
}

/// Enabled feeders as `(feeder_id, part_id)`, sorted by feeder ID.
fn sorted_feeders(configuration: &Configuration) -> Vec<(&str, &str)> {
    let mut feeders: Vec<_> = configuration
        .feeder_ids()
        .map(|(part_id, feeder_id)| (feeder_id, part_id))
        .collect();
    feeders.sort_unstable_by(|left, right| left.0.cmp(right.0));
    feeders
}

fn show_configured_machine(ui: &mut egui::Ui, machine: &ConfigMachine) {
    ui.heading("Machine structure");
    ui.small(format!(
        "Machine: {} ({}){}",
        machine.configured_name(),
        machine.configured_id(),
        machine
            .configured_class_name()
            .map(|class_name| format!(" · {class_name}"))
            .unwrap_or_default()
    ));
    ui.add_space(8.0);

    ui.label(RichText::new("Drivers").strong());
    if machine.configured_drivers().is_empty() {
        ui.label(RichText::new("No drivers are configured.").color(MUTED));
    } else {
        egui::Grid::new("structure_drivers")
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                ui.label(RichText::new("ID").strong());
                ui.label(RichText::new("Name").strong());
                ui.label(RichText::new("Class").strong());
                ui.label(RichText::new("Communications").strong());
                ui.end_row();
                for driver in machine.configured_drivers() {
                    ui.label(driver.configured_id());
                    ui.label(driver.configured_name());
                    ui.label(or_dash(driver.configured_class_name()));
                    ui.label(or_dash(driver.communications()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(10.0);

    ui.label(RichText::new("Axes").strong());
    if machine.configured_axes().is_empty() {
        ui.label(RichText::new("No axes are configured.").color(MUTED));
    } else {
        egui::Grid::new("structure_axes")
            .striped(true)
            .num_columns(7)
            .show(ui, |ui| {
                for header in [
                    "ID",
                    "Name",
                    "Type",
                    "Letter",
                    "Driver",
                    "Input axis",
                    "Class",
                ] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for axis in machine.configured_axes() {
                    ui.label(axis.configured_id());
                    ui.label(axis.configured_name());
                    ui.label(axis_type_label(axis.configured_axis_type()));
                    ui.label(or_dash(axis.configured_letter()));
                    ui.label(or_dash(axis.driver_id()));
                    ui.label(or_dash(axis.configured_input_axis_id()));
                    ui.label(or_dash(axis.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(10.0);

    ui.label(RichText::new("Heads").strong());
    if machine.configured_heads().is_empty() {
        ui.label(RichText::new("No heads are configured.").color(MUTED));
    } else {
        for (index, head) in machine.configured_heads().iter().enumerate() {
            ui.push_id(("machine_head", index), |ui| {
                let title = format!(
                    "Head {} ({}){}",
                    head.configured_name(),
                    head.configured_id(),
                    head.configured_class_name()
                        .map(|class_name| format!(" - {class_name}"))
                        .unwrap_or_default()
                );
                egui::CollapsingHeader::new(title)
                    .default_open(true)
                    .show(ui, |ui| {
                        show_head_nozzles(ui, index, head);
                        show_cameras(
                            ui,
                            &format!("head_cameras_{index}"),
                            head.configured_cameras(),
                        );
                        show_actuators(
                            ui,
                            &format!("head_actuators_{index}"),
                            head.configured_actuators(),
                        );
                    });
            });
        }
    }
    ui.add_space(10.0);

    show_cameras(ui, "machine_cameras", machine.configured_cameras());
    ui.add_space(10.0);
    show_actuators(ui, "machine_actuators", machine.configured_actuators());
    ui.add_space(10.0);
    show_feeder_summary(ui, machine);
}

fn show_head_nozzles(ui: &mut egui::Ui, index: usize, head: &ConfigHead) {
    ui.label(RichText::new("Nozzles").strong());
    if head.configured_nozzles().is_empty() {
        ui.label(RichText::new("No nozzles are configured on this head.").color(MUTED));
    } else {
        egui::Grid::new(format!("head_nozzles_{index}"))
            .striped(true)
            .num_columns(6)
            .show(ui, |ui| {
                for header in [
                    "ID",
                    "Name",
                    "Class",
                    "Loaded tip",
                    "Changer",
                    "Compatible tips",
                ] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for nozzle in head.configured_nozzles() {
                    ui.label(nozzle.configured_id());
                    ui.label(nozzle.configured_name());
                    ui.label(or_dash(nozzle.configured_class_name()));
                    ui.label(or_dash(nozzle.configured_loaded_tip()));
                    ui.label(if nozzle.changer_enabled() {
                        "yes"
                    } else {
                        "no"
                    });
                    ui.label(if nozzle.compatible_tip_ids().is_empty() {
                        "-".to_owned()
                    } else {
                        nozzle.compatible_tip_ids().join(", ")
                    });
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_cameras(ui: &mut egui::Ui, id: &str, cameras: &[ConfigCamera]) {
    ui.label(RichText::new("Cameras").strong());
    if cameras.is_empty() {
        ui.label(RichText::new("No cameras are configured here.").color(MUTED));
    } else {
        egui::Grid::new(id)
            .striped(true)
            .num_columns(6)
            .show(ui, |ui| {
                for header in ["ID", "Name", "Looking", "Width", "Height", "Class"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for camera in cameras {
                    ui.label(camera.configured_id());
                    ui.label(camera.configured_name());
                    ui.label(looking_label(camera.configured_looking()));
                    ui.label(camera.configured_width().to_string());
                    ui.label(camera.configured_height().to_string());
                    ui.label(or_dash(camera.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_actuators(ui: &mut egui::Ui, id: &str, actuators: &[ConfigActuator]) {
    ui.label(RichText::new("Actuators").strong());
    if actuators.is_empty() {
        ui.label(RichText::new("No actuators are configured here.").color(MUTED));
    } else {
        egui::Grid::new(id)
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                for header in ["ID", "Name", "Driver", "Class"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for actuator in actuators {
                    ui.label(actuator.configured_id());
                    ui.label(actuator.configured_name());
                    ui.label(or_dash(actuator.configured_driver_id()));
                    ui.label(or_dash(actuator.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_feeder_summary(ui: &mut egui::Ui, machine: &ConfigMachine) {
    ui.label(RichText::new("Feeders").strong());
    if machine.configured_feeders().is_empty() {
        ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
    } else {
        egui::Grid::new("structure_feeders")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                for header in ["ID", "Name", "Part"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for feeder in machine.configured_feeders() {
                    ui.label(feeder.configured_id());
                    ui.label(feeder.configured_name());
                    ui.label(or_dash(feeder.configured_part_id()));
                    ui.end_row();
                }
            });
    }
}

fn axis_type_label(axis_type: AxisType) -> &'static str {
    match axis_type {
        AxisType::X => "X",
        AxisType::Y => "Y",
        AxisType::Z => "Z",
        AxisType::Rotation => "Rotation",
    }
}

fn looking_label(looking: Looking) -> &'static str {
    match looking {
        Looking::Up => "Up",
        Looking::Down => "Down",
    }
}

fn or_dash(value: Option<&str>) -> &str {
    value.unwrap_or("-")
}

fn show_no_configuration(ui: &mut egui::Ui, directory: Option<&Path>, select_config: &mut bool) {
    ui.label(RichText::new("No configuration is loaded.").color(MUTED));
    if let Some(directory) = directory {
        ui.small(directory.display().to_string());
    }
    if ui.button("Select configuration folder…").clicked() {
        *select_config = true;
    }
}

fn show_warnings(ui: &mut egui::Ui, configuration: &Configuration) {
    if configuration.warnings().is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(RichText::new("Load warnings").strong().color(AMBER));
    for warning in configuration.warnings() {
        ui.colored_label(AMBER, warning);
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
        ui.label(format!("Reference: {reference}"));
        ui.label(format!("Path: {}", path.display()))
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
        ui.label(format!("Reference: {reference}"));
        ui.label(format!("Path: {}", path.display()))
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

fn format_dimensions(location: Location) -> String {
    let units = location.units().map(LengthUnit::short_name).unwrap_or("?");
    let saved = format!("{:.3} × {:.3} {units}", location.x(), location.y());
    match location.to_pose() {
        Ok(pose) if location.units() != Some(LengthUnit::Millimeters) => {
            format!("{saved} ({:.3} × {:.3} mm)", pose.x_mm, pose.y_mm)
        }
        Ok(_) => saved,
        Err(_) => format!("{saved} (cannot convert)"),
    }
}

fn format_model_location(location: Location) -> String {
    match location.to_pose() {
        Ok(pose) => format!("{:.3}, {:.3} mm", pose.x_mm, pose.y_mm),
        Err(_) => format!(
            "{:.3}, {:.3} {}",
            location.x(),
            location.y(),
            location.units().map(LengthUnit::short_name).unwrap_or("?")
        ),
    }
}

fn legacy_panel_summary(panel: &Panel) -> Option<String> {
    let has_legacy_field = panel.legacy_id.is_some()
        || panel.legacy_columns.is_some()
        || panel.legacy_rows.is_some()
        || panel.x_gap.is_some()
        || panel.y_gap.is_some()
        || panel.legacy_part_id.is_some()
        || panel.check_fids.is_some();
    if !has_legacy_field {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(id) = &panel.legacy_id {
        parts.push(format!("legacy ID {id}"));
    }
    if panel.legacy_columns.is_some() || panel.legacy_rows.is_some() {
        parts.push(format!(
            "array {} row(s) × {} column(s)",
            panel
                .legacy_rows
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            panel
                .legacy_columns
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_owned())
        ));
    }
    if panel.x_gap.is_some() || panel.y_gap.is_some() {
        parts.push(format!(
            "gaps X {}, Y {}",
            format_optional_length(panel.x_gap),
            format_optional_length(panel.y_gap)
        ));
    }
    if let Some(part_id) = &panel.legacy_part_id {
        parts.push(format!("legacy part {part_id}"));
    }
    if let Some(check_fids) = panel.check_fids {
        parts.push(format!(
            "check fiducials: {}",
            if check_fids { "yes" } else { "no" }
        ));
    }
    Some(format!("Legacy data: {}", parts.join("; ")))
}

fn format_optional_length(length: Option<openpnp::model::Length>) -> String {
    match length {
        Some(length) => length.to_string(),
        None => "-".to_owned(),
    }
}

fn side_label(side: Side) -> &'static str {
    match side {
        Side::Top => "Top",
        Side::Bottom => "Bottom",
    }
}

fn holder_kind_label(kind: HolderKind) -> &'static str {
    match kind {
        HolderKind::Board => "Board",
        HolderKind::Panel => "Panel",
    }
}

#[cfg(test)]
mod tests {
    use super::{MainPanel, format_dimensions, format_model_location, sorted_feeders};
    use openpnp::configuration::Configuration;
    use openpnp::model::{LengthUnit, Location};
    use std::path::Path;

    #[test]
    fn lists_enabled_feeders_sorted_by_id_with_part_ids() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let feeders = sorted_feeders(&configuration);
        assert!(!feeders.is_empty());
        assert!(feeders.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert!(feeders.contains(&("f0805-1k", "R0805-1K")));
    }

    #[test]
    fn exposes_mainframe_sections_in_order() {
        assert_eq!(
            MainPanel::ALL.map(MainPanel::label),
            [
                "Job",
                "Panels",
                "Boards",
                "Parts",
                "Packages",
                "Vision",
                "Feeders",
                "Machine Setup",
                "Issues and Solutions",
                "Log",
            ]
        );
        assert_eq!(MainPanel::default(), MainPanel::Job);
    }

    #[test]
    fn formats_model_locations_and_dimensions_without_panicking() {
        let inches = Location::new(LengthUnit::Inches, 1.0, 2.0, 0.0, 0.0);
        let dimensions = format_dimensions(inches);
        assert!(dimensions.contains("1.000 × 2.000 \""));
        assert!(dimensions.contains("25.400 × 50.800 mm"));

        let placement = format_model_location(inches);
        assert_eq!(placement, "25.400, 50.800 mm");

        let no_units = Location::from_optional_units(None, 3.0, 4.0, 0.0, 0.0);
        assert!(format_dimensions(no_units).contains("cannot convert"));
        assert_eq!(format_model_location(no_units), "3.000, 4.000 ?");
    }
}
