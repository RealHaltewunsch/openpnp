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

use super::Desktop;
use crate::commands::{AppCommand, CommandQueue};
use crate::theme::{AMBER, MUTED, SURFACE};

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

pub(super) use crate::dock::MainPanel;

struct DesktopTabViewer<'a> {
    app: &'a mut Desktop,
    commands: &'a mut CommandQueue,
}

impl egui_dock::TabViewer for DesktopTabViewer<'_> {
    type Tab = MainPanel;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.label().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        self.app.show_panel_tab(*tab, ui, self.commands);
    }

    fn closeable(&mut self, tab: &mut Self::Tab) -> bool {
        *tab != MainPanel::Job
    }
}

impl Desktop {
    pub(super) fn show_shell(&mut self, ctx: &egui::Context, commands: &mut CommandQueue) {
        self.show_toolbar(ctx, commands);
        self.show_error(ctx, commands);
        self.show_dock(ctx, commands);
    }

    fn show_dock(&mut self, ctx: &egui::Context, commands: &mut CommandQueue) {
        let mut dock_state = self.ui.dock.take_state();
        {
            let mut viewer = DesktopTabViewer {
                app: self,
                commands,
            };
            egui::CentralPanel::default().show(ctx, |ui| {
                let style = crate::theme::dock_style(ui.style().as_ref());
                egui_dock::DockArea::new(&mut dock_state)
                    .style(style)
                    .show_close_buttons(true)
                    .show_inside(ui, &mut viewer);
            });
        }
        self.ui.dock.restore_state(dock_state);
    }

    pub(super) fn show_panel_tab(
        &mut self,
        panel: MainPanel,
        ui: &mut egui::Ui,
        commands: &mut CommandQueue,
    ) {
        match panel {
            MainPanel::Job => self.show_job_panel(ui, commands),
            MainPanel::Boards => self.show_boards_panel(ui, commands),
            MainPanel::Panels => self.show_panels_panel(ui, commands),
            MainPanel::Parts => self.show_parts_panel(ui, commands),
            MainPanel::Packages => self.show_packages_panel(ui, commands),
            MainPanel::Vision => self.show_vision_panel(ui, commands),
            MainPanel::Feeders => self.show_feeders_panel(ui, commands),
            MainPanel::MachineSetup => self.show_machine_setup_panel(ui, commands),
            MainPanel::IssuesAndSolutions => self.show_issues_panel(ui, commands),
            MainPanel::Log => self.show_log_panel(ui, commands),
        }
    }

    fn show_toolbar(&mut self, ctx: &egui::Context, commands: &mut CommandQueue) {
        egui::TopBottomPanel::top("job_toolbar")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("OpenPnP").size(23.0).strong());
                    ui.separator();
                    ui.menu_button("Job", |ui| {
                        if ui.button("Open job…").clicked() {
                            ui.close_menu();
                            commands.push(AppCommand::OpenJob);
                        }
                        if ui
                            .add_enabled(!self.edits.is_empty(), egui::Button::new("Save copy…"))
                            .clicked()
                        {
                            ui.close_menu();
                            commands.push(AppCommand::SaveCopy);
                        }
                        if ui
                            .add_enabled(
                                !self.edits.is_empty(),
                                egui::Button::new("Discard changes"),
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            commands.push(AppCommand::DiscardChanges);
                        }
                        if ui
                            .add_enabled(self.job.is_some(), egui::Button::new("Simulate…"))
                            .clicked()
                        {
                            ui.close_menu();
                            commands.push(AppCommand::Simulate {
                                with_measurements: false,
                            });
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
                            commands.push(AppCommand::RecoverLiveJob);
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
                                commands.push(AppCommand::RunOnMachine);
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
                            commands.push(AppCommand::Simulate {
                                with_measurements: true,
                            });
                        }
                    });
                    ui.menu_button("View", |ui| {
                        for panel in MainPanel::ALL {
                            if ui.button(panel.label()).clicked() {
                                ui.close_menu();
                                commands.push(AppCommand::ShowPanel(panel));
                            }
                        }
                        ui.separator();
                        if ui.button("Reset layout").clicked() {
                            ui.close_menu();
                            commands.push(AppCommand::ResetLayout);
                        }
                    });
                    ui.menu_button("Machine", |ui| {
                        if let Some(directory) = self.config_directory.clone() {
                            ui.label(directory.display().to_string());
                        }
                        if ui.button("Select configuration folder…").clicked() {
                            ui.close_menu();
                            commands.push(AppCommand::SelectConfiguration);
                        }
                        #[cfg(feature = "controller")]
                        if self.config_directory.is_some() {
                            ui.label("Serial port override");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.serial_port)
                                    .hint_text("Use configured connection"),
                            );
                            if ui.button("Machine setup…").clicked() {
                                ui.close_menu();
                                commands.push(AppCommand::OpenMachineSetup);
                            }
                        }
                    });
                    if ui.button("Camera…").clicked() {
                        commands.push(AppCommand::OpenCamera);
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

    fn show_error(&mut self, ctx: &egui::Context, commands: &mut CommandQueue) {
        let Some(error) = self.error.clone() else {
            return;
        };
        let mut dismiss = false;
        egui::TopBottomPanel::top("job_error").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                dismiss = ui.button("Dismiss").clicked();
                ui.label(RichText::new(error).color(AMBER));
            });
        });
        if dismiss {
            commands.push(AppCommand::DismissError);
        }
    }
}
