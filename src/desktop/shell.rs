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

mod boards_panels;
mod feeders;
mod format;
mod issues_log;
mod machine;
mod parts_packages;
#[cfg(test)]
mod tests;
mod vision;
mod widgets;

use feeders::*;
use format::*;
#[cfg(test)]
use vision::*;
use widgets::*;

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
}
