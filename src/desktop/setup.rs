use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use anyhow::{Context, Result};
use eframe::egui;
use openpnp::{
    camera::homing::HomeMeasurement,
    controller::PositionReport,
    runtime::{
        SafeXyOptions, VisualHomeOptions, configured_live_driver, jog_xy_at_safe_z,
        rebase_rotation_at_safe_z, visual_home_at_safe_z,
    },
    vision::{DEFAULT_PORT, VisionClient},
};

enum SetupAction {
    Jog,
    NormalizeRotation,
    VisualHome,
}

struct SetupReport {
    position: PositionReport,
    measurement: Option<HomeMeasurement>,
}

pub(super) struct SetupJog {
    configuration: PathBuf,
    x_mm: f64,
    y_mm: f64,
    feed: f64,
    home: bool,
    prepared: bool,
    homing_ready: bool,
    approach_fiducial: bool,
    homing_device: String,
    vision_port: u16,
    max_correction_mm: f64,
    pending: Option<Receiver<Result<SetupReport>>>,
    report: Option<Result<SetupReport>>,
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
            homing_ready: false,
            approach_fiducial: false,
            homing_device: String::new(),
            vision_port: DEFAULT_PORT,
            max_correction_mm: 2.0,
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
                self.homing_ready = false;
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
                if ui
                    .checkbox(&mut self.home, "Home the controller before moving")
                    .changed()
                {
                    self.prepared = false;
                    self.homing_ready = false;
                }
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
                    self.start(ctx, SetupAction::Jog);
                }
                if ui
                    .add_enabled(
                        self.prepared && !self.home,
                        egui::Button::new("Normalize rotary coordinates"),
                    )
                    .clicked()
                {
                    self.start(ctx, SetupAction::NormalizeRotation);
                }
                ui.collapsing("Visual homing", |ui| {
                    egui::Grid::new("visual_homing_settings").show(ui, |ui| {
                        ui.label("Head camera device");
                        ui.text_edit_singleline(&mut self.homing_device);
                        ui.end_row();
                        ui.label("Vision service port");
                        ui.add(egui::DragValue::new(&mut self.vision_port).range(1..=u16::MAX));
                        ui.end_row();
                        ui.label("Maximum XY correction (mm)");
                        ui.add(
                            egui::DragValue::new(&mut self.max_correction_mm)
                                .speed(0.1)
                                .range(0.01..=100.0),
                        );
                        ui.end_row();
                    });
                    if ui
                        .checkbox(
                            &mut self.approach_fiducial,
                            "Approach fiducial at the configured jog feed rate",
                        )
                        .changed()
                    {
                        self.homing_ready = false;
                    }
                    ui.checkbox(
                        &mut self.homing_ready,
                        if self.approach_fiducial && self.home {
                            "X/Y travel is clear after raw homing"
                        } else if self.approach_fiducial {
                            "X/Y travel is clear and all nozzles are at Safe Z"
                        } else {
                            "Camera is stationary above the homing fiducial at Safe Z"
                        },
                    );
                    if ui
                        .add_enabled(
                            self.prepared
                                && (!self.home || self.approach_fiducial)
                                && self.homing_ready
                                && !self.homing_device.trim().is_empty(),
                            egui::Button::new("Apply visual home"),
                        )
                        .clicked()
                    {
                        self.start(ctx, SetupAction::VisualHome);
                    }
                });
            });
            if self.running() {
                ui.spinner();
            }
            if let Some(report) = &self.report {
                match report {
                    Ok(report) => {
                        if let Some(measurement) = &report.measurement {
                            let [x, y] = measurement.coordinate_shift_mm;
                            ui.label(format!("Applied XY correction ({x:.4}, {y:.4}) mm"));
                        }
                        for axis in &report.position.axes {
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

    fn start(&mut self, ctx: &egui::Context, action: SetupAction) {
        let configuration = self.configuration.clone();
        let (x_mm, y_mm, feed_mm_per_min, home) = (self.x_mm, self.y_mm, self.feed, self.home);
        let device = self.homing_device.trim().to_owned();
        let vision_port = self.vision_port;
        let max_correction_mm = self.max_correction_mm;
        let approach_feed_mm_per_min = self.approach_fiducial.then_some(feed_mm_per_min);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        self.report = None;
        match thread::Builder::new()
            .name("safe-xy-jog".into())
            .spawn(move || {
                let result = configured_live_driver(&configuration).and_then(|driver_id| {
                    let machine = configuration.join("machine.xml");
                    let position = match action {
                        SetupAction::Jog => jog_xy_at_safe_z(SafeXyOptions {
                            machine: &machine,
                            driver_id: &driver_id,
                            serial_port: None,
                            x_mm,
                            y_mm,
                            feed_mm_per_min,
                            home,
                        })?,
                        SetupAction::NormalizeRotation => {
                            rebase_rotation_at_safe_z(&machine, &driver_id, None)?
                        }
                        SetupAction::VisualHome => {
                            let vision =
                                VisionClient::new(vision_port, std::time::Duration::from_secs(15))?;
                            let report = visual_home_at_safe_z(VisualHomeOptions {
                                machine: &machine,
                                driver_id: &driver_id,
                                serial_port: None,
                                device: &device,
                                vision: &vision,
                                max_correction_mm,
                                approach_feed_mm_per_min,
                                home,
                            })?;
                            return Ok(SetupReport {
                                position: report.position,
                                measurement: Some(report.measurement),
                            });
                        }
                    };
                    Ok(SetupReport {
                        position,
                        measurement: None,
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
