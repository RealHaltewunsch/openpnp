use std::{
    collections::BTreeSet,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use anyhow::{Context, Result};
use eframe::egui;
use openpnp::{
    alignment::{Alignment, read_measurements},
    capture::{self, CameraDevices},
    job::JobPlan,
    runtime::{
        LiveJobOptions, LiveRegistrationOptions, execute_live_job_with_progress, preflight_live_job,
    },
};

pub(super) struct LiveRun {
    source: PathBuf,
    config: PathBuf,
    serial_port: String,
    plan: JobPlan,
    feed: f64,
    prepared: bool,
    measurements: Option<PathBuf>,
    registration: Registration,
    strip_camera_device: String,
    bottom_camera_device: String,
    cameras: Option<Result<CameraDevices>>,
    camera_scan: Option<Receiver<Result<CameraDevices>>>,
    vision_port: u16,
    output: Option<PathBuf>,
    pending: Option<Pending>,
    confirmed: Arc<AtomicUsize>,
    result: Option<Result<usize>>,
}

struct Pending {
    preflight: bool,
    cancelled: Arc<AtomicBool>,
    result: Receiver<Result<usize>>,
}

#[derive(Clone)]
struct Registration {
    enabled: bool,
    camera: String,
    device: String,
    holders: BTreeSet<String>,
    diameter_mm: f64,
    search_radius_mm: f64,
}

impl Registration {
    fn ready(&self) -> bool {
        !self.enabled
            || (!self.camera.trim().is_empty()
                && !self.device.trim().is_empty()
                && !self.holders.is_empty()
                && self.search_radius_mm > self.diameter_mm / 2.0)
    }
}

impl LiveRun {
    pub(super) fn new(
        source: PathBuf,
        config: PathBuf,
        plan: JobPlan,
        serial_port: String,
    ) -> Self {
        Self {
            source,
            config,
            serial_port,
            plan,
            feed: 120.0,
            prepared: false,
            measurements: None,
            registration: Registration {
                enabled: false,
                camera: String::new(),
                device: String::new(),
                holders: BTreeSet::new(),
                diameter_mm: 1.0,
                search_radius_mm: 1.5,
            },
            strip_camera_device: String::new(),
            bottom_camera_device: String::new(),
            cameras: None,
            camera_scan: None,
            vision_port: openpnp::vision::DEFAULT_PORT,
            output: None,
            pending: None,
            confirmed: Arc::new(AtomicUsize::new(0)),
            result: None,
        }
    }

    pub(super) fn running(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn cancel(&self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn poll(&mut self) {
        if let Some(pending) = &self.pending {
            let result = match pending.result.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("Live job worker stopped unexpectedly")))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                if pending.preflight {
                    show_preflight_result(result);
                } else {
                    self.result = Some(result);
                }
                self.pending = None;
            }
        }
        if let Some(scan) = &self.camera_scan {
            let result = match scan.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("Camera scan did not finish")))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.cameras = Some(result);
                self.camera_scan = None;
            }
        }
    }

    pub(super) fn progress(&self) -> (usize, usize) {
        (
            self.confirmed.load(Ordering::Relaxed),
            self.plan.pending().count(),
        )
    }

    pub(super) fn preflight_running(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.preflight)
    }

    pub(super) fn show_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(self.source.display().to_string());
                ui.small(self.config.display().to_string());
                if !self.serial_port.is_empty() {
                    ui.label(format!("Serial port override: {}", self.serial_port));
                }
                if self
                    .pending
                    .as_ref()
                    .is_some_and(|pending| !pending.preflight)
                    || self.result.is_some()
                {
                    let total = self.plan.pending().count();
                    let confirmed = self.confirmed.load(Ordering::Relaxed);
                    ui.add(
                        egui::ProgressBar::new(confirmed as f32 / total.max(1) as f32)
                            .text(format!("{confirmed} of {total} placements confirmed")),
                    );
                }
                if let Some(result) = &self.result {
                    match result {
                        Ok(_) => {
                            if let Some(output) = &self.output {
                                ui.label(output.display().to_string());
                            }
                        }
                        Err(error) => {
                            ui.colored_label(super::AMBER, format!("{error:#}"));
                        }
                    }
                } else if let Some(pending) = &self.pending {
                    ui.spinner();
                    let requested = pending.cancelled.load(Ordering::Relaxed);
                    if ui
                        .add_enabled(
                            !requested,
                            egui::Button::new(if requested {
                                "Stopping…"
                            } else if pending.preflight {
                                "Cancel check"
                            } else {
                                "Stop job"
                            }),
                        )
                        .clicked()
                    {
                        self.cancel();
                    }
                } else {
                    if ui
                        .add_enabled(
                            !self.plan.fiducials.is_empty(),
                            egui::Checkbox::new(
                                &mut self.registration.enabled,
                                "Measure fiducials before placing",
                            ),
                        )
                        .changed()
                    {
                        self.prepared = false;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Feed rate (mm/min)");
                        ui.add(egui::DragValue::new(&mut self.feed).range(1.0..=100_000.0));
                    });
                    ui.add_enabled_ui(!self.registration.enabled, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("Use fiducial measurements…").clicked() {
                                self.measurements = rfd::FileDialog::new()
                                    .add_filter("CSV", &["csv"])
                                    .pick_file();
                            }
                            if self.measurements.is_some() && ui.button("Clear").clicked() {
                                self.measurements = None;
                            }
                        })
                    });
                    if let Some(path) = self
                        .measurements
                        .as_ref()
                        .filter(|_| !self.registration.enabled)
                    {
                        ui.small(path.display().to_string());
                    }
                    if ui
                        .add_enabled(
                            self.camera_scan.is_none(),
                            egui::Button::new("Find cameras"),
                        )
                        .clicked()
                    {
                        self.scan_cameras(&ctx);
                    }
                    if self.camera_scan.is_some() {
                        ui.spinner();
                    } else if let Some(result) = &self.cameras {
                        match result {
                            Err(error) => {
                                ui.colored_label(super::AMBER, format!("{error:#}"));
                            }
                            Ok(list) if list.devices.is_empty() => {
                                ui.label("No cameras found");
                            }
                            _ => {}
                        }
                    }
                    if self.registration.enabled {
                        self.registration_controls(ui);
                    }
                    let cameras = self
                        .cameras
                        .as_ref()
                        .and_then(|result| result.as_ref().ok());
                    for (label, device) in [
                        ("Strip camera device", &mut self.strip_camera_device),
                        ("Bottom camera device", &mut self.bottom_camera_device),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            if camera_device_input(ui, label, device, cameras) {
                                self.prepared = false;
                            }
                        });
                    }
                    if !self.bottom_camera_device.trim().is_empty() {
                        ui.horizontal(|ui| {
                            ui.label("Vision service port");
                            ui.add(egui::DragValue::new(&mut self.vision_port).range(1..=u16::MAX));
                        });
                    }
                    if ui
                        .add_enabled(
                            self.registration.ready(),
                            egui::Button::new("Check job before connecting"),
                        )
                        .clicked()
                    {
                        self.start(&ctx, None);
                    }
                    ui.checkbox(
                        &mut self.prepared,
                        if self.registration.enabled {
                            "Controller homed, nozzles at Safe Z, board and feeders prepared"
                        } else {
                            "Controller homed, board registered, nozzle and feeder prepared"
                        },
                    );
                    if ui
                        .add_enabled(
                            self.prepared && self.registration.ready(),
                            egui::Button::new("Choose output and run…"),
                        )
                        .clicked()
                    {
                        if let Some(output) = super::copy_dialog(
                            &self.source,
                            "Save confirmed placements",
                            "confirmed",
                        ) {
                            self.start(&ctx, Some(output));
                        }
                    }
                }
            });
    }

    fn scan_cameras(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("live-camera-scan".into())
            .spawn(move || {
                let _ = sender.send(capture::discover());
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => self.camera_scan = Some(receiver),
            Err(error) => self.cameras = Some(Err(error).context("starting camera scan")),
        }
    }

    fn registration_controls(&mut self, ui: &mut egui::Ui) {
        let registration = &mut self.registration;
        egui::Grid::new("job_registration_settings").show(ui, |ui| {
            ui.label("Fiducial camera ID");
            ui.text_edit_singleline(&mut registration.camera);
            ui.end_row();
            ui.label("Fiducial camera device");
            let cameras = self
                .cameras
                .as_ref()
                .and_then(|result| result.as_ref().ok());
            ui.horizontal(|ui| {
                if camera_device_input(
                    ui,
                    "Fiducial camera device",
                    &mut registration.device,
                    cameras,
                ) {
                    self.prepared = false;
                }
            });
            ui.end_row();
            ui.label("Pad diameter (mm)");
            ui.add(
                egui::DragValue::new(&mut registration.diameter_mm)
                    .speed(0.01)
                    .range(0.01..=100.0),
            );
            ui.end_row();
            ui.label("Search radius (mm)");
            ui.add(
                egui::DragValue::new(&mut registration.search_radius_mm)
                    .speed(0.01)
                    .range(0.01..=100.0),
            );
            ui.end_row();
        });
        let holders: BTreeSet<_> = self
            .plan
            .fiducials
            .iter()
            .map(|mark| mark.holder_id.as_str())
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.label("Boards and panels");
            for holder in holders {
                let mut selected = registration.holders.contains(holder);
                if ui
                    .checkbox(
                        &mut selected,
                        if holder.is_empty() { "Root" } else { holder },
                    )
                    .changed()
                {
                    if selected {
                        registration.holders.insert(holder.to_owned());
                    } else {
                        registration.holders.remove(holder);
                    }
                }
            }
        });
    }

    fn start(&mut self, ctx: &egui::Context, output: Option<PathBuf>) {
        let source = self.source.clone();
        let config = self.config.clone();
        let serial_port = self.serial_port.clone();
        let plan = self.plan.clone();
        let measurements = self.measurements.clone();
        let registration = self.registration.clone();
        let camera = self.strip_camera_device.trim().to_owned();
        let bottom = self.bottom_camera_device.trim().to_owned();
        let vision_port = self.vision_port;
        let feed = self.feed;
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let (sender, result) = mpsc::channel();
        let ctx = ctx.clone();
        let confirmed = Arc::clone(&self.confirmed);
        let preflight = output.is_none();
        self.output.clone_from(&output);
        let worker = thread::Builder::new()
            .name("live-job".into())
            .spawn(move || {
                let result =
                    openpnp::runtime::configured_live_driver(&config).and_then(|driver_id| {
                        run(
                            plan,
                            measurements.as_deref(),
                            registration,
                            LiveJobOptions {
                                source: &source,
                                configuration: &config,
                                output: output.as_deref().unwrap_or(&source),
                                driver_id: &driver_id,
                                serial_port: (!serial_port.is_empty())
                                    .then_some(serial_port.as_str()),
                                strip_camera_device: (!camera.is_empty())
                                    .then_some(camera.as_str()),
                                bottom_camera_device: (!bottom.is_empty())
                                    .then_some(bottom.as_str()),
                                vision_port,
                                feed_mm_per_min: feed,
                            },
                            preflight,
                            &stop,
                            |count| {
                                confirmed.store(count, Ordering::Relaxed);
                                ctx.request_repaint();
                            },
                        )
                    });
                let _ = sender.send(result);
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => {
                self.pending = Some(Pending {
                    preflight,
                    cancelled,
                    result,
                })
            }
            Err(error) => {
                let error = Err(error).context("starting live job worker");
                if preflight {
                    show_preflight_result(error);
                } else {
                    self.result = Some(error);
                }
            }
        }
    }
}

