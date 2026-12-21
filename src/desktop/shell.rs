use std::{collections::HashMap, fs, path::Path};

use eframe::egui::{self, RichText};
use openpnp::{
    configuration::Configuration,
    geometry::Side,
    model::{
        AxisKind, BackgroundCalibrationMethod, CameraLooking, CameraSettleMethod,
        FocusSensingMethod, HolderKind, LengthUnit, Location, NozzleRotationMode, NozzleTip, Panel,
        Placement, RecalibrationTrigger, ReferenceActuator, ReferenceAxis, ReferenceCamera,
        ReferenceDriver, ReferenceHead, ReferenceNozzle, RunoutCompensationAlgorithm,
        VacuumMeasurementMethod, VisionCalibration, VisionCalibrationTrigger, VisionSettings,
        VisionSettingsKind, ZCalibrationTrigger,
    },
    spi::{
        AxisType, Looking,
        concrete::{ConfigActuator, ConfigCamera, ConfigFeeder, ConfigHead, ConfigMachine},
    },
    vision::pipeline::{self, StageExecutionSupport},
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
                show_configured_machine(ui, &machine, configuration);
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
            ui.small(format!("Stage catalog: {}", vision_catalog_summary()));
            if configuration.vision_settings().is_empty() {
                ui.label(
                    RichText::new("No vision settings are defined in vision-settings.xml.").color(MUTED),
                );
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("vision_settings_table")
                        .striped(true)
                        .num_columns(6)
                        .show(ui, |ui| {
                            for header in [
                                "ID",
                                "Name",
                                "Enabled",
                                "Kind",
                                "Class",
                                "Pipeline stages",
                            ] {
                                ui.label(RichText::new(header).strong());
                            }
                            ui.end_row();
                            for settings in configuration.vision_settings() {
                                ui.label(&settings.id);
                                ui.label(settings.name.as_deref().unwrap_or("-"));
                                ui.label(if settings.enabled { "yes" } else { "no" });
                                ui.label(vision_settings_kind_label(&settings.kind));
                                ui.label(settings.class_name.as_deref().unwrap_or("-"));
                                ui.label(vision_stage_count(settings).to_string());
                                ui.end_row();
                            }
                        });
                });
                ui.add_space(8.0);
                for (index, settings) in configuration.vision_settings().iter().enumerate() {
                    ui.push_id(("vision_settings_details", index), |ui| {
                        let title = format!(
                            "{} — {} stage(s), {} parameter assignment(s)",
                            settings.id,
                            vision_stage_count(settings),
                            settings.pipeline_parameter_assignments.len()
                        );
                        egui::CollapsingHeader::new(title)
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.label(format_vision_pipeline_summary(settings));
                                if let Some(pipeline) = &settings.pipeline {
                                    ui.label(format_vision_pipeline_validation(pipeline));
                                }
                                match &settings.pipeline {
                                    None => {
                                        ui.label(
                                            RichText::new("No pipeline is saved for this setting.")
                                                .color(MUTED),
                                        );
                                    }
                                    Some(pipeline) if pipeline.stages.is_empty() => {
                                        ui.label(
                                            RichText::new("The saved pipeline has no stages.")
                                                .color(MUTED),
                                        );
                                    }
                                    Some(pipeline) => {
                                        egui::Grid::new(format!(
                                            "vision_pipeline_stages_{index}"
                                        ))
                                        .striped(true)
                                        .num_columns(7)
                                        .show(ui, |ui| {
                                            for header in [
                                                "#",
                                                "Stage name",
                                                "Enabled",
                                                "Class",
                                                "Catalog",
                                                "Execution",
                                                "Properties",
                                            ] {
                                                ui.label(RichText::new(header).strong());
                                            }
                                            ui.end_row();
                                            for (stage_index, stage) in
                                                pipeline.stages.iter().enumerate()
                                            {
                                                let (known, execution) =
                                                    vision_stage_catalog_status(stage);
                                                ui.label(stage_index.to_string());
                                                ui.label(&stage.name);
                                                ui.label(if stage.enabled {
                                                    "yes"
                                                } else {
                                                    "no"
                                                });
                                                ui.label(&stage.class_name);
                                                ui.label(known);
                                                ui.label(execution);
                                                ui.label(stage.properties.len().to_string());
                                                ui.end_row();
                                            }
                                        });
                                    }
                                }
                            });
                    });
                }
            }
            show_warnings(ui, configuration);
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Saved vision pipelines are shown read-only. Pipeline editing, OpenCV execution and bottom-vision calibration are not ported to Rust yet.",
                )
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
            let machine = ConfigMachine::from_configuration(configuration);
            let feeders = sorted_configured_feeders(&machine);
            ui.label(format!("{} enabled feeder(s)", feeders.len()));
            if feeders.is_empty() {
                ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("feeders_table")
                        .striped(true)
                        .num_columns(6)
                        .show(ui, |ui| {
                            for header in [
                                "Feeder ID",
                                "Name",
                                "Part ID",
                                "Enabled",
                                "Feed retries",
                                "Pick retries",
                            ] {
                                ui.label(RichText::new(header).strong());
                            }
                            ui.end_row();
                            for feeder in feeders {
                                ui.label(feeder.configured_id());
                                ui.label(feeder.configured_name());
                                ui.label(or_dash(feeder.configured_part_id()));
                                ui.label(if feeder.configured_enabled() {
                                    "yes"
                                } else {
                                    "no"
                                });
                                ui.label(feeder.feed_retry_count().to_string());
                                ui.label(feeder.pick_retry_count().to_string());
                                ui.end_row();
                            }
                        });
                });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Feeder configuration is shown read-only. Feeder editing and live feeding are not ported to Rust yet.",
                )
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

/// Configured enabled feeders sorted by feeder ID.
fn sorted_configured_feeders(machine: &ConfigMachine) -> Vec<&ConfigFeeder> {
    let mut feeders: Vec<_> = machine.configured_feeders().iter().collect();
    feeders.sort_unstable_by(|left, right| left.configured_id().cmp(right.configured_id()));
    feeders
}

/// Configured nozzle tips sorted by tip ID.
fn sorted_nozzle_tips(configuration: &Configuration) -> Vec<&NozzleTip> {
    let mut tips: Vec<_> = configuration.nozzle_tips().values().collect();
    tips.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    tips
}

/// Configured reference nozzles sorted by nozzle ID.
fn sorted_reference_nozzles(configuration: &Configuration) -> Vec<&ReferenceNozzle> {
    let mut nozzles: Vec<_> = configuration.reference_nozzles().values().collect();
    nozzles.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    nozzles
}

/// Configured reference cameras sorted by camera ID.
fn sorted_reference_cameras(configuration: &Configuration) -> Vec<&ReferenceCamera> {
    let mut cameras: Vec<_> = configuration.reference_cameras().values().collect();
    cameras.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    cameras
}

/// Configured reference heads sorted by head ID.
fn sorted_reference_heads(configuration: &Configuration) -> Vec<&ReferenceHead> {
    let mut heads: Vec<_> = configuration.reference_heads().values().collect();
    heads.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    heads
}

/// Configured reference actuators sorted by actuator ID.
fn sorted_reference_actuators(configuration: &Configuration) -> Vec<&ReferenceActuator> {
    let mut actuators: Vec<_> = configuration.reference_actuators().values().collect();
    actuators.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    actuators
}

/// Configured reference drivers sorted by driver ID.
fn sorted_reference_drivers(configuration: &Configuration) -> Vec<&ReferenceDriver> {
    let mut drivers: Vec<_> = configuration.reference_drivers().values().collect();
    drivers.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    drivers
}

/// Configured reference axes sorted by axis ID.
fn sorted_reference_axes(configuration: &Configuration) -> Vec<&ReferenceAxis> {
    let mut axes: Vec<_> = configuration.reference_axes().values().collect();
    axes.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    axes
}

/// Read-only saved feeder details from `machine.xml` for display. The public
/// `ConfigFeeder` API only exposes identity and retry counters, so the desktop
/// panel reads tolerant class/location/feed-option details from the saved file
/// without changing the core configuration model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FeederDisplayDetail {
    class_name: Option<String>,
    feed_options: Option<String>,
    location: Option<String>,
    saved_state: Vec<String>,
}

fn feeder_display_details(configuration: &Configuration) -> HashMap<String, FeederDisplayDetail> {
    let mut details = HashMap::new();
    let Ok(source) = fs::read_to_string(configuration.machine_xml_path()) else {
        return details;
    };
    let Ok(document) = roxmltree::Document::parse(&source) else {
        return details;
    };
    let Some(machine) = document
        .descendants()
        .find(|node| node.is_element() && node.has_tag_name("machine"))
    else {
        return details;
    };
    for wrapper in machine.children().filter(|node| {
        node.is_element() && (node.has_tag_name("feeders") || node.has_tag_name("feeder"))
    }) {
        let feeders: Vec<_> = if wrapper.has_tag_name("feeders") {
            wrapper
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("feeder"))
                .collect()
        } else {
            vec![wrapper]
        };
        for feeder in feeders {
            let Some(id) = feeder
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            if details.contains_key(id) {
                continue;
            }
            let class_name = feeder
                .attribute("class")
                .map(str::trim)
                .filter(|class| !class.is_empty())
                .map(|class| class.rsplit('.').next().unwrap_or(class).to_owned());
            let feed_options = feeder
                .attribute("feed-options")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let location = feeder
                .children()
                .find(|node| node.is_element() && node.has_tag_name("location"))
                .map(format_saved_location_node);
            let mut saved_state = Vec::new();
            for attribute in [
                "actuator-name",
                "post-pick-actuator-name",
                "move-before-feed",
                "recycle-support",
                "feed-count",
                "max-feed-count",
                "feed-retry-count",
                "pick-retry-count",
                "tape-type",
            ] {
                if let Some(value) = feeder
                    .attribute(attribute)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    saved_state.push(format!("{attribute} {value}"));
                }
            }
            for child in feeder.children().filter(|node| node.is_element()) {
                let name = child.tag_name().name();
                if !matches!(name, "part-pitch" | "feed-speed" | "part-pitch-mm") {
                    continue;
                }
                let value = child
                    .attribute("value")
                    .or_else(|| child.text())
                    .map(str::trim);
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    let units = child.attribute("units").map(str::trim);
                    saved_state.push(match units.filter(|units| !units.is_empty()) {
                        Some(units) => format!("{name} {value} {units}"),
                        None => format!("{name} {value}"),
                    });
                }
            }
            details.insert(
                id.to_owned(),
                FeederDisplayDetail {
                    class_name,
                    feed_options,
                    location,
                    saved_state,
                },
            );
        }
    }
    details
}

