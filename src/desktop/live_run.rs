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
    job::JobPlan,
    runtime::{LiveJobOptions, LiveRegistrationOptions, execute_live_job_with_progress},
};

pub(super) struct LiveRun {
    source: PathBuf,
    config: PathBuf,
    plan: JobPlan,
    feed: f64,
    prepared: bool,
    measurements: Option<PathBuf>,
    registration: Registration,
    strip_camera_device: String,
    bottom_camera_device: String,
    vision_port: u16,
    output: Option<PathBuf>,
    pending: Option<Pending>,
    confirmed: Arc<AtomicUsize>,
    result: Option<Result<usize>>,
}

struct Pending {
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
    pub(super) fn new(source: PathBuf, config: PathBuf, plan: JobPlan) -> Self {
        Self {
            source,
            config,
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

    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        if let Some(pending) = &self.pending {
            match pending.result.try_recv() {
                Ok(result) => {
                    self.result = Some(result);
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.result =
                        Some(Err(anyhow::anyhow!("Live job worker stopped unexpectedly")));
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut open = true;
        let mut window = egui::Window::new("Run job on machine").collapsible(false);
        if !self.running() {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            ui.label(self.source.display().to_string());
            ui.small(self.config.display().to_string());
            if self.pending.is_some() || self.result.is_some() {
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
                        egui::Button::new(if requested { "Stopping…" } else { "Stop job" }),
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
                if self.registration.enabled {
                    self.registration_controls(ui);
                }
                ui.horizontal(|ui| {
                    ui.label("Strip camera device");
                    ui.add(egui::TextEdit::singleline(&mut self.strip_camera_device));
                });
                ui.horizontal(|ui| {
                    ui.label("Bottom camera device");
                    ui.add(egui::TextEdit::singleline(&mut self.bottom_camera_device));
                });
                if !self.bottom_camera_device.trim().is_empty() {
                    ui.horizontal(|ui| {
                        ui.label("Vision service port");
                        ui.add(egui::DragValue::new(&mut self.vision_port).range(1..=u16::MAX));
                    });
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
                    if let Some(output) =
                        super::copy_dialog(&self.source, "Save confirmed placements", "confirmed")
                    {
                        self.start(ctx, output);
                    }
                }
            }
        });
        open
    }

    fn registration_controls(&mut self, ui: &mut egui::Ui) {
        let registration = &mut self.registration;
        egui::Grid::new("job_registration_settings").show(ui, |ui| {
            ui.label("Fiducial camera ID");
            ui.text_edit_singleline(&mut registration.camera);
            ui.end_row();
            ui.label("Fiducial camera device");
            ui.text_edit_singleline(&mut registration.device);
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

    fn start(&mut self, ctx: &egui::Context, output: PathBuf) {
        let source = self.source.clone();
        let config = self.config.clone();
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
        self.output = Some(output.clone());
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
                                output: &output,
                                driver_id: &driver_id,
                                serial_port: None,
                                strip_camera_device: (!camera.is_empty())
                                    .then_some(camera.as_str()),
                                bottom_camera_device: (!bottom.is_empty())
                                    .then_some(bottom.as_str()),
                                vision_port,
                                feed_mm_per_min: feed,
                            },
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
            Ok(_) => self.pending = Some(Pending { cancelled, result }),
            Err(error) => self.result = Some(Err(error).context("starting live job worker")),
        }
    }
}

fn run(
    plan: JobPlan,
    measurements: Option<&Path>,
    registration: Registration,
    options: LiveJobOptions<'_>,
    stop: &AtomicBool,
    progress: impl FnMut(usize),
) -> Result<usize> {
    if registration.enabled {
        let holders: Vec<_> = registration.holders.into_iter().collect();
        return execute_live_job_with_progress(
            &plan,
            options,
            Some(LiveRegistrationOptions {
                camera_id: registration.camera.trim(),
                device: registration.device.trim(),
                holders: &holders,
                diameter_mm: registration.diameter_mm,
                search_radius_mm: registration.search_radius_mm,
            }),
            || stop.load(Ordering::Relaxed),
            progress,
        );
    }
    let plan = match measurements {
        Some(path) => {
            let reader = File::open(path).with_context(|| format!("opening {}", path.display()))?;
            Alignment::fit(&plan, &read_measurements(reader)?)?.apply(plan)?
        }
        None => plan,
    };
    execute_live_job_with_progress(
        &plan,
        options,
        None,
        || stop.load(Ordering::Relaxed),
        progress,
    )
}
