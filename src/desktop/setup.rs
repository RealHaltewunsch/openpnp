use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use anyhow::{Context, Result};
use eframe::egui;
use openpnp::{
    controller::PositionReport,
    runtime::{SafeXyOptions, configured_live_driver, jog_xy_at_safe_z, rebase_rotation_at_safe_z},
};

pub(super) struct SetupJog {
    configuration: PathBuf,
    x_mm: f64,
    y_mm: f64,
    feed: f64,
    home: bool,
    prepared: bool,
    pending: Option<Receiver<Result<PositionReport>>>,
    report: Option<Result<PositionReport>>,
}

impl SetupJog {
    pub(super) fn new(configuration: PathBuf) -> Self {
        Self {
            configuration,
            x_mm: 0.0,
            y_mm: 0.0,
            feed: 120.0,
            home: false,
            prepared: false,
            pending: None,
            report: None,
        }
    }

    pub(super) fn running(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        if let Some(pending) = &self.pending {
            let response = match pending.try_recv() {
                Ok(response) => Some(response),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("Setup worker stopped unexpectedly")))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(response) = response {
                self.pending = None;
                self.report = Some(response);
                self.prepared = false;
            }
        }
        let mut open = true;
        let mut window = egui::Window::new("Jog at Safe Z").collapsible(false);
        if !self.running() {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            ui.small(self.configuration.display().to_string());
            ui.add_enabled_ui(!self.running(), |ui| {
                egui::Grid::new("safe_z_jog_coordinates").show(ui, |ui| {
                    ui.label("Controller X (mm)");
                    ui.add(egui::DragValue::new(&mut self.x_mm).speed(0.1));
                    ui.end_row();
                    ui.label("Controller Y (mm)");
                    ui.add(egui::DragValue::new(&mut self.y_mm).speed(0.1));
                    ui.end_row();
                    ui.label("Feed rate (mm/min)");
                    ui.add(egui::DragValue::new(&mut self.feed).range(1.0..=100_000.0));
                    ui.end_row();
                });
                ui.checkbox(&mut self.home, "Home the controller before jogging");
                let readiness = if self.home {
                    "Work area clear and nozzles unloaded"
                } else {
                    "Controller homed, work area clear and nozzles unloaded"
                };
                ui.checkbox(&mut self.prepared, readiness);
                if ui
                    .add_enabled(self.prepared, egui::Button::new("Move X/Y"))
                    .clicked()
                {
                    self.start(ctx, false);
                }
                if ui
                    .add_enabled(
                        self.prepared && !self.home,
                        egui::Button::new("Normalize rotary coordinates"),
                    )
                    .clicked()
                {
                    self.start(ctx, true);
                }
            });
            if self.running() {
                ui.spinner();
            }
            if let Some(report) = &self.report {
                match report {
                    Ok(report) => {
                        for axis in &report.axes {
                            ui.label(format!("{} {:.4}", axis.letter, axis.coordinate));
                        }
                    }
                    Err(error) => {
                        ui.colored_label(super::AMBER, format!("{error:#}"));
                    }
                }
            }
        });
        open
    }

    fn start(&mut self, ctx: &egui::Context, rebase: bool) {
        let configuration = self.configuration.clone();
        let (x_mm, y_mm, feed_mm_per_min, home) = (self.x_mm, self.y_mm, self.feed, self.home);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.report = None;
        match thread::Builder::new()
            .name("safe-xy-jog".into())
            .spawn(move || {
                let result = configured_live_driver(&configuration).and_then(|driver_id| {
                    let machine = configuration.join("machine.xml");
                    if rebase {
                        return rebase_rotation_at_safe_z(&machine, &driver_id, None);
                    }
                    jog_xy_at_safe_z(SafeXyOptions {
                        machine: &machine,
                        driver_id: &driver_id,
                        serial_port: None,
                        x_mm,
                        y_mm,
                        feed_mm_per_min,
                        home,
                    })
                });
                let _ = sender.send(result);
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(receiver),
            Err(error) => self.report = Some(Err(error).context("starting setup worker")),
        }
    }
}