fn format_saved_location_node(node: roxmltree::Node<'_, '_>) -> String {
    let units = node.attribute("units").unwrap_or("?");
    let coordinate = |name: &str| node.attribute(name).unwrap_or("?");
    format!(
        "x {} y {} z {} rotation {} ({units})",
        coordinate("x"),
        coordinate("y"),
        coordinate("z"),
        coordinate("rotation")
    )
}

/// Enabled feeders as `(feeder_id, part_id)`, sorted by feeder ID.
#[cfg(test)]
fn sorted_feeders(configuration: &Configuration) -> Vec<(&str, &str)> {
    let mut feeders: Vec<_> = configuration
        .feeder_ids()
        .map(|(part_id, feeder_id)| (feeder_id, part_id))
        .collect();
    feeders.sort_unstable_by(|left, right| left.0.cmp(right.0));
    feeders
}

fn show_configured_machine(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
) {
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
    show_feeder_summary(ui, machine, configuration);
    ui.add_space(10.0);
    show_nozzle_tips(ui, configuration);
    ui.add_space(10.0);
    show_reference_nozzles(ui, configuration);
    ui.add_space(10.0);
    show_reference_cameras(ui, configuration);
    ui.add_space(10.0);
    show_reference_heads(ui, configuration);
    ui.add_space(10.0);
    show_reference_actuators(ui, configuration);
    ui.add_space(10.0);
    show_reference_drivers(ui, configuration);
    ui.add_space(10.0);
    show_reference_axes(ui, configuration);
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

fn show_feeder_summary(ui: &mut egui::Ui, machine: &ConfigMachine, configuration: &Configuration) {
    ui.label(RichText::new("Feeders").strong());
    let feeders = sorted_configured_feeders(machine);
    let details = feeder_display_details(configuration);
    if feeders.is_empty() {
        ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
        return;
    }
    egui::Grid::new("structure_feeders")
        .striped(true)
        .num_columns(8)
        .show(ui, |ui| {
            for header in [
                "ID",
                "Name",
                "Part",
                "Class/type",
                "Feed options",
                "Enabled",
                "Feed retries",
                "Pick retries",
            ] {
                ui.label(RichText::new(header).strong());
            }
            ui.end_row();
            for feeder in &feeders {
                let detail = details.get(feeder.configured_id());
                ui.label(feeder.configured_id());
                ui.label(feeder.configured_name());
                ui.label(or_dash(feeder.configured_part_id()));
                ui.label(or_dash(
                    detail.and_then(|detail| detail.class_name.as_deref()),
                ));
                ui.label(or_dash(
                    detail.and_then(|detail| detail.feed_options.as_deref()),
                ));
                ui.label(if feeder.configured_enabled() {
                    "yes"
                } else {
                    "no"
                });
                ui.label(feeder.feed_retry_count().to_string());
                ui.label(feeder.pick_retry_count().to_string());
                ui.end_row();
            }
        });
    for (index, feeder) in feeders.iter().enumerate() {
        let Some(detail) = details.get(feeder.configured_id()) else {
            continue;
        };
        let mut parts = Vec::new();
        if let Some(location) = &detail.location {
            parts.push(format!("pick location {location}"));
        }
        parts.extend(detail.saved_state.iter().cloned());
        if parts.is_empty() {
            continue;
        }
        ui.push_id(("feeder_saved_state", index), |ui| {
            egui::CollapsingHeader::new(format!(
                "Saved feeder state: {} ({})",
                feeder.configured_id(),
                feeder.configured_name()
            ))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(parts.join("; "));
            });
        });
    }
}

fn show_nozzle_tips(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Nozzle tips").strong());
    let tips = sorted_nozzle_tips(configuration);
    if tips.is_empty() {
        ui.label(RichText::new("No nozzle tips are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} nozzle tip(s) in machine.xml", tips.len()));
    for (index, tip) in tips.iter().enumerate() {
        ui.push_id(("nozzle_tip", index), |ui| {
            let name = tip.name.as_deref().unwrap_or("-");
            let title = format!("{} ({}) — {}", name, tip.id, format_nozzle_tip_summary(tip));
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(tip.class_name.as_deref())));
                    ui.label(format!("Changer: {}", format_nozzle_tip_changer(tip)));
                    ui.label(format!(
                        "Part detection: {}",
                        format_nozzle_tip_part_detection(tip)
                    ));
                    ui.label(format!(
                        "Calibration: {}",
                        format_nozzle_tip_calibration(tip)
                    ));
                    match tip.vision_calibration_location() {
                        Some(location) => ui.label(format!(
                            "Vision calibration location: {}",
                            format_model_location(location)
                        )),
                        None => ui
                            .label(RichText::new("Vision calibration location: none").color(MUTED)),
                    };
                });
        });
    }
}

fn show_reference_nozzles(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference nozzles").strong());
    let nozzles = sorted_reference_nozzles(configuration);
    if nozzles.is_empty() {
        ui.label(RichText::new("No reference nozzles are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference nozzle(s) in machine.xml",
        nozzles.len()
    ));
    for (index, nozzle) in nozzles.iter().enumerate() {
        ui.push_id(("reference_nozzle", index), |ui| {
            let name = nozzle.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                nozzle.id,
                format_reference_nozzle_summary(nozzle)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(nozzle.class_name.as_deref()),
                        or_dash(nozzle.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Axes and offsets: {}",
                        format_reference_nozzle_axes(nozzle)
                    ));
                    ui.label(format!(
                        "Actuators and changer: {}",
                        format_reference_nozzle_actuators(nozzle)
                    ));
                    let compatible = if nozzle.compatible_nozzle_tip_ids.is_empty() {
                        "-".to_owned()
                    } else {
                        nozzle.compatible_nozzle_tip_ids.join(", ")
                    };
                    ui.label(format!("Compatible tips: {compatible}"));
                    if nozzle.bottom_camera_offsets.is_empty() {
                        ui.label(RichText::new("Bottom camera offsets: none").color(MUTED));
                    } else {
                        let mut offsets: Vec<_> = nozzle.bottom_camera_offsets.iter().collect();
                        offsets.sort_unstable_by(|left, right| left.0.cmp(right.0));
                        for (camera_id, offset) in offsets {
                            ui.label(format!(
                                "Bottom camera offset {camera_id}: {}",
                                format_model_location(*offset)
                            ));
                        }
                    }
                });
        });
    }
}

fn show_reference_cameras(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference cameras").strong());
    let cameras = sorted_reference_cameras(configuration);
    if cameras.is_empty() {
        ui.label(RichText::new("No reference cameras are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference camera(s) in machine.xml",
        cameras.len()
    ));
    for (index, camera) in cameras.iter().enumerate() {
        ui.push_id(("reference_camera", index), |ui| {
            let name = camera.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                camera.id,
                format_reference_camera_summary(camera)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(camera.class_name.as_deref()),
                        or_dash(camera.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Mounting: {}",
                        format_reference_camera_mounting(camera)
                    ));
                    ui.label(format!(
                        "Optics: {}",
                        format_reference_camera_optics(camera)
                    ));
                    ui.label(format!(
                        "Transform and light: {}",
                        format_reference_camera_transform(camera)
                    ));
                    ui.label(format!(
                        "Capture: {}",
                        format_reference_camera_capture(camera)
                    ));
                    ui.label(format!(
                        "Settling: {}",
                        format_reference_camera_settling(camera)
                    ));
                    ui.label(format!(
                        "Calibration: {}",
                        format_reference_camera_calibration(camera)
                    ));
                });
        });
    }
}

fn show_reference_heads(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference heads").strong());
    let heads = sorted_reference_heads(configuration);
    if heads.is_empty() {
        ui.label(RichText::new("No reference heads are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} reference head(s) in machine.xml", heads.len()));
    for (index, head) in heads.iter().enumerate() {
        ui.push_id(("reference_head", index), |ui| {
            let name = head.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                head.id,
                format_reference_head_summary(head)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(head.class_name.as_deref())));
                    ui.label(format!(
                        "Homing and pump: {}",
                        format_reference_head_homing(head)
                    ));
                    ui.label(format!(
                        "Park and limits: {}",
                        format_reference_head_limits(head)
                    ));
                    ui.label(format!(
                        "Fiducials: {}",
                        format_reference_head_fiducials(head)
                    ));
                    ui.label(format!(
                        "Nozzle solution and children: {}",
                        format_reference_head_children(head)
                    ));
                });
        });
    }
}

fn show_reference_actuators(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference actuators").strong());
    let actuators = sorted_reference_actuators(configuration);
    if actuators.is_empty() {
        ui.label(RichText::new("No reference actuators are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference actuator(s) in machine.xml",
        actuators.len()
    ));
    for (index, actuator) in actuators.iter().enumerate() {
        ui.push_id(("reference_actuator", index), |ui| {
            let name = actuator.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                actuator.id,
                format_reference_actuator_summary(actuator)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(actuator.class_name.as_deref()),
                        or_dash(actuator.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Driver and values: {}",
                        format_reference_actuator_values(actuator)
                    ));
                    ui.label(format!(
                        "Coordination: {}",
                        format_reference_actuator_coordination(actuator)
                    ));
                    ui.label(format!(
                        "Interlock: {}",
                        format_reference_actuator_interlock(actuator)
                    ));
                    ui.label(format!(
                        "Machine states: {}",
                        format_reference_actuator_states(actuator)
                    ));
                    ui.label(format!(
                        "Axes and offsets: {}",
                        format_reference_actuator_axes(actuator)
                    ));
                    ui.label(format!(
                        "Profiles: {}",
                        format_reference_actuator_profiles(actuator)
                    ));
                });
        });
    }
}

fn show_reference_drivers(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference drivers").strong());
    let drivers = sorted_reference_drivers(configuration);
    if drivers.is_empty() {
        ui.label(RichText::new("No reference drivers are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference driver(s) in machine.xml",
        drivers.len()
    ));
    for (index, driver) in drivers.iter().enumerate() {
        ui.push_id(("reference_driver", index), |ui| {
            let name = driver.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                driver.id,
                format_reference_driver_summary(driver)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(driver.class_name.as_deref())));
                    ui.label(format!(
                        "Communications: {}",
                        format_reference_driver_communications(driver)
                    ));
                    ui.label(format!(
                        "Motion and rates: {}",
                        format_reference_driver_motion_rates(driver)
                    ));
                    ui.label(format!(
                        "Async settings: {}",
                        format_reference_driver_async(driver)
                    ));
                    ui.label(format!(
                        "Commands: {}",
                        format_reference_driver_commands(driver)
                    ));
                    ui.label(format!(
                        "Axis bindings: {}",
                        format_reference_driver_axes(driver)
                    ));
                });
        });
    }
}

