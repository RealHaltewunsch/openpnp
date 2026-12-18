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
        PassiveTipChangeOptions, SafeXyOptions, TipChangeConfirmation, VisualHomeOptions,
        configured_live_driver, execute_passive_tip_change, finalize_passive_tip_change,
        inspect_passive_tip_change, jog_xy_at_safe_z, rebase_rotation_at_safe_z,
        visual_home_at_safe_z,
    },
    vision::{DEFAULT_PORT, VisionClient},
};

enum SetupAction {
    Jog,
    NormalizeRotation,
    VisualHome,
    ChangeTip {
        nozzle: String,
        tip: String,
        unload: bool,
        feed_mm_per_min: f64,
        receipt: PathBuf,
    },
    InspectTipChange(PathBuf),
    FinalizeTipChange(PathBuf),
}

enum SetupReport {
    Position {
        position: PositionReport,
        measurement: Option<HomeMeasurement>,
    },
    TipChangeReady {
        receipt: PathBuf,
        confirmation: TipChangeConfirmation,
    },
    TipChangeFinalized,
}

struct TipChangeSetup {
    feed: f64,
    nozzle: String,
    tip: String,
    unload: bool,
    prepared: bool,
    verified: bool,
}

pub(super) struct SetupJog {
    configuration: PathBuf,
    serial_port: String,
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
    tip_change: TipChangeSetup,
    pending: Option<Receiver<Result<SetupReport>>>,
    report: Option<Result<SetupReport>>,
}

