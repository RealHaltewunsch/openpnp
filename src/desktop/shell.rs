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
        concrete::{ConfigFeeder, ConfigMachine},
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
        match *tab {
            MainPanel::Job => false,
            #[cfg(feature = "controller")]
            MainPanel::LiveRun => !self.app.live_run.as_ref().is_some_and(|run| run.running()),
            #[cfg(feature = "controller")]
            MainPanel::Setup => !self
                .app
                .setup_jog
                .as_ref()
                .is_some_and(|setup| setup.running()),
            _ => true,
        }
    }
}

impl Desktop {
    pub(super) fn show_shell(&mut self, ctx: &egui::Context, commands: &mut CommandQueue) {
        self.show_toolbar(ctx, commands);
        self.show_error(ctx, commands);
        self.show_status(ctx, commands);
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
        self.sync_dock_panels();
        machine::close_machine_motion_dialog_if_machine_setup_hidden(ctx);
    }

    fn sync_dock_panels(&mut self) {
        if !self.ui.dock.contains(MainPanel::Simulation) {
            self.session.simulation = None;
        }
        #[cfg(feature = "controller")]
        {
            if !self.ui.dock.contains(MainPanel::LiveRun)
                && !self
                    .session
                    .live_run
                    .as_ref()
                    .is_some_and(|run| run.running())
            {
                self.session.live_run = None;
            }
            if !self.ui.dock.contains(MainPanel::Setup)
                && !self
                    .session
                    .setup_jog
                    .as_ref()
                    .is_some_and(|setup| setup.running())
            {
                self.session.setup_jog = None;
            }
        }
        if !self.ui.dock.contains(MainPanel::Camera) && self.session.camera.is_open() {
            self.session.camera.close();
        }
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
            MainPanel::Simulation => self.show_simulation_panel(ui, commands),
            MainPanel::LiveRun => self.show_live_run_panel(ui),
            MainPanel::Setup => self.show_setup_panel(ui),
            MainPanel::Camera => self.show_camera_panel(ui),
        }
    }

    fn show_simulation_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let outcome = {
            let Some(report) = &mut self.session.simulation else {
                ui.label(
                    RichText::new("No offline simulation yet. Open Job -> Simulate… to start one.")
                        .color(MUTED),
                );
                return;
            };
            if ui
                .add_enabled(
                    report.can_export(),
                    egui::Button::new("Export simulated job…"),
                )
                .on_disabled_hover_text("Pause after at least one completed placement.")
                .on_hover_text(
                    "Save staged edits and simulated placements in a new job. Feeder and nozzle state are excluded.",
                )
                .clicked()
            {
                commands.push(AppCommand::ExportSimulation);
            }
            report.show(ui)
        };
        if let Err(cause) = outcome {
            self.session.error = Some(format!("Offline simulation\n{cause:#}"));
        }
    }

    fn show_live_run_panel(&mut self, ui: &mut egui::Ui) {
        #[cfg(feature = "controller")]
        {
            if let Some(run) = &mut self.session.live_run {
                run.show_panel(ui);
                return;
            }
        }
        ui.label(
            RichText::new("No live run is prepared. Open Job -> Run on machine… to prepare one.")
                .color(MUTED),
        );
    }

    fn show_setup_panel(&mut self, ui: &mut egui::Ui) {
        #[cfg(feature = "controller")]
        {
            if let Some(setup) = &mut self.session.setup_jog {
                setup.show_panel(ui);
                return;
            }
        }
        ui.label(
            RichText::new("Open Machine -> Machine setup… to open the setup controls.")
                .color(MUTED),
        );
    }

    fn show_camera_panel(&mut self, ui: &mut egui::Ui) {
        let job = self.session.job.as_ref().map(|(_, job)| job);
        self.session.camera.show_panel(ui, job);
    }

    fn show_status(&self, ctx: &egui::Context, commands: &mut CommandQueue) {
        let live: Option<((usize, usize), bool)> = {
            #[cfg(feature = "controller")]
            {
                self.session
                    .live_run
                    .as_ref()
                    .filter(|run| run.running())
                    .map(|run| (run.progress(), run.preflight_running()))
            }
            #[cfg(not(feature = "controller"))]
            {
                None
            }
        };
        #[cfg(feature = "controller")]
        let setup_running = self
            .session
            .setup_jog
            .as_ref()
            .is_some_and(|setup| setup.running());
        #[cfg(not(feature = "controller"))]
        let setup_running = false;
        if live.is_none() && !setup_running {
            return;
        }
        egui::TopBottomPanel::bottom("background_tasks")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(8))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(((confirmed, total), preflight)) = live {
                        ui.spinner();
                        let text = if preflight {
                            "Live job: checking the job before connecting".to_owned()
                        } else {
                            format!("Live job: {confirmed} of {total} placements confirmed")
                        };
                        ui.label(text);
                        if ui
                            .button(if preflight {
                                "Cancel check"
                            } else {
                                "Stop job"
                            })
                            .clicked()
                        {
                            commands.push(AppCommand::CancelLiveRun);
                        }
                        if ui.button("Show Live Run").clicked() {
                            commands.push(AppCommand::ShowPanel(MainPanel::LiveRun));
                        }
                    }
                    if setup_running {
                        ui.spinner();
                        ui.label("Machine setup: running a controller action");
                        if ui.button("Show Setup").clicked() {
                            commands.push(AppCommand::ShowPanel(MainPanel::Setup));
                        }
                    }
                });
            });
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