fn show_reference_axes(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference axes").strong());
    let axes = sorted_reference_axes(configuration);
    if axes.is_empty() {
        ui.label(RichText::new("No reference axes are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} reference axis/axes in machine.xml", axes.len()));
    for (index, axis) in axes.iter().enumerate() {
        ui.push_id(("reference_axis", index), |ui| {
            let name = axis.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                axis.id,
                format_reference_axis_summary(axis)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; kind: {}",
                        or_dash(axis.class_name.as_deref()),
                        axis_kind_label(axis.kind)
                    ));
                    ui.label(format!(
                        "Motion and rates: {}",
                        format_reference_axis_motion(axis)
                    ));
                    ui.label(format!(
                        "Limits and safe zone: {}",
                        format_reference_axis_limits(axis)
                    ));
                    ui.label(format!(
                        "Backlash and homing: {}",
                        format_reference_axis_backlash(axis)
                    ));
                    ui.label(format!(
                        "Linear transform: {}",
                        format_reference_axis_transform(axis)
                    ));
                    ui.label(format!(
                        "Mapped and cam: {}",
                        format_reference_axis_mapped_cam(axis)
                    ));
                });
        });
    }
}

fn axis_kind_label(kind: AxisKind) -> &'static str {
    match kind {
        AxisKind::Controller => "Controller",
        AxisKind::LinearTransform => "LinearTransform",
        AxisKind::Virtual => "Virtual",
        AxisKind::Mapped => "Mapped",
        AxisKind::CamClockwise => "CamClockwise",
        AxisKind::CamCounterClockwise => "CamCounterClockwise",
        AxisKind::Other => "Other",
    }
}

fn format_reference_axis_summary(axis: &ReferenceAxis) -> String {
    format!(
        "{}; type {}; driver {}; letter {}; resolution {}",
        axis_kind_label(axis.kind),
        or_dash(axis.axis_type.map(|kind| kind.as_str())),
        or_dash(axis.driver_id.as_deref()),
        or_dash(axis.letter.as_deref()),
        axis.resolution
    )
}

fn format_reference_axis_motion(axis: &ReferenceAxis) -> String {
    format!(
        "home {}; feed {}; acceleration {}; jerk {}; resolution {}; version {}; pre-move {}",
        format_optional_length(Some(axis.home_coordinate)),
        format_optional_length(Some(axis.feedrate_per_second)),
        format_optional_length(Some(axis.acceleration_per_second_2)),
        format_optional_length(Some(axis.jerk_per_second_3)),
        axis.resolution,
        axis.version,
        or_dash(axis.pre_move_command.as_deref())
    )
}

fn format_reference_axis_limits(axis: &ReferenceAxis) -> String {
    format!(
        "soft low {} ({}), high {} ({}); safe zone low {} ({}), high {} ({})",
        format_optional_length(Some(axis.soft_limit_low)),
        yes_no(axis.soft_limit_low_enabled),
        format_optional_length(Some(axis.soft_limit_high)),
        yes_no(axis.soft_limit_high_enabled),
        format_optional_length(Some(axis.safe_zone_low)),
        yes_no(axis.safe_zone_low_enabled),
        format_optional_length(Some(axis.safe_zone_high)),
        yes_no(axis.safe_zone_high_enabled)
    )
}

fn format_reference_axis_backlash(axis: &ReferenceAxis) -> String {
    format!(
        "method {}; acceptable tolerance {}; backlash offset {}; sneak-up offset {}; speed factor {}; limit rotation {}; wrap around {}; invert linear rotational {}",
        axis.backlash_compensation_method.as_str(),
        format_optional_length(Some(axis.acceptable_tolerance)),
        format_optional_length(Some(axis.backlash_offset)),
        format_optional_length(Some(axis.sneak_up_offset)),
        axis.backlash_speed_factor,
        yes_no(axis.limit_rotation),
        yes_no(axis.wrap_around_rotation),
        yes_no(axis.invert_linear_rotational)
    )
}

fn format_reference_axis_transform(axis: &ReferenceAxis) -> String {
    let coefficients = match axis.linear_transform_coefficients() {
        Ok(values) => format!(
            "[{:.6}, {:.6}, {:.6}, {:.6}, {:.6}]",
            values[0], values[1], values[2], values[3], values[4]
        ),
        Err(error) => format!("invalid ({error})"),
    };
    format!(
        "primary input {}; inputs X {} Y {} Z {} rotation {}; factors X {} Y {} Z {} rotation {}; offset {}; compensation {}; mm coefficients {}",
        or_dash(axis.primary_input_axis_id()),
        or_dash(axis.input_axis_x_id.as_deref()),
        or_dash(axis.input_axis_y_id.as_deref()),
        or_dash(axis.input_axis_z_id.as_deref()),
        or_dash(axis.input_axis_rotation_id.as_deref()),
        axis.factor_x,
        axis.factor_y,
        axis.factor_z,
        axis.factor_rotation,
        format_optional_length(Some(axis.offset)),
        yes_no(axis.compensation),
        coefficients
    )
}

fn format_reference_axis_mapped_cam(axis: &ReferenceAxis) -> String {
    format!(
        "mapped input {}; map {} -> {}, {} -> {}; scale {:.6}; cam radius {}; arms angle {}; wheel radius {}; wheel gap {}",
        or_dash(axis.input_axis_id.as_deref()),
        format_optional_length(Some(axis.map_input_0)),
        format_optional_length(Some(axis.map_output_0)),
        format_optional_length(Some(axis.map_input_1)),
        format_optional_length(Some(axis.map_output_1)),
        axis.mapped_scale(),
        format_optional_length(Some(axis.cam_radius)),
        axis.cam_arms_angle,
        format_optional_length(Some(axis.cam_wheel_radius)),
        format_optional_length(Some(axis.cam_wheel_gap))
    )
}

fn format_reference_driver_summary(driver: &ReferenceDriver) -> String {
    format!(
        "{}; communications {}; {}; max feed {}; {} command(s); {} axis binding(s)",
        or_dash(driver.short_class_name().or(driver.class_name.as_deref())),
        driver.communications.as_str(),
        driver.motion_control_type.as_str(),
        driver.max_feed_rate,
        driver.commands.len(),
        driver.bound_axis_ids.len()
    )
}

fn format_reference_driver_communications(driver: &ReferenceDriver) -> String {
    format!(
        "selected {}; serial port {} baud {} data bits {} parity {} stop bits {} flow {} DTR {} RTS {} line ending {}; tcp {}:{} line ending {}; simulated line ending {}",
        driver.communications.as_str(),
        text_or_dash(&driver.serial.port_name),
        driver.serial.baud,
        driver.serial.data_bits.bit_count(),
        driver.serial.parity.as_str(),
        driver.serial.stop_bits.as_str(),
        driver.serial.flow_control.as_str(),
        yes_no(driver.serial.set_dtr),
        yes_no(driver.serial.set_rts),
        driver.serial.line_ending.as_str(),
        text_or_dash(&driver.tcp.ip_address),
        driver.tcp.port,
        driver.tcp.line_ending.as_str(),
        driver.simulated.line_ending.as_str()
    )
}

fn format_reference_driver_motion_rates(driver: &ReferenceDriver) -> String {
    format!(
        "motion {}; units {}; max feed {}; backlash X/Y/Z/R {} / {} / {} / {}; non-squareness {}; backlash feed factor {}; timeout {} ms; connect wait {} ms; dollar wait {} ms; infinity timeout {} ms; keep alive {}; sync initial {}; allow unhomed {}; visual homing {}; escaped chars {}; remove comments {}; compress gcode {} (exclude {}); logging {}; pre-move {}; letter variables {}; homing fiducial {}; firmware {}; reported axes {}; configured axes {}; null feed rate {}",
        driver.motion_control_type.as_str(),
        driver.units.short_name(),
        driver.max_feed_rate,
        driver.backlash_offset_x,
        driver.backlash_offset_y,
        driver.backlash_offset_z,
        driver.backlash_offset_r,
        driver.non_squareness_factor,
        driver.backlash_feed_rate_factor,
        driver.timeout_milliseconds,
        driver.connect_wait_time_milliseconds,
        driver.dollar_wait_time_milliseconds,
        driver.infinity_timeout_milliseconds,
        yes_no(driver.connection_keep_alive),
        yes_no(driver.sync_initial_location),
        yes_no(driver.allow_unhomed_motion),
        yes_no(driver.visual_homing_enabled),
        yes_no(driver.backslash_escaped_characters_enabled),
        yes_no(driver.remove_comments),
        yes_no(driver.compress_gcode),
        text_or_dash(&driver.compression_excludes),
        yes_no(driver.logging_gcode),
        yes_no(driver.supporting_pre_move),
        yes_no(driver.using_letter_variables),
        format_model_location(driver.homing_fiducial_location),
        or_dash(driver.detected_firmware.as_deref()),
        or_dash(driver.reported_axes.as_deref()),
        or_dash(driver.configured_axes.as_deref()),
        driver
            .null_driver_feed_rate_mm_per_minute
            .map(|rate| rate.to_string())
            .unwrap_or_else(|| "-".to_owned())
    )
}

fn format_reference_driver_async(driver: &ReferenceDriver) -> String {
    format!(
        "async {}; polling {} ms; queue timeout {} ms; max queued {}; confirmation flow control {}; reported location confirmation {}; interpolation max/jerk/time/min {} / {} / {} / {}; junction deviation {}",
        yes_no(driver.is_async_gcode_driver()),
        driver.writer_polling_interval,
        driver.writer_queue_timeout,
        driver.max_commands_queued,
        yes_no(driver.confirmation_flow_control),
        yes_no(driver.reported_location_confirmation),
        driver.interpolation_max_steps,
        driver.interpolation_jerk_steps,
        driver.interpolation_time_step,
        driver.interpolation_min_step,
        driver.junction_deviation
    )
}

fn format_reference_driver_commands(driver: &ReferenceDriver) -> String {
    if driver.commands.is_empty() {
        return "none".to_owned();
    }
    let commands: Vec<String> = driver
        .commands
        .iter()
        .map(|command| match command.head_mountable_id.as_deref() {
            Some(mount) if !mount.is_empty() => {
                format!("{} [{mount}]", command.command_type.as_str())
            }
            _ => command.command_type.as_str().to_owned(),
        })
        .collect();
    format!("{} command(s): {}", commands.len(), commands.join(", "))
}

fn format_reference_driver_axes(driver: &ReferenceDriver) -> String {
    if driver.bound_axis_ids.is_empty() {
        "-".to_owned()
    } else {
        driver.bound_axis_ids.join(", ")
    }
}

fn vision_settings_kind_label(kind: &VisionSettingsKind) -> &'static str {
    match kind {
        VisionSettingsKind::Bottom(_) => "Bottom",
        VisionSettingsKind::Fiducial(_) => "Fiducial",
        VisionSettingsKind::Unknown => "Unknown",
    }
}

fn vision_catalog_summary() -> String {
    let catalog = pipeline::stage_catalog();
    let executable = catalog
        .iter()
        .filter(|descriptor| descriptor.is_executable())
        .count();
    let known = catalog.len();
    format!(
        "{known} descriptor(s); {executable} executable; {} not executable in Rust",
        known.saturating_sub(executable)
    )
}