impl SetupJog {
    pub(super) fn new(configuration: PathBuf, serial_port: String) -> Self {
        Self {
            configuration,
            serial_port,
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
            tip_change: TipChangeSetup {
                feed: 120.0,
                nozzle: String::new(),
                tip: String::new(),
                unload: false,
                prepared: false,
                verified: false,
            },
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
                self.tip_change.prepared = false;
                self.tip_change.verified = false;
            }
        }
        let mut open = true;
        let mut window = egui::Window::new("Machine setup").collapsible(false);
        if !self.running() {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            ui.small(self.configuration.display().to_string());
            if !self.serial_port.is_empty() {
                ui.label(format!("Serial port override: {}", self.serial_port));
            }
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
                ui.collapsing("Nozzle tip change", |ui| self.show_tip_change(ctx, ui));
            });
            if self.running() {
                ui.spinner();
            }
            if let Some(report) = &self.report {
                match report {
                    Ok(SetupReport::Position { position, measurement }) => {
                        if let Some(measurement) = measurement {
                            let [x, y] = measurement.coordinate_shift_mm;
                            ui.label(format!("Applied XY correction ({x:.4}, {y:.4}) mm"));
                        }
                        for axis in &position.axes {
                            ui.label(format!("{} {:.4}", axis.letter, axis.coordinate));
                        }
                    }
                    Ok(SetupReport::TipChangeReady { .. }) => {
                        ui.label("Rack motion complete. Verify the physical state under Nozzle tip change.");
                    }
                    Ok(SetupReport::TipChangeFinalized) => {
                        ui.label("Verified nozzle tip state saved.");
                    }
                    Err(error) => {
                        ui.colored_label(super::AMBER, format!("{error:#}"));
                    }
                }
            }
        });
        open
    }

    fn show_tip_change(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        if let Some(Ok(SetupReport::TipChangeReady {
            receipt,
            confirmation,
        })) = &self.report
        {
            ui.small(receipt.display().to_string());
            let expected = if confirmation.unload {
                format!(
                    "Nozzle {} is bare and tip {} is seated in its rack slot",
                    confirmation.nozzle_id, confirmation.tip_id
                )
            } else {
                format!(
                    "Tip {} is secured to nozzle {} and its rack slot is empty",
                    confirmation.tip_id, confirmation.nozzle_id
                )
            };
            ui.checkbox(&mut self.tip_change.verified, expected);
            if ui
                .add_enabled(
                    self.tip_change.verified,
                    egui::Button::new("Save verified tip state"),
                )
                .clicked()
            {
                self.start(ctx, SetupAction::FinalizeTipChange(receipt.clone()));
            }
            return;
        }

        let change = &mut self.tip_change;
        let mut edited = false;
        egui::Grid::new("tip_change_settings").show(ui, |ui| {
            ui.label("Nozzle ID");
            edited |= ui.text_edit_singleline(&mut change.nozzle).changed();
            ui.end_row();
            ui.label("Tip ID");
            edited |= ui.text_edit_singleline(&mut change.tip).changed();
            ui.end_row();
            ui.label("Rack feed (mm/min)");
            edited |= ui
                .add(egui::DragValue::new(&mut change.feed).range(1.0..=100_000.0))
                .changed();
            ui.end_row();
        });
        edited |= ui
            .checkbox(&mut change.unload, "Unload tip to rack")
            .changed();
        if edited {
            change.prepared = false;
        }
        let preparation = if change.unload {
            "Controller is homed, nozzle is at Safe Z with the selected tip and no part, and the rack slot and travel are clear"
        } else {
            "Controller is homed, nozzle is bare at Safe Z, the selected tip is seated in the rack, and travel is clear"
        };
        ui.checkbox(&mut change.prepared, preparation);
        if ui
            .add_enabled(
                change.prepared
                    && !change.nozzle.trim().is_empty()
                    && !change.tip.trim().is_empty(),
                egui::Button::new("Choose new receipt and move…"),
            )
            .clicked()
        {
            if let Some(receipt) = rfd::FileDialog::new()
                .set_directory(&self.configuration)
                .set_file_name("tip-change.jsonl")
                .save_file()
            {
                let action = SetupAction::ChangeTip {
                    nozzle: change.nozzle.trim().to_owned(),
                    tip: change.tip.trim().to_owned(),
                    unload: change.unload,
                    feed_mm_per_min: change.feed,
                    receipt,
                };
                self.start(ctx, action);
            }
        }

        if ui.button("Open existing tip-change receipt…").clicked() {
            if let Some(receipt) = rfd::FileDialog::new()
                .set_directory(&self.configuration)
                .pick_file()
            {
                self.start(ctx, SetupAction::InspectTipChange(receipt));
            }
        }
    }

    fn start(&mut self, ctx: &egui::Context, action: SetupAction) {
        let configuration = self.configuration.clone();
        let serial_port = self.serial_port.clone();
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
                let result = (|| {
                    let machine = configuration.join("machine.xml");
                    let serial_port = (!serial_port.is_empty()).then_some(serial_port.as_str());
                    let driver_id = || configured_live_driver(&configuration);
                    let position = match action {
                        SetupAction::Jog => jog_xy_at_safe_z(SafeXyOptions {
                            machine: &machine,
                            driver_id: &driver_id()?,
                            serial_port,
                            x_mm,
                            y_mm,
                            feed_mm_per_min,
                            home,
                        })?,
                        SetupAction::NormalizeRotation => {
                            rebase_rotation_at_safe_z(&machine, &driver_id()?, serial_port)?
                        }
                        SetupAction::VisualHome => {
                            let vision =
                                VisionClient::new(vision_port, std::time::Duration::from_secs(15))?;
                            let report = visual_home_at_safe_z(VisualHomeOptions {
                                machine: &machine,
                                driver_id: &driver_id()?,
                                serial_port,
                                device: &device,
                                vision: &vision,
                                max_correction_mm,
                                approach_feed_mm_per_min,
                                home,
                            })?;
                            return Ok(SetupReport::Position {
                                position: report.position,
                                measurement: Some(report.measurement),
                            });
                        }
                        SetupAction::ChangeTip {
                            nozzle,
                            tip,
                            unload,
                            feed_mm_per_min,
                            receipt,
                        } => {
                            execute_passive_tip_change(PassiveTipChangeOptions {
                                machine: &machine,
                                driver_id: &driver_id()?,
                                serial_port,
                                nozzle_id: &nozzle,
                                tip_id: &tip,
                                unload,
                                feed_mm_per_min,
                                receipt: &receipt,
                            })?;
                            let confirmation = inspect_passive_tip_change(&machine, &receipt)?;
                            return Ok(SetupReport::TipChangeReady {
                                receipt,
                                confirmation,
                            });
                        }
                        SetupAction::InspectTipChange(receipt) => {
                            let confirmation = inspect_passive_tip_change(&machine, &receipt)?;
                            return Ok(SetupReport::TipChangeReady {
                                receipt,
                                confirmation,
                            });
                        }
                        SetupAction::FinalizeTipChange(receipt) => {
                            finalize_passive_tip_change(&machine, &receipt)?;
                            return Ok(SetupReport::TipChangeFinalized);
                        }
                    };
                    Ok(SetupReport::Position {
                        position,
                        measurement: None,
                    })
                })();
                let _ = sender.send(result);
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(receiver),
            Err(error) => self.report = Some(Err(error).context("starting setup worker")),
        }
    }
}