fn camera_device_input(
    ui: &mut egui::Ui,
    label: &str,
    device: &mut String,
    cameras: Option<&CameraDevices>,
) -> bool {
    let mut changed = ui.text_edit_singleline(device).changed();
    if let Some(cameras) = cameras.filter(|list| !list.devices.is_empty()) {
        egui::ComboBox::from_id_salt(label)
            .selected_text("Choose device")
            .show_ui(ui, |ui| {
                for (index, camera) in cameras.devices.iter().enumerate() {
                    let ambiguous = cameras
                        .devices
                        .iter()
                        .any(|other| other.device != camera.device && other.name == camera.name);
                    let name = if ambiguous {
                        format!("{} · {}", camera.name, index + 1)
                    } else {
                        camera.name.clone()
                    };
                    if ui
                        .selectable_label(*device == camera.device, name)
                        .on_hover_text(&camera.device)
                        .clicked()
                    {
                        changed |= *device != camera.device;
                        device.clone_from(&camera.device);
                    }
                }
            });
    }
    changed
}

fn show_preflight_result(result: Result<usize>) {
    let (level, summary) = match result {
        Ok(count) => (
            rfd::MessageLevel::Info,
            format!("Preflight passed for {count} pending placements."),
        ),
        Err(error) => (rfd::MessageLevel::Error, format!("{error:#}")),
    };
    rfd::MessageDialog::new()
        .set_title("Live job preflight")
        .set_level(level)
        .set_description(summary)
        .show();
}

fn run(
    plan: JobPlan,
    measurements: Option<&Path>,
    registration: Registration,
    options: LiveJobOptions<'_>,
    preflight: bool,
    stop: &AtomicBool,
    progress: impl FnMut(usize),
) -> Result<usize> {
    let holders: Vec<_> = registration.holders.into_iter().collect();
    let registration = registration.enabled.then_some(LiveRegistrationOptions {
        camera_id: registration.camera.trim(),
        device: registration.device.trim(),
        holders: &holders,
        diameter_mm: registration.diameter_mm,
        search_radius_mm: registration.search_radius_mm,
    });
    let plan = match measurements.filter(|_| registration.is_none()) {
        Some(path) => {
            let reader = File::open(path).with_context(|| format!("opening {}", path.display()))?;
            Alignment::fit(&plan, &read_measurements(reader)?)?.apply(plan)?
        }
        None => plan,
    };
    let cancelled = || stop.load(Ordering::Relaxed);
    if preflight {
        preflight_live_job(&plan, options, registration, cancelled)
    } else {
        execute_live_job_with_progress(&plan, options, registration, cancelled, progress)
    }
}