fn vision_stage_support_label(support: StageExecutionSupport) -> &'static str {
    match support {
        StageExecutionSupport::Ported => "ported",
        StageExecutionSupport::NotPorted => "not ported",
        StageExecutionSupport::RequiresOpenCv => "requires OpenCV",
        StageExecutionSupport::RequiresScripting => "requires scripting",
        StageExecutionSupport::RequiresMachine => "requires machine",
    }
}

fn vision_stage_catalog_status(stage: &openpnp::model::CvStage) -> (String, String) {
    match pipeline::stage_descriptor(&stage.class_name) {
        Some(descriptor) => (
            format!("known ({})", descriptor.short_name()),
            format!(
                "{}: {}",
                vision_stage_support_label(descriptor.execution),
                descriptor.execution.reason()
            ),
        ),
        None => (
            "unknown".to_owned(),
            "not ported: unknown stage class; a custom Rust executor is required".to_owned(),
        ),
    }
}

fn format_vision_pipeline_validation(pipeline: &openpnp::model::CvPipeline) -> String {
    match pipeline::validate_pipeline(pipeline) {
        Ok(report) => {
            let unknown = if report.unknown_stages.is_empty() {
                "none".to_owned()
            } else {
                report.unknown_stages.join(", ")
            };
            let warnings = if report.warnings.is_empty() {
                "no warnings".to_owned()
            } else {
                report.warnings.join("; ")
            };
            format!(
                "Catalog validation: {} known stage(s); unknown stages: {unknown}; warnings: {warnings}",
                report.known_stages
            )
        }
        Err(error) => format!("Catalog validation failed: {error:#}"),
    }
}

fn vision_stage_count(settings: &VisionSettings) -> usize {
    settings
        .pipeline
        .as_ref()
        .map_or(0, |pipeline| pipeline.stages.len())
}

fn format_vision_pipeline_summary(settings: &VisionSettings) -> String {
    let mut parts = vec![format!(
        "kind {}",
        vision_settings_kind_label(&settings.kind)
    )];
    if let Some(class_name) = &settings.class_name {
        parts.push(format!("class {class_name}"));
    }
    if settings.is_onnx() {
        parts.push("ONNX settings ignore the OpenCV pipeline".to_owned());
    }
    parts.push(format!(
        "{} stage(s), {} parameter assignment(s)",
        vision_stage_count(settings),
        settings.pipeline_parameter_assignments.len()
    ));
    parts.join("; ")
}

fn nozzle_rotation_mode_label(mode: NozzleRotationMode) -> &'static str {
    match mode {
        NozzleRotationMode::AbsolutePartAngle => "AbsolutePartAngle",
        NozzleRotationMode::PlacementAngle => "PlacementAngle",
        NozzleRotationMode::MinimalRotation => "MinimalRotation",
        NozzleRotationMode::LimitedArticulation => "LimitedArticulation",
    }
}

fn camera_looking_label(looking: CameraLooking) -> &'static str {
    match looking {
        CameraLooking::Down => "Down",
        CameraLooking::Up => "Up",
    }
}

fn camera_settle_method_label(method: Option<CameraSettleMethod>) -> &'static str {
    match method {
        Some(method) => method.as_str(),
        None => "-",
    }
}

fn focus_sensing_method_label(method: FocusSensingMethod) -> &'static str {
    match method {
        FocusSensingMethod::None => "None",
        FocusSensingMethod::AutoFocus => "AutoFocus",
    }
}

fn format_optional_u32(value: Option<u32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned())
}

fn format_optional_i32(value: Option<i32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned())
}

fn format_optional_model_location(location: Option<Location>) -> String {
    location
        .map(format_model_location)
        .unwrap_or_else(|| "-".to_owned())
}

fn text_or_dash(value: &str) -> &str {
    if value.is_empty() { "-" } else { value }
}

fn format_reference_head_summary(head: &ReferenceHead) -> String {
    format!(
        "{}; pump {} ({} ms); park {}; {} nozzle(s), {} camera(s), {} actuator(s)",
        head.visual_homing_method.as_str(),
        head.vacuum_pump_control.as_str(),
        head.pump_on_wait_milliseconds,
        format_model_location(head.park_location),
        head.nozzle_ids.len(),
        head.camera_ids.len(),
        head.actuator_ids.len()
    )
}

fn format_reference_head_homing(head: &ReferenceHead) -> String {
    format!(
        "visual homing {}; pump control {}; pump wait {} ms; z probe actuator {}; pump actuator {}; homing fiducial {}",
        head.visual_homing_method.as_str(),
        head.vacuum_pump_control.as_str(),
        head.pump_on_wait_milliseconds,
        or_dash(head.z_probe_actuator_name.as_deref()),
        or_dash(head.pump_actuator_name.as_deref()),
        format_model_location(head.homing_fiducial_location)
    )
}

fn format_reference_head_limits(head: &ReferenceHead) -> String {
    format!(
        "soft limits {}; min {}; max {}; park {}",
        yes_no(head.soft_limits_enabled),
        format_optional_model_location(head.min_location),
        format_optional_model_location(head.max_location),
        format_model_location(head.park_location)
    )
}

fn format_reference_head_fiducials(head: &ReferenceHead) -> String {
    format!(
        "homing {}; calibration primary {} (diameter {}); secondary {} (diameter {}); test object diameter {}",
        format_model_location(head.homing_fiducial_location),
        format_model_location(head.calibration_primary_fiducial_location),
        format_optional_length(head.calibration_primary_fiducial_diameter),
        format_model_location(head.calibration_secondary_fiducial_location),
        format_optional_length(head.calibration_secondary_fiducial_diameter),
        format_optional_length(head.calibration_test_object_diameter)
    )
}

fn format_reference_head_children(head: &ReferenceHead) -> String {
    let list = |values: &[String]| {
        if values.is_empty() {
            "-".to_owned()
        } else {
            values.join(", ")
        }
    };
    format!(
        "nozzle solution {} (multiplier {}); nozzles [{}]; cameras [{}]; actuators [{}]",
        or_dash(head.nozzle_solution.map(|solution| solution.as_str())),
        head.nozzle_solutions_multiplier,
        list(&head.nozzle_ids),
        list(&head.camera_ids),
        list(&head.actuator_ids)
    )
}

fn format_reference_actuator_summary(actuator: &ReferenceActuator) -> String {
    format!(
        "head {}; driver {} index {}; type {}; {} profile(s)",
        or_dash(actuator.head_id.as_deref()),
        or_dash(actuator.driver_id.as_deref()),
        actuator.index,
        actuator.value_type.as_str(),
        actuator
            .actuator_profiles
            .as_ref()
            .map_or(0, |profiles| profiles.profiles.len())
    )
}

fn format_reference_actuator_values(actuator: &ReferenceActuator) -> String {
    format!(
        "driver {}; index {}; version {}; type {} (confirmed {}); on double {} string {}; off double {} string {}",
        or_dash(actuator.driver_id.as_deref()),
        actuator.index,
        actuator.version,
        actuator.value_type.as_str(),
        yes_no(actuator.value_type_confirmed),
        actuator.default_on_double,
        text_or_dash(&actuator.default_on_string),
        actuator.default_off_double,
        text_or_dash(&actuator.default_off_string)
    )
}

fn format_reference_actuator_coordination(actuator: &ReferenceActuator) -> String {
    format!(
        "before actuate {} (legacy bool {}); after actuate {} (legacy bool {}); before read {} (legacy bool {})",
        actuator.coordinated_before_actuate_enum.as_str(),
        yes_no(actuator.coordinated_before_actuate),
        actuator.coordinated_after_actuate_enum.as_str(),
        yes_no(actuator.coordinated_after_actuate),
        actuator.coordinated_before_read_enum.as_str(),
        yes_no(actuator.coordinated_before_read)
    )
}

fn format_reference_actuator_interlock(actuator: &ReferenceActuator) -> String {
    let Some(monitor) = &actuator.interlock_monitor else {
        return format!(
            "interlock actuator {}; monitor none",
            yes_no(actuator.interlock_actuator)
        );
    };
    format!(
        "interlock actuator {}; monitor type {}; axes {} {} {} {}; confirmation {}..{} (pattern {}, regex {}); conditional {} is {}; conditional speed {}..{}",
        yes_no(actuator.interlock_actuator),
        monitor
            .interlock_type
            .map(|kind| kind.as_str())
            .unwrap_or("-"),
        or_dash(monitor.interlock_axis1_id.as_deref()),
        or_dash(monitor.interlock_axis2_id.as_deref()),
        or_dash(monitor.interlock_axis3_id.as_deref()),
        or_dash(monitor.interlock_axis4_id.as_deref()),
        monitor.confirmation_good_min,
        monitor.confirmation_good_max,
        or_dash(monitor.confirmation_pattern.as_deref()),
        yes_no(monitor.confirmation_by_regex),
        or_dash(monitor.conditional_actuator_id.as_deref()),
        monitor.conditional_actuator_state.as_str(),
        monitor.conditional_speed_min,
        monitor.conditional_speed_max
    )
}

fn format_reference_actuator_states(actuator: &ReferenceActuator) -> String {
    format!(
        "enabled {}; homed {}; disabled {}",
        actuator.enabled_actuation.as_str(),
        actuator.homed_actuation.as_str(),
        actuator.disabled_actuation.as_str()
    )
}

fn format_reference_actuator_axes(actuator: &ReferenceActuator) -> String {
    format!(
        "X {}; Y {}; Z {}; rotation {}; head offsets {}; safe Z {}",
        or_dash(actuator.axis_x_id.as_deref()),
        or_dash(actuator.axis_y_id.as_deref()),
        or_dash(actuator.axis_z_id.as_deref()),
        or_dash(actuator.axis_rotation_id.as_deref()),
        format_model_location(actuator.head_offsets),
        format_optional_length(actuator.safe_z)
    )
}

fn format_reference_actuator_profiles(actuator: &ReferenceActuator) -> String {
    let Some(linked) = &actuator.actuator_profiles else {
        return "none".to_owned();
    };
    let linked_ids: Vec<String> = (1..=6)
        .map(|number| or_dash(linked.actuator_id(number)).to_owned())
        .collect();
    let profiles: Vec<String> = linked
        .profiles
        .iter()
        .map(|profile| {
            let values = (1..=6)
                .filter(|number| profile.value(*number).is_some())
                .count();
            format!(
                "{} (default on {}, off {}, {} value(s))",
                profile.name,
                yes_no(profile.default_on),
                yes_no(profile.default_off),
                values
            )
        })
        .collect();
    format!(
        "linked actuators [{}]; profiles {}",
        linked_ids.join(", "),
        if profiles.is_empty() {
            "none".to_owned()
        } else {
            profiles.join(", ")
        }
    )
}

fn format_reference_nozzle_summary(nozzle: &ReferenceNozzle) -> String {
    format!(
        "{}; pick/place dwell {} / {} ms; changer {}; loaded tip {}",
        nozzle_rotation_mode_label(nozzle.rotation_mode),
        nozzle.pick_dwell_milliseconds,
        nozzle.place_dwell_milliseconds,
        yes_no(nozzle.changer_enabled),
        or_dash(nozzle.current_nozzle_tip_id.as_deref())
    )
}

fn format_reference_nozzle_axes(nozzle: &ReferenceNozzle) -> String {
    format!(
        "X {}; Y {}; Z {}; rotation {}; head offsets {}; safe Z {}; manual tip change {}; limit rotation {}; aligning rotation mode {}; articulation pick {}°, alignment {}°; dynamic safe Z {}",
        or_dash(nozzle.axis_x_id.as_deref()),
        or_dash(nozzle.axis_y_id.as_deref()),
        or_dash(nozzle.axis_z_id.as_deref()),
        or_dash(nozzle.axis_rotation_id.as_deref()),
        format_model_location(nozzle.head_offsets),
        format_optional_length(nozzle.safe_z),
        if nozzle.is_manual_nozzle_tip_change_location_undefined() {
            "undefined".to_owned()
        } else {
            format_model_location(nozzle.manual_nozzle_tip_change_location)
        },
        yes_no(nozzle.limit_rotation),
        yes_no(nozzle.aligning_rotation_mode),
        nozzle.max_pick_articulation_angle,
        nozzle.max_alignment_articulation_angle,
        yes_no(nozzle.enable_dynamic_safe_z)
    )
}

fn format_reference_nozzle_actuators(nozzle: &ReferenceNozzle) -> String {
    format!(
        "vacuum {}; vacuum sense {}; blow-off {}; blow-off closing valve {}; tip changed on manual feed {}; version {}",
        or_dash(nozzle.effective_vacuum_actuator_name()),
        or_dash(nozzle.effective_vacuum_sense_actuator_name()),
        or_dash(nozzle.blow_off_actuator_name.as_deref()),
        yes_no(nozzle.blow_off_closing_valve),
        yes_no(nozzle.nozzle_tip_changed_on_manual_feed),
        nozzle.version
    )
}

fn format_reference_camera_summary(camera: &ReferenceCamera) -> String {
    format!(
        "{}; {} × {}; {:.1} fps; head {}",
        camera_looking_label(camera.looking),
        format_optional_u32(camera.width),
        format_optional_u32(camera.height),
        camera.fps,
        or_dash(camera.head_id.as_deref())
    )
}

fn format_reference_camera_mounting(camera: &ReferenceCamera) -> String {
    format!(
        "head offsets {}; safe Z {}; error offsets {}; axes X {}; Y {}; Z {}; rotation {}",
        format_model_location(camera.head_offsets),
        format_optional_length(camera.safe_z),
        format_model_location(camera.error_offsets),
        or_dash(camera.axis_x_id.as_deref()),
        or_dash(camera.axis_y_id.as_deref()),
        or_dash(camera.axis_z_id.as_deref()),
        or_dash(camera.axis_rotation_id.as_deref())
    )
}

fn format_reference_camera_optics(camera: &ReferenceCamera) -> String {
    format!(
        "units/pixel {}; secondary {}; primary Z {}; secondary Z {}; default Z {}; 3D units/pixel {}; auto view plane Z {}; roaming radius {}; vision provider {}; focus provider {}",
        format_model_location(camera.units_per_pixel),
        format_optional_model_location(camera.units_per_pixel_secondary),
        format_optional_length(camera.camera_primary_z),
        format_optional_length(camera.camera_secondary_z),
        format_optional_length(camera.default_z),
        yes_no(camera.enable_units_per_pixel_3d),
        yes_no(camera.auto_view_plane_z),
        camera.roaming_radius,
        or_dash(camera.vision_provider_class.as_deref()),
        or_dash(camera.focus_provider_class.as_deref())
    )
}

fn format_reference_camera_transform(camera: &ReferenceCamera) -> String {
    format!(
        "rotation {}°; flip X {}; flip Y {}; offset {}, {}; crop {} × {}; scale {} × {}; deinterlace {}; before-capture light {}; user-action light {}; after-capture light off {}; anti-glare light off {}; light actuator {}; machine actuators {}; preview suspended {}; auto-visible {}; multi-camera view {}",
        camera.rotation,
        yes_no(camera.flip_x),
        yes_no(camera.flip_y),
        camera.offset_x,
        camera.offset_y,
        camera.crop_width,
        camera.crop_height,
        camera.scale_width,
        camera.scale_height,
        yes_no(camera.deinterlace),
        yes_no(camera.before_capture_light_on),
        yes_no(camera.user_action_light_on),
        yes_no(camera.after_capture_light_off),
        yes_no(camera.anti_glare_light_off),
        or_dash(camera.light_actuator_id.as_deref()),
        yes_no(camera.allow_machine_actuators),
        yes_no(camera.suspend_preview_in_tasks),
        yes_no(camera.auto_visible),
        yes_no(camera.shown_in_multi_camera_view)
    )
}

fn format_reference_camera_capture(camera: &ReferenceCamera) -> String {
    format!(
        "retries {}; timeout {} ms; focus {}; source URI {}; device index {}; preferred size {} × {}; capture properties {}",
        camera.capture_try_count,
        camera.capture_try_timeout_ms,
        focus_sensing_method_label(camera.focus_sensing_method),
        or_dash(camera.source_uri.as_deref()),
        format_optional_i32(camera.device_index),
        format_optional_u32(camera.preferred_width),
        format_optional_u32(camera.preferred_height),
        camera.capture_properties.len()
    )
}

fn format_reference_camera_settling(camera: &ReferenceCamera) -> String {
    format!(
        "method {}; time {} ms; timeout {} ms; threshold {:.3}; debounce {}; full color {}; gaussian blur {}; gradients {}; mask circle {:.3}; contrast enhance {:.3}; diagnostics {}",
        camera_settle_method_label(camera.settle_method),
        camera.settle_time_ms,
        camera.settle_timeout_ms,
        camera.settle_threshold,
        camera.settle_debounce,
        yes_no(camera.settle_full_color),
        camera.settle_gaussian_blur,
        yes_no(camera.settle_gradients),
        camera.settle_mask_circle,
        camera.settle_contrast_enhance,
        yes_no(camera.settle_diagnostics)
    )
}

fn format_reference_camera_calibration(camera: &ReferenceCamera) -> String {
    let mut parts = vec![format!(
        "lens {} ({} matrix value(s), {} distortion value(s))",
        yes_no(camera.calibration.enabled),
        camera.calibration.camera_matrix.len(),
        camera.calibration.distortion_coefficients.len()
    )];
    match &camera.advanced_calibration {
        Some(advanced) => parts.push(format!(
            "advanced {} (valid {}, data available {}, alpha {}%, matrix {} value(s), distortion {} value(s), rectification {} value(s), calibrated offsets {})",
            yes_no(advanced.enabled),
            yes_no(advanced.valid),
            yes_no(advanced.data_available),
            advanced.alpha_percent,
            advanced.camera_matrix.len(),
            advanced.distortion_coefficients.len(),
            advanced.rectification_matrix.len(),
            format_optional_model_location(advanced.calibrated_offsets)
        )),
        None => parts.push("advanced none".to_owned()),
    }
    parts.join("; ")
}

fn format_nozzle_tip_summary(tip: &NozzleTip) -> String {
    let mut parts = Vec::new();
    parts.push(format!(
        "pick/place dwell {} / {} ms",
        tip.pick_dwell_milliseconds, tip.place_dwell_milliseconds
    ));
    parts.push(format!(
        "part diameter {} to {}, max height {}, pick tolerance {}",
        tip.min_part_diameter, tip.max_part_diameter, tip.max_part_height, tip.max_pick_tolerance
    ));
    if tip.push_and_drag_allowed {
        parts.push("push and drag allowed".to_owned());
    }
    if tip.calibration.enabled {
        parts.push(format!(
            "calibration enabled ({})",
            runout_compensation_label(tip.calibration.runout_compensation_algorithm)
        ));
    } else {
        parts.push("calibration disabled".to_owned());
    }
    if let Some(pipeline) = &tip.calibration.pipeline {
        parts.push(format!("{} calibration stage(s)", pipeline.stages.len()));
    }
    if !tip.calibration.runout_compensation_lookup.is_empty() {
        parts.push(format!(
            "{} runout record(s)",
            tip.calibration.runout_compensation_lookup.len()
        ));
    }
    parts.join("; ")
}

fn format_nozzle_tip_changer(tip: &NozzleTip) -> String {
    let mut actuators = Vec::new();
    for (step, name) in [
        ("1", &tip.changer_actuator_post_step_one),
        ("2", &tip.changer_actuator_post_step_two),
        ("3", &tip.changer_actuator_post_step_three),
    ] {
        if let Some(name) = name {
            actuators.push(format!("step {step} {name}"));
        }
    }
    let post_steps = if actuators.is_empty() {
        "none".to_owned()
    } else {
        actuators.join(", ")
    };
    format!(
        "speeds {:.2}x / {:.2}x / {:.2}x; start {}; mid {}; mid 2 {}; end {}; touch {}; post-step actuators {post_steps}",
        tip.changer_start_to_mid_speed,
        tip.changer_mid_to_mid2_speed,
        tip.changer_mid2_to_end_speed,
        format_model_location(tip.changer_start_location),
        format_model_location(tip.changer_mid_location),
        format_model_location(tip.changer_mid_location_2),
        format_model_location(tip.changer_end_location),
        format_model_location(tip.touch_location)
    )
}

fn format_nozzle_tip_part_detection(tip: &NozzleTip) -> String {
    format!(
        "part on {} (after pick {}, align {}, before place {}); part off {} (after place {}, before pick {}); blow-off level {:.3}; probing {} ms; dwell {} ms",
        vacuum_method_label(tip.method_part_on),
        yes_no(tip.part_on_check_after_pick),
        yes_no(tip.part_on_check_align),
        yes_no(tip.part_on_check_before_place),
        vacuum_method_label(tip.method_part_off),
        yes_no(tip.part_off_check_after_place),
        yes_no(tip.part_off_check_before_pick),
        tip.place_blow_off_level,
        tip.part_off_probing_milliseconds,
        tip.part_off_dwell_milliseconds
    )
}

fn format_nozzle_tip_calibration(tip: &NozzleTip) -> String {
    let calibration = &tip.calibration;
    let mut parts = vec![format!(
        "{}; algorithm {}; recalibration {}; background {}",
        yes_no(calibration.enabled),
        runout_compensation_label(calibration.runout_compensation_algorithm),
        recalibration_trigger_label(calibration.recalibration_trigger),
        background_calibration_label(calibration.background_calibration_method)
    )];
    parts.push(format!(
        "angle {} to {} in {} step(s), {} misdetection(s) allowed",
        calibration.angle_start,
        calibration.angle_stop,
        calibration.angle_subdivisions,
        calibration.allow_misdetections
    ));
    parts.push(format!(
        "vision calibration {} (trigger {}, z trigger {}, max passes {}, tolerance {}, z adjust {})",
        vision_calibration_label(tip.vision_calibration),
        vision_calibration_trigger_label(tip.vision_calibration_trigger),
        z_calibration_trigger_label(tip.z_calibration_trigger),
        tip.vision_calibration_max_passes,
        tip.vision_calibration_tolerance,
        tip.vision_calibration_z_adjust
    ));
    if let Some(pipeline) = &calibration.pipeline {
        parts.push(format!(
            "{} calibration pipeline stage(s)",
            pipeline.stages.len()
        ));
    }
    parts.join("; ")
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn vacuum_method_label(method: VacuumMeasurementMethod) -> &'static str {
    match method {
        VacuumMeasurementMethod::None => "None",
        VacuumMeasurementMethod::Absolute => "Absolute",
        VacuumMeasurementMethod::Difference => "Difference",
    }
}

fn runout_compensation_label(algorithm: RunoutCompensationAlgorithm) -> &'static str {
    match algorithm {
        RunoutCompensationAlgorithm::Model => "Model",
        RunoutCompensationAlgorithm::ModelAffine => "ModelAffine",
        RunoutCompensationAlgorithm::ModelNoOffset => "ModelNoOffset",
        RunoutCompensationAlgorithm::ModelNoOffsetAffine => "ModelNoOffsetAffine",
        RunoutCompensationAlgorithm::ModelCameraOffset => "ModelCameraOffset",
        RunoutCompensationAlgorithm::ModelCameraOffsetAffine => "ModelCameraOffsetAffine",
        RunoutCompensationAlgorithm::Table => "Table",
    }
}

fn recalibration_trigger_label(trigger: RecalibrationTrigger) -> &'static str {
    match trigger {
        RecalibrationTrigger::NozzleTipChange => "NozzleTipChange",
        RecalibrationTrigger::NozzleTipChangeInJob => "NozzleTipChangeInJob",
        RecalibrationTrigger::MachineHome => "MachineHome",
        RecalibrationTrigger::Manual => "Manual",
    }
}

fn background_calibration_label(method: BackgroundCalibrationMethod) -> &'static str {
    match method {
        BackgroundCalibrationMethod::None => "None",
        BackgroundCalibrationMethod::Brightness => "Brightness",
        BackgroundCalibrationMethod::BrightnessAndKeyColor => "BrightnessAndKeyColor",
    }
}

fn vision_calibration_label(calibration: VisionCalibration) -> &'static str {
    match calibration {
        VisionCalibration::None => "None",
        VisionCalibration::FirstLocation => "FirstLocation",
        VisionCalibration::SecondLocation => "SecondLocation",
        VisionCalibration::ThirdLocation => "ThirdLocation",
        VisionCalibration::LastLocation => "LastLocation",
        VisionCalibration::TouchLocation => "TouchLocation",
    }
}

fn vision_calibration_trigger_label(trigger: VisionCalibrationTrigger) -> &'static str {
    match trigger {
        VisionCalibrationTrigger::Manual => "Manual",
        VisionCalibrationTrigger::MachineHome => "MachineHome",
        VisionCalibrationTrigger::NozzleTipChange => "NozzleTipChange",
    }
}

fn z_calibration_trigger_label(trigger: ZCalibrationTrigger) -> &'static str {
    match trigger {
        ZCalibrationTrigger::Manual => "Manual",
        ZCalibrationTrigger::MachineHome => "MachineHome",
        ZCalibrationTrigger::NozzleTipChange => "NozzleTipChange",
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
    use super::{
        MainPanel, feeder_display_details, format_dimensions, format_model_location,
        format_nozzle_tip_calibration, format_nozzle_tip_changer, format_nozzle_tip_part_detection,
        format_nozzle_tip_summary, format_reference_actuator_axes,
        format_reference_actuator_coordination, format_reference_actuator_interlock,
        format_reference_actuator_profiles, format_reference_actuator_states,
        format_reference_actuator_summary, format_reference_actuator_values,
        format_reference_axis_backlash, format_reference_axis_limits,
        format_reference_axis_mapped_cam, format_reference_axis_motion,
        format_reference_axis_summary, format_reference_axis_transform,
        format_reference_camera_calibration, format_reference_camera_capture,
        format_reference_camera_mounting, format_reference_camera_optics,
        format_reference_camera_settling, format_reference_camera_summary,
        format_reference_camera_transform, format_reference_driver_async,
        format_reference_driver_axes, format_reference_driver_commands,
        format_reference_driver_communications, format_reference_driver_motion_rates,
        format_reference_driver_summary, format_reference_head_children,
        format_reference_head_fiducials, format_reference_head_homing,
        format_reference_head_limits, format_reference_head_summary,
        format_reference_nozzle_actuators, format_reference_nozzle_axes,
        format_reference_nozzle_summary, format_vision_pipeline_summary,
        format_vision_pipeline_validation, sorted_configured_feeders, sorted_feeders,
        sorted_nozzle_tips, sorted_reference_actuators, sorted_reference_cameras,
        sorted_reference_drivers, sorted_reference_heads, sorted_reference_nozzles,
        vision_catalog_summary, vision_stage_catalog_status, vision_stage_count,
    };
    use openpnp::configuration::Configuration;
    use openpnp::model::{
        LengthUnit, Location, NozzleTip, ReferenceActuator, ReferenceAxis, ReferenceCamera,
        ReferenceDriver, ReferenceHead, ReferenceNozzle, VisionSettings,
    };
    use openpnp::spi::concrete::ConfigMachine;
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
    fn formats_nozzle_tip_summary_without_panicking() {
        let tip = NozzleTip::from_xml(
            r#"<nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip"
                id="NT1" name="Tip 1" pick-dwell-milliseconds="25"
                place-dwell-milliseconds="40" is-push-and-drag-allowed="true">
                <changer-start-to-mid-speed>1.5</changer-start-to-mid-speed>
                <changer-actuator-post-step-one>Release</changer-actuator-post-step-one>
                <calibration enabled="true" version="2.1"
                    runout-compensation-algorithm="ModelAffine"
                    recalibration-trigger="Manual">
                    <pipeline><stages>
                        <cv-stage class="example.Threshold" name="0"/>
                        <cv-stage class="example.DetectCircles" name="results"/>
                    </stages></pipeline>
                    <runout-compensation-lookup>
                        <entry><string>N1</string>
                            <runout-compensation class="example.Model" center-x="0" center-y="0" radius="0.1" phase-shift="0" units="Millimeters"/>
                        </entry>
                    </runout-compensation-lookup>
                </calibration>
                <method-part-on>Absolute</method-part-on>
                <method-part-off>Difference</method-part-off>
            </nozzle-tip>"#,
        )
        .unwrap();
        let summary = format_nozzle_tip_summary(&tip);
        assert!(summary.contains("pick/place dwell 25 / 40 ms"));
        assert!(summary.contains("push and drag allowed"));
        assert!(summary.contains("calibration enabled (ModelAffine)"));
        assert!(summary.contains("2 calibration stage(s)"));
        assert!(summary.contains("1 runout record(s)"));
        let changer = format_nozzle_tip_changer(&tip);
        assert!(changer.contains("speeds 1.50x"));
        assert!(changer.contains("step 1 Release"));
        let detection = format_nozzle_tip_part_detection(&tip);
        assert!(detection.contains("part on Absolute"));
        assert!(detection.contains("part off Difference"));
        let calibration = format_nozzle_tip_calibration(&tip);
        assert!(calibration.contains("algorithm ModelAffine"));
        assert!(calibration.contains("recalibration Manual"));
        assert!(calibration.contains("2 calibration pipeline stage(s)"));

        let minimal = NozzleTip::from_xml(r#"<nozzle-tip id="Bare"/>"#).unwrap();
        assert!(!format_nozzle_tip_summary(&minimal).is_empty());
        assert!(!format_nozzle_tip_changer(&minimal).is_empty());
        assert!(!format_nozzle_tip_part_detection(&minimal).is_empty());
        assert!(!format_nozzle_tip_calibration(&minimal).is_empty());
    }

    #[test]
    fn summarizes_vision_stage_catalog_validation_and_statuses() {
        let catalog = vision_catalog_summary();
        assert!(catalog.contains("descriptor(s)"));
        assert!(catalog.contains("executable"));
        assert!(catalog.contains("not executable"));

        let settings = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.BottomVisionSettings" id="B" enabled="true">
                    <cv-pipeline><stages>
                        <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold" name="binary"
                            threshold="120" future-option="keep"/>
                        <cv-stage class="example.CustomStage" name="custom"/>
                    </stages></cv-pipeline>
                </visionSettings>
            </openpnp-vision-settings>"#,
        )
        .unwrap();
        let pipeline = settings[0].pipeline.as_ref().unwrap();
        let (known, execution) = vision_stage_catalog_status(&pipeline.stages[0]);
        assert!(known.contains("known"));
        assert!(known.contains("Threshold"));
        assert_eq!(execution, "ported: stage execution is ported");
        let (known, execution) = vision_stage_catalog_status(&pipeline.stages[1]);
        assert_eq!(known, "unknown");
        assert!(execution.contains("unknown stage class"));

        let validation = format_vision_pipeline_validation(pipeline);
        assert!(validation.contains("known stage(s)"));
        assert!(validation.contains("custom"));
        assert!(validation.contains("future-option"));
    }

    #[test]
    fn summarizes_saved_vision_pipelines_and_sorts_tips() {
        let settings = VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.BottomVisionSettings" id="B" enabled="true">
                    <cv-pipeline><stages>
                        <cv-stage class="example.A" name="one"/>
                        <cv-stage class="example.B" name="two" enabled="false"/>
                    </stages></cv-pipeline>
                </visionSettings>
            </openpnp-vision-settings>"#,
        )
        .unwrap();
        assert_eq!(vision_stage_count(&settings[0]), 2);
        let summary = format_vision_pipeline_summary(&settings[0]);
        assert!(summary.contains("kind Bottom"));
        assert!(summary.contains("2 stage(s)"));

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let tips = sorted_nozzle_tips(&configuration);
        assert_eq!(tips.len(), 3);
        assert_eq!(tips[0].id, "NT1");
        assert!(tips.windows(2).all(|pair| pair[0].id <= pair[1].id));

        let machine = ConfigMachine::from_configuration(&configuration);
        let feeders = sorted_configured_feeders(&machine);
        assert!(
            feeders
                .windows(2)
                .all(|pair| { pair[0].configured_id() <= pair[1].configured_id() })
        );
    }

    #[test]
    fn summarizes_reference_nozzles_and_cameras_without_panicking() {
        let nozzle = ReferenceNozzle::from_xml(
            r#"<nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1"
                name="Nozzle 1" rotation-mode="PlacementAngle"
                pick-dwell-milliseconds="5" place-dwell-milliseconds="7"
                changer-enabled="true" current-nozzle-tip-id="NT1"
                axis-X-id="AX" axis-Y-id="AY" axis-Z-id="AZ" axis-rotation-id="AR"
                max-pick-articulation-angle="10" max-alignment-articulation-angle="20"
                version="200">
                <head-offsets units="Millimeters" x="1" y="2" z="3" rotation="0"/>
                <vacuum-actuator-name>VA</vacuum-actuator-name>
                <vacuum-sense-actuator-name>VS</vacuum-sense-actuator-name>
                <blow-off-actuator-name>BO</blow-off-actuator-name>
                <compatible-nozzle-tip-ids>
                    <string>NT1</string>
                    <string>NT2</string>
                </compatible-nozzle-tip-ids>
                <bottom-camera-offsets>
                    <entry><string>C2</string>
                        <location units="Millimeters" x="3" y="4" z="0" rotation="0"/>
                    </entry>
                </bottom-camera-offsets>
            </nozzle>"#,
        )
        .unwrap();
        let summary = format_reference_nozzle_summary(&nozzle);
        assert!(summary.contains("PlacementAngle"));
        assert!(summary.contains("pick/place dwell 5 / 7 ms"));
        assert!(summary.contains("changer yes"));
        assert!(summary.contains("loaded tip NT1"));
        let axes = format_reference_nozzle_axes(&nozzle);
        assert!(axes.contains("X AX"));
        assert!(axes.contains("head offsets"));
        assert!(axes.contains("articulation pick 10°"));
        let actuators = format_reference_nozzle_actuators(&nozzle);
        assert!(actuators.contains("vacuum VA"));
        assert!(actuators.contains("vacuum sense VS"));
        assert!(actuators.contains("blow-off BO"));
        assert!(actuators.contains("version 200"));

        let bare_nozzle = ReferenceNozzle::from_xml(r#"<nozzle id="Bare"/>"#).unwrap();
        assert!(!format_reference_nozzle_summary(&bare_nozzle).is_empty());
        assert!(!format_reference_nozzle_axes(&bare_nozzle).is_empty());
        assert!(!format_reference_nozzle_actuators(&bare_nozzle).is_empty());

        let camera = ReferenceCamera::from_xml(
            r#"<camera class="org.openpnp.machine.reference.camera.ImageCamera" id="C1"
                name="Camera 1" looking="Up" width="640" height="480" fps="24.5"
                rotation="90" flip-x="true" offset-x="2" offset-y="3"
                crop-width="10" crop-height="20" scale-width="30" scale-height="40"
                deinterlace="true" capture-try-count="4" capture-try-timeout-ms="500"
                focus-sensing-method="AutoFocus" settle-method="Mean"
                settle-time-ms="250" settle-threshold="0.8" device-index="2"
                preferred-width="1024" preferred-height="768">
                <head-offsets units="Millimeters" x="10" y="20" z="30" rotation="0"/>
                <units-per-pixel units="Millimeters" x="0.05" y="0.05" z="0" rotation="0"/>
                <calibration enabled="true">
                    <camera-matrix>1 0 0 0 1 0 0 0 1</camera-matrix>
                    <distortion-coefficients>0 0 0 0 0</distortion-coefficients>
                </calibration>
            </camera>"#,
        )
        .unwrap();
        let summary = format_reference_camera_summary(&camera);
        assert!(summary.contains("Up"));
        assert!(summary.contains("640 × 480"));
        assert!(summary.contains("24.5 fps"));
        assert!(format_reference_camera_mounting(&camera).contains("head offsets"));
        assert!(format_reference_camera_optics(&camera).contains("units/pixel"));
        let transform = format_reference_camera_transform(&camera);
        assert!(transform.contains("rotation 90°"));
        assert!(transform.contains("flip X yes"));
        let capture = format_reference_camera_capture(&camera);
        assert!(capture.contains("retries 4"));
        assert!(capture.contains("focus AutoFocus"));
        assert!(capture.contains("1024 × 768"));
        let settling = format_reference_camera_settling(&camera);
        assert!(settling.contains("method Mean"));
        assert!(settling.contains("threshold 0.800"));
        let calibration = format_reference_camera_calibration(&camera);
        assert!(calibration.contains("lens yes (9 matrix value(s), 5 distortion value(s))"));
        assert!(calibration.contains("advanced none"));

        let bare_camera = ReferenceCamera::from_xml(r#"<camera id="Bare"/>"#).unwrap();
        assert!(!format_reference_camera_summary(&bare_camera).is_empty());
        assert!(!format_reference_camera_mounting(&bare_camera).is_empty());
        assert!(!format_reference_camera_optics(&bare_camera).is_empty());
        assert!(!format_reference_camera_transform(&bare_camera).is_empty());
        assert!(!format_reference_camera_capture(&bare_camera).is_empty());
        assert!(!format_reference_camera_settling(&bare_camera).is_empty());
        assert!(!format_reference_camera_calibration(&bare_camera).is_empty());

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let nozzles = sorted_reference_nozzles(&configuration);
        assert_eq!(nozzles.len(), 2);
        assert!(nozzles.windows(2).all(|pair| pair[0].id <= pair[1].id));
        let cameras = sorted_reference_cameras(&configuration);
        assert_eq!(cameras.len(), 2);
        assert!(cameras.windows(2).all(|pair| pair[0].id <= pair[1].id));
    }

    #[test]
    fn summarizes_reference_heads_and_actuators_without_panicking() {
        let head = ReferenceHead::from_xml(
            r#"<head id="H1" name="Head One"
                class="org.openpnp.machine.reference.ReferenceHead"
                visual-homing-method="ResetToFiducialLocation"
                vacuum-pump-control="KeepRunning" pump-on-wait-milliseconds="250"
                nozzle-solution="DualCam" nozzle-solutions-multiplier="2">
                <park-location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
                <soft-limits-enabled>true</soft-limits-enabled>
                <min-location units="Millimeters" x="0" y="0" z="-50" rotation="0"/>
                <max-location units="Millimeters" x="200" y="200" z="0" rotation="360"/>
                <z-probe-actuator-name>Probe</z-probe-actuator-name>
                <pump-actuator-name>Pump</pump-actuator-name>
                <homing-fiducial-location units="Millimeters" x="1" y="2" z="0" rotation="0"/>
                <calibration-primary-fiducial-location units="Millimeters" x="3" y="4" z="0" rotation="0"/>
                <calibration-primary-fiducial-diameter value="1.5" units="Millimeters"/>
                <calibration-secondary-fiducial-location units="Millimeters" x="5" y="6" z="0" rotation="0"/>
                <calibration-secondary-fiducial-diameter value="2" units="Millimeters"/>
                <calibration-test-object-diameter value="3" units="Millimeters"/>
                <nozzles><nozzle id="N1"/></nozzles>
                <cameras><camera id="C1"/></cameras>
                <actuators><actuator id="A1"/></actuators>
            </head>"#,
        )
        .unwrap();
        let summary = format_reference_head_summary(&head);
        assert!(summary.contains("ResetToFiducialLocation"));
        assert!(summary.contains("KeepRunning"));
        assert!(summary.contains("1 nozzle(s), 1 camera(s), 1 actuator(s)"));
        assert!(format_reference_head_homing(&head).contains("pump wait 250 ms"));
        let limits = format_reference_head_limits(&head);
        assert!(limits.contains("soft limits yes"));
        assert!(limits.contains("min"));
        let fiducials = format_reference_head_fiducials(&head);
        assert!(fiducials.contains("diameter 1.5"));
        assert!(fiducials.contains("test object diameter 3"));
        let children = format_reference_head_children(&head);
        assert!(children.contains("DualCam (multiplier 2)"));
        assert!(children.contains("nozzles [N1]"));

        let bare_head = ReferenceHead::from_xml(r#"<head id="Bare"/>"#).unwrap();
        assert!(!format_reference_head_summary(&bare_head).is_empty());
        assert!(!format_reference_head_homing(&bare_head).is_empty());
        assert!(!format_reference_head_limits(&bare_head).is_empty());
        assert!(!format_reference_head_fiducials(&bare_head).is_empty());
        assert!(!format_reference_head_children(&bare_head).is_empty());

        let actuator = ReferenceActuator::from_xml(
            r#"<actuator id="A1" name="Actuator One"
                class="org.openpnp.machine.reference.ReferenceActuator"
                driver-id="D1" index="2" version="1.1" value-type="Double"
                value-type-confirmed="true" default-on-double="2.5"
                default-on-string="on" default-off-double="0" default-off-string="off"
                interlock-actuator="true" coordinated-before-actuate-enum="WaitForStillstand"
                coordinated-after-actuate-enum="CommandStillstand"
                coordinated-before-read-enum="None"
                enabled-actuation="ActuateOn" homed-actuation="ActuateOff"
                disabled-actuation="AssumeUnknown" axis-X-id="AX" axis-Y-id="AY"
                axis-Z-id="AZ" axis-rotation-id="AR">
                <head-offsets units="Millimeters" x="1" y="2" z="3" rotation="4"/>
                <safe-z value="9" units="Millimeters"/>
                <interlock-monitor interlock-type="SignalAxesParked"
                    interlock-axis1-id="AX" confirmation-good-min="0"
                    confirmation-good-max="10" confirmation-pattern="ok"
                    confirmation-by-regex="true" conditional-actuator-id="A2"
                    conditional-actuator-state="SwitchedOff"
                    conditional-speed-min="0" conditional-speed-max="100"/>
                <actuator-profiles actuator1-id="A1" actuator2-id="A2">
                    <profile name="P1" default-on="true" default-off="false">
                        <value1 class="java.lang.Double">1.0</value1>
                        <value2 class="java.lang.String">two</value2>
                    </profile>
                </actuator-profiles>
            </actuator>"#,
        )
        .unwrap();
        let summary = format_reference_actuator_summary(&actuator);
        assert!(summary.contains("driver D1 index 2"));
        assert!(summary.contains("type Double"));
        assert!(summary.contains("1 profile(s)"));
        let values = format_reference_actuator_values(&actuator);
        assert!(values.contains("version 1.1"));
        assert!(values.contains("on double 2.5 string on"));
        let coordination = format_reference_actuator_coordination(&actuator);
        assert!(coordination.contains("before actuate WaitForStillstand"));
        assert!(coordination.contains("after actuate CommandStillstand"));
        let interlock = format_reference_actuator_interlock(&actuator);
        assert!(interlock.contains("interlock actuator yes"));
        assert!(interlock.contains("monitor type SignalAxesParked"));
        assert!(interlock.contains("conditional A2 is SwitchedOff"));
        let states = format_reference_actuator_states(&actuator);
        assert!(states.contains("enabled ActuateOn"));
        assert!(states.contains("disabled AssumeUnknown"));
        let axes = format_reference_actuator_axes(&actuator);
        assert!(axes.contains("X AX"));
        assert!(axes.contains("safe Z 9"));
        let profiles = format_reference_actuator_profiles(&actuator);
        assert!(profiles.contains("linked actuators [A1, A2, -, -, -, -]"));
        assert!(profiles.contains("P1 (default on yes, off no, 2 value(s))"));

        let bare_actuator = ReferenceActuator::from_xml(r#"<actuator id="Bare"/>"#).unwrap();
        assert!(!format_reference_actuator_summary(&bare_actuator).is_empty());
        assert!(!format_reference_actuator_values(&bare_actuator).is_empty());
        assert!(!format_reference_actuator_coordination(&bare_actuator).is_empty());
        assert!(!format_reference_actuator_interlock(&bare_actuator).is_empty());
        assert!(!format_reference_actuator_states(&bare_actuator).is_empty());
        assert!(!format_reference_actuator_axes(&bare_actuator).is_empty());
        assert_eq!(format_reference_actuator_profiles(&bare_actuator), "none");

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let heads = sorted_reference_heads(&configuration);
        assert!(!heads.is_empty());
        assert!(heads.windows(2).all(|pair| pair[0].id <= pair[1].id));
        let actuators = sorted_reference_actuators(&configuration);
        assert!(!actuators.is_empty());
        assert!(actuators.windows(2).all(|pair| pair[0].id <= pair[1].id));
    }

    #[test]
    fn summarizes_reference_drivers_and_feeder_details_without_panicking() {
        let driver = ReferenceDriver::from_xml(
            r#"<driver class="org.openpnp.machine.reference.driver.GcodeAsyncDriver"
                id="D1" name="Async" motion-control-type="Simulated3rdOrderControl"
                communications="tcp" units="Inches" max-feed-rate="1200"
                connecting-wait="false" supporting-pre-move="false"
                writer-polling-interval="250" writer-queue-timeout="90000"
                max-commands-queued="250" interpolation-max-steps="64"
                interpolation-jerk-steps="8" interpolation-time-step="0.002"
                interpolation-min-step="8">
              <serial line-ending-type="CRLF" port-name="COM7" baud="57600"
                  flow-control="RtsCts" data-bits="Seven" stop-bits="Two" parity="Even"/>
              <tcp line-ending-type="CR" ip-address="192.168.1.20" port="2323"/>
              <homing-fiducial-location units="Millimeters" x="1" y="2" z="3" rotation="4"/>
              <detected-firmware>FIRMWARE_NAME:Test</detected-firmware>
              <command type="MOVE_TO_COMMAND" head-mountable-id="N1"><text>G1</text></command>
              <command type="COMMAND_CONFIRM_REGEX"><text>^ok</text></command>
              <axes><axis id="AX1"/></axes>
              <junction-deviation value="0.05" units="Millimeters"/>
            </driver>"#,
        )
        .unwrap();
        let summary = format_reference_driver_summary(&driver);
        assert!(summary.contains("GcodeAsyncDriver"));
        assert!(summary.contains("communications tcp"));
        assert!(summary.contains("Simulated3rdOrderControl"));
        assert!(summary.contains("2 command(s)"));
        assert!(summary.contains("1 axis binding(s)"));
        let communications = format_reference_driver_communications(&driver);
        assert!(communications.contains("selected tcp"));
        assert!(communications.contains("serial port COM7 baud 57600"));
        assert!(communications.contains("data bits 7"));
        assert!(communications.contains("parity Even"));
        assert!(communications.contains("tcp 192.168.1.20:2323 line ending CR"));
        let motion = format_reference_driver_motion_rates(&driver);
        assert!(motion.contains("motion Simulated3rdOrderControl"));
        assert!(motion.contains("units \""));
        assert!(motion.contains("max feed 1200"));
        assert!(motion.contains("pre-move no"));
        assert!(motion.contains("firmware FIRMWARE_NAME:Test"));
        let async_settings = format_reference_driver_async(&driver);
        assert!(async_settings.contains("async yes"));
        assert!(async_settings.contains("polling 250 ms"));
        assert!(async_settings.contains("max queued 250"));
        assert!(async_settings.contains("junction deviation 0.050mm"));
        let commands = format_reference_driver_commands(&driver);
        assert!(commands.contains("2 command(s): MOVE_TO_COMMAND [N1], COMMAND_CONFIRM_REGEX"));
        assert_eq!(format_reference_driver_axes(&driver), "AX1");

        let bare_driver = ReferenceDriver::from_xml(
            r#"<driver class="org.openpnp.machine.reference.driver.NullDriver" id="Bare"/>"#,
        )
        .unwrap();
        assert!(!format_reference_driver_summary(&bare_driver).is_empty());
        assert!(!format_reference_driver_communications(&bare_driver).is_empty());
        assert!(!format_reference_driver_motion_rates(&bare_driver).is_empty());
        assert!(!format_reference_driver_async(&bare_driver).is_empty());
        assert_eq!(format_reference_driver_commands(&bare_driver), "none");
        assert_eq!(format_reference_driver_axes(&bare_driver), "-");

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let drivers = sorted_reference_drivers(&configuration);
        assert!(!drivers.is_empty());
        assert!(drivers.windows(2).all(|pair| pair[0].id <= pair[1].id));
        let details = feeder_display_details(&configuration);
        let feeder = details.get("f0805-1k").unwrap();
        assert_eq!(feeder.class_name.as_deref(), Some("ReferenceAutoFeeder"));
        assert_eq!(feeder.feed_options.as_deref(), Some("Normal"));
        assert!(
            feeder
                .location
                .as_deref()
                .is_some_and(|location| location.contains("x 145.0"))
        );
        assert!(
            feeder
                .saved_state
                .iter()
                .any(|state| state == "feed-retry-count 3")
        );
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
    fn summarizes_reference_axes_without_panicking() {
        let controller = ReferenceAxis::from_xml(
            r#"<axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis"
                id="AX1" name="Lift" type="Z" driver-id="D1" letter="U"
                version="2.0" backlash-compensation-method="DirectionalSneakUp"
                backlash-speed-factor="0.4" limit-rotation="true"
                wrap-around-rotation="true" invert-linear-rotational="true"
                soft-limit-low-enabled="true" soft-limit-high-enabled="true"
                safe-zone-low-enabled="true" safe-zone-high-enabled="true">
              <home-coordinate value="0.5" units="Millimeters"/>
              <acceptable-tolerance value="1" units="Millimeters"/>
              <backlash-offset value="0.25" units="Millimeters"/>
              <sneak-up-offset value="0.1" units="Millimeters"/>
              <soft-limit-low value="-5" units="Millimeters"/>
              <soft-limit-high value="100" units="Millimeters"/>
              <safe-zone-low value="-1" units="Millimeters"/>
              <safe-zone-high value="90" units="Millimeters"/>
              <feedrate-per-second value="10" units="Millimeters"/>
              <acceleration-per-second-2 value="20" units="Millimeters"/>
              <jerk-per-second-3 value="30" units="Millimeters"/>
              <resolution>0.005</resolution>
              <pre-move-command>G4 P10</pre-move-command>
            </axis>"#,
        )
        .unwrap();
        let summary = format_reference_axis_summary(&controller);
        assert!(summary.contains("Controller"));
        assert!(summary.contains("type Z"));
        assert!(summary.contains("driver D1"));
        assert!(summary.contains("letter U"));
        let motion = format_reference_axis_motion(&controller);
        assert!(motion.contains("feed"));
        assert!(motion.contains("pre-move G4 P10"));
        let limits = format_reference_axis_limits(&controller);
        assert!(limits.contains("soft low"));
        assert!(limits.contains("safe zone low"));
        let backlash = format_reference_axis_backlash(&controller);
        assert!(backlash.contains("DirectionalSneakUp"));
        assert!(backlash.contains("limit rotation yes"));
        assert!(format_reference_axis_transform(&controller).contains("mm coefficients"));
        assert!(!format_reference_axis_mapped_cam(&controller).is_empty());

        let transform = ReferenceAxis::from_xml(
            r#"<axis class="org.openpnp.machine.reference.axis.ReferenceLinearTransformAxis"
                id="T1" name="Tilt" type="Rotation" input-axis-Y-id="Y0"
                factor-x="1.0" factor-y="0.5" compensation="true">
              <offset value="2" units="Millimeters"/>
            </axis>"#,
        )
        .unwrap();
        let transform_details = format_reference_axis_transform(&transform);
        assert!(transform_details.contains("inputs X - Y Y0"));
        assert!(transform_details.contains("factors X 1 Y 0.5"));
        assert!(transform_details.contains("compensation yes"));
        assert!(transform_details.contains("mm coefficients"));

        let mapped = ReferenceAxis::from_xml(
            r#"<axis class="org.openpnp.machine.reference.axis.ReferenceMappedAxis"
                id="M1" type="X" input-axis-id="X0">
              <map-input-0 value="0" units="Millimeters"/>
              <map-output-0 value="10" units="Millimeters"/>
              <map-input-1 value="10" units="Millimeters"/>
              <map-output-1 value="0" units="Millimeters"/>
            </axis>"#,
        )
        .unwrap();
        let mapped_details = format_reference_axis_mapped_cam(&mapped);
        assert!(mapped_details.contains("mapped input X0"));
        assert!(mapped_details.contains("scale -1.000000"));

        let cam = ReferenceAxis::from_xml(
            r#"<axis class="org.openpnp.machine.reference.axis.ReferenceCamCounterClockwiseAxis"
                id="C1" type="Rotation" input-axis-id="X0">
              <cam-radius value="30" units="Millimeters"/>
              <cam-arms-angle>90</cam-arms-angle>
              <cam-wheel-radius value="2" units="Millimeters"/>
              <cam-wheel-gap value="0.5" units="Millimeters"/>
            </axis>"#,
        )
        .unwrap();
        let cam_details = format_reference_axis_mapped_cam(&cam);
        assert!(cam_details.contains("cam radius"));
        assert!(cam_details.contains("arms angle 90"));

        let bare = ReferenceAxis::from_xml(r#"<axis id="Bare"/>"#).unwrap();
        assert!(!format_reference_axis_summary(&bare).is_empty());
        assert!(!format_reference_axis_motion(&bare).is_empty());
        assert!(!format_reference_axis_limits(&bare).is_empty());
        assert!(!format_reference_axis_backlash(&bare).is_empty());
        assert!(!format_reference_axis_transform(&bare).is_empty());
        assert!(!format_reference_axis_mapped_cam(&bare).is_empty());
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
