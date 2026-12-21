//! Camera input and processing are serialized on background workers.
mod fiducials;
mod frame;
mod inference;

use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use eframe::egui;
use frame::{Snapshot, preview, save_png};
use image::RgbImage;
use openpnp::{
    camera::{CameraProfile, camera_profiles},
    camera_image::read_frame,
    capture::{self, CameraDevices},
    job::JobPlan,
};

use super::{AMBER, MUTED, TEAL};

#[derive(Default)]
pub(super) struct CameraWindow {
    visible: bool,
    devices: Option<CameraDevices>,
    device: String,
    profiles: Option<(PathBuf, Vec<Arc<CameraProfile>>)>,
    profile: Option<usize>,
    queued_profiles: Option<PathBuf>,
    pending: Option<Pending>,
    discard_frame: bool,
    error: Option<String>,
    preview: Option<Snapshot>,
    vision: inference::Settings,
    measurements: fiducials::Measurements,
    saved: Option<PathBuf>,
    repeat_at: Option<Instant>,
    interval: Option<u64>,
}

struct Pending {
    label: &'static str,
    result: Receiver<Result<Update>>,
}

enum Update {
    Devices(CameraDevices),
    Profiles(PathBuf, Vec<CameraProfile>),
    Frame(RgbImage, egui::ColorImage, Option<String>),
    Saved(PathBuf),
    Analysis(inference::Analysis),
    Fiducial([f64; 2]),
}

impl CameraWindow {
    pub(super) fn open(&mut self) {
        self.visible = true;
    }

    pub(super) fn load_default_profiles(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.profiles.is_none() && self.pending.is_none() && path.is_file() {
            self.load_profiles(ctx, path);
        }
    }

    pub(super) fn change_configuration(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.close_preview();
        self.profiles = None;
        self.profile = None;
        if self.pending.is_some() {
            self.queued_profiles = Some(path);
        } else if self.visible {
            self.load_profiles(ctx, path);
        }
    }

    fn load_profiles(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.preview = None;
        self.profiles = None;
        self.profile = None;
        self.start(ctx, "Reading camera profiles…", move || {
            let profiles = camera_profiles(&path)?;
            ensure!(
                !profiles.is_empty(),
                "No camera profiles in {}",
                path.display()
            );
            Ok(Update::Profiles(path, profiles))
        });
    }

    pub(super) fn unexported(&self) -> bool {
        self.measurements.unexported()
    }

    pub(super) fn review_measurements(&mut self) {
        self.repeat_at = None;
        self.measurements.active = true;
        self.open();
    }

    pub(super) fn reset_job(&mut self) {
        self.close_preview();
        self.measurements = fiducials::Measurements::default();
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.devices = None;
        self.device.clear();
        self.preview = None;
        self.start(ctx, "Finding video inputs…", || {
            capture::discover().map(Update::Devices)
        });
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        work: impl FnOnce() -> Result<Update> + Send + 'static,
    ) {
        debug_assert!(self.pending.is_none());
        self.error = None;
        self.saved = None;
        let (sender, result) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = thread::Builder::new().name("camera".into()).spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
        match worker {
            Ok(_) => self.pending = Some(Pending { label, result }),
            Err(error) => {
                self.repeat_at = None;
                self.error = Some(format!("Starting camera worker: {error}"));
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Camera worker stopped")),
        };
        self.pending = None;
        let discard_frame = std::mem::take(&mut self.discard_frame);
        if let Some(path) = self.queued_profiles.take() {
            if self.visible {
                self.load_profiles(ctx, path);
            }
            return;
        }
        match result {
            Ok(Update::Devices(list)) => {
                if let Some(first) = list.devices.first() {
                    self.device.clone_from(&first.device);
                }
                self.devices = Some(list);
            }
            Ok(Update::Profiles(path, profiles)) => {
                self.profile = Some(0);
                self.profiles = Some((path, profiles.into_iter().map(Arc::new).collect()));
            }
            Ok(Update::Frame(frame, image, source)) => {
                if self.visible && !discard_frame {
                    let texture =
                        ctx.load_texture("Camera preview", image, egui::TextureOptions::LINEAR);
                    self.preview = Some(Snapshot {
                        frame: Arc::new(frame),
                        texture,
                        analysis: None,
                        mark: fiducials::MarkInput::default(),
                        source,
                    });
                }
                // Wait after completion, so a slow camera never builds up a backlog.
                if self.repeat_at.is_some() {
                    self.repeat_at =
                        Some(Instant::now() + Duration::from_secs(self.interval.unwrap_or(2)));
                }
            }
            Ok(Update::Saved(path)) => self.saved = Some(path),
            Ok(Update::Analysis(result)) => {
                if let Some(snapshot) = &mut self.preview {
                    snapshot.analysis = Some(result);
                }
            }
            Ok(Update::Fiducial(point)) => {
                if self.visible && !discard_frame {
                    if let Some(snapshot) = &mut self.preview {
                        snapshot.mark.point = Some(point);
                    }
                }
            }
            Err(error) => {
                self.repeat_at = None;
                let message = if self.preview.is_some() {
                    format!("{error:#}\nShowing the previous frame.")
                } else {
                    format!("{error:#}")
                };
                self.error = Some(message);
            }
        }
    }

    fn selected(&self) -> Option<&Arc<CameraProfile>> {
        self.profiles.as_ref()?.1.get(self.profile?)
    }

    fn can_capture(&self) -> bool {
        !self.device.is_empty() && self.selected().is_none_or(|p| p.transform.is_ok())
    }

    fn capture(&mut self, ctx: &egui::Context) {
        if let Some(snapshot) = &mut self.preview {
            snapshot.analysis = None;
        }
        let device = self.device.clone();
        let profile = self.selected().cloned();
        let max_side = ctx.input(|i| i.max_texture_side.min(1600) as u32);
        self.start(ctx, "Capturing one frame…", move || {
            let frame = if let Some(profile) = profile {
                let transform = profile
                    .transform
                    .as_ref()
                    .map_err(|e| anyhow::anyhow!("{e:#}"))?;
                capture::capture_rgb(&device, transform)?
            } else {
                capture::capture_raw_rgb(&device)?
            };
            Ok(preview(frame, max_side, None))
        });
    }

    fn open_image(&mut self, ctx: &egui::Context, raw: bool) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(if raw {
                "Open raw camera image"
            } else {
                "Open prepared camera image"
            })
            .add_filter("Camera image", &["png", "jpg", "jpeg"])
            .pick_file()
        else {
            return;
        };
        let profile = self.selected().cloned();
        let max_side = ctx.input(|i| i.max_texture_side.min(1600) as u32);
        self.preview = None;
        self.start(ctx, "Opening image…", move || {
            let transform = if raw {
                profile
                    .as_ref()
                    .map(|p| p.transform.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")))
                    .transpose()?
            } else {
                None
            };
            let frame = read_frame(&path, transform)?;
            let kind = if raw { "Raw input" } else { "Prepared input" };
            Ok(preview(
                frame,
                max_side,
                Some(format!("{kind} · {}", path.display())),
            ))
        });
    }

    fn save(&mut self, ctx: &egui::Context) {
        let Some(snapshot) = &self.preview else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save camera frame as a new PNG")
            .add_filter("PNG", &["png"])
            .set_file_name("capture.png")
            .save_file()
        else {
            return;
        };
        let frame = snapshot.frame.clone();
        self.start(ctx, "Saving PNG…", move || {
            save_png(&frame, path).map(Update::Saved)
        });
    }

    fn inputs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Open image", |ui| {
                if ui
                    .button("Raw image…")
                    .on_hover_text("Apply the selected camera transforms")
                    .clicked()
                {
                    ui.close_menu();
                    self.open_image(ui.ctx(), true);
                }
                if ui
                    .button("Prepared image…")
                    .on_hover_text("Read pixels as saved without applying transforms")
                    .clicked()
                {
                    ui.close_menu();
                    self.open_image(ui.ctx(), false);
                }
            });
            if ui
                .button(if self.devices.is_some() {
                    "Refresh"
                } else {
                    "Find cameras"
                })
                .clicked()
            {
                self.refresh(ui.ctx());
            }
            if let Some(list) = &self.devices {
                let selected = list
                    .devices
                    .iter()
                    .position(|camera| camera.device == self.device);
                let label = |i: usize| format!("{} · {}", i + 1, list.devices[i].name);
                egui::ComboBox::from_id_salt("physical-camera")
                    .selected_text(
                        selected
                            .map(label)
                            .unwrap_or_else(|| "Select input".to_owned()),
                    )
                    .width(200.0)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (i, camera) in list.devices.iter().enumerate() {
                            if ui
                                .selectable_label(Some(i) == selected, label(i))
                                .on_hover_text(&camera.device)
                                .clicked()
                            {
                                self.device.clone_from(&camera.device);
                                self.error = None;
                                self.preview = None;
                                self.saved = None;
                            }
                        }
                    });
                ui.colored_label(MUTED, list.backend);
            }
        });
        if self
            .devices
            .as_ref()
            .is_some_and(|list| list.devices.is_empty())
        {
            ui.colored_label(
                MUTED,
                "No video inputs found. Connect a camera, then refresh.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Load machine.xml…").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Select machine.xml")
                    .add_filter("OpenPnP machine", &["xml"])
                    .pick_file()
                {
                    self.load_profiles(ui.ctx(), path);
                }
            }
            if let Some((path, profiles)) = &self.profiles {
                let label = |i: usize| format!("{} · {}", profiles[i].id, profiles[i].name);
                let old = self.profile;
                egui::ComboBox::from_id_salt("camera-profile")
                    .width(200.0)
                    .truncate()
                    .selected_text(
                        self.profile
                            .map(label)
                            .unwrap_or_else(|| "Raw frame".to_owned()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.profile, None, "Raw frame");
                        for i in 0..profiles.len() {
                            ui.selectable_value(&mut self.profile, Some(i), label(i));
                        }
                    })
                    .response
                    .on_hover_text(path.display().to_string());
                if old != self.profile {
                    self.preview = None;
                    self.saved = None;
                    self.error = None;
                }
            } else {
                ui.colored_label(MUTED, "Raw frame");
            }
        });
    }

    fn scale(&self, ui: &mut egui::Ui) -> Option<[f64; 2]> {
        let profile = self.selected()?;
        if let Err(e) = &profile.transform {
            ui.colored_label(AMBER, format!("Profile unavailable: {e:#}"));
            return None;
        }
        let scale = profile
            .calibration
            .as_ref()
            .map_err(|e| e.to_string())
            .and_then(|c| c.scale_mm_per_px(None, None).map_err(|e| e.to_string()));
        match scale {
            Ok([x, y]) => {
                ui.colored_label(
                    MUTED,
                    format!("Default calibration · {x:.6} × {y:.6} mm/px"),
                );
                Some([x, y])
            }
            Err(e) => {
                ui.colored_label(AMBER, format!("Pixels only · {e}"));
                None
            }
        }
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        let ready = self.pending.is_none() && self.repeat_at.is_none();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(ready && self.can_capture(), egui::Button::new("Capture"))
                .clicked()
            {
                self.preview = None;
                self.capture(ui.ctx());
            }
            if ui
                .add_enabled(
                    ready && self.preview.is_some(),
                    egui::Button::new("Save PNG…"),
                )
                .on_hover_text("Save the full frame to a new file")
                .clicked()
            {
                self.save(ui.ctx());
            }
            ui.separator();
            ui.add_enabled_ui(ready, |ui| {
                egui::ComboBox::from_id_salt("camera-repeat")
                    .width(54.0)
                    .selected_text(format!("{} s", self.interval.unwrap_or(2)))
                    .show_ui(ui, |ui| {
                        for seconds in [1, 2, 5] {
                            ui.selectable_value(
                                &mut self.interval,
                                Some(seconds),
                                format!("{seconds} s"),
                            );
                        }
                    });
            });
            if self.repeat_at.is_some() {
                if ui.button("Stop").clicked() {
                    self.repeat_at = None;
                }
            } else if ui
                .add_enabled(ready && self.can_capture(), egui::Button::new("Repeat"))
                .on_hover_text("Wait this long between completed captures")
                .clicked()
            {
                self.repeat_at = Some(Instant::now());
            }
        });
    }

    fn vision(&mut self, ui: &mut egui::Ui, scale: Option<[f64; 2]>) {
        let Some(snapshot) = &mut self.preview else {
            return;
        };
        let analyze = ui
            .add_enabled_ui(self.pending.is_none(), |ui| {
                self.vision.controls(ui, &mut snapshot.analysis)
            })
            .inner;
        if analyze {
            let frame = snapshot.frame.clone();
            let settings = self.vision;
            self.start(ui.ctx(), "Analyzing camera frame…", move || {
                settings.analyze(&frame, scale).map(Update::Analysis)
            });
        }
    }

    fn repeat(&mut self, ctx: &egui::Context) {
        if let (Some(next), None) = (self.repeat_at, &self.pending) {
            let delay = next.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                self.capture(ctx);
            } else {
                ctx.request_repaint_after(delay);
            }
        }
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        if !self.visible {
            self.repeat_at = None;
            return;
        }
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.repeat_at = None;
        } else {
            self.repeat(ctx);
        }
    }

    pub(super) fn show_panel(&mut self, ui: &mut egui::Ui, job: Option<&JobPlan>) {
        self.visible = true;
        ui.add_enabled_ui(self.pending.is_none() && self.repeat_at.is_none(), |ui| {
            self.inputs(ui)
        });
        let scale = self.scale(ui);
        self.actions(ui);
        if let Some(source) = self.preview.as_ref().and_then(|p| p.source.as_ref()) {
            ui.add(egui::Label::new(source).truncate())
                .on_hover_text(source);
        }
        let down = self.selected().is_some_and(|p| p.looking_down);
        let mut marking = false;
        if self.repeat_at.is_none() {
            if let Some(job) = job {
                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                    ui.checkbox(&mut self.measurements.active, "Measure job fiducials");
                    if self.measurements.active {
                        let detection =
                            self.measurements
                                .controls(ui, job, self.preview.as_mut(), scale, down);
                        if let Some(detection) = detection {
                            self.start(ui.ctx(), "Finding circular fiducial…", move || {
                                detection.detect().map(Update::Fiducial)
                            });
                        }
                        marking = down
                            && scale.is_some()
                            && self.pending.is_none()
                            && !job.fiducials.is_empty();
                    }
                });
            }
            if !self.measurements.active {
                self.vision(ui, scale);
            }
        }
        if let Some(error) = &self.error {
            egui::ScrollArea::vertical()
                .max_height(75.0)
                .show(ui, |ui| {
                    ui.colored_label(AMBER, error);
                });
        } else if let Some(path) = &self.saved {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Saved {}", path.display())).color(TEAL),
                )
                .truncate(),
            );
        }
        let label = self
            .pending
            .as_ref()
            .map(|p| p.label)
            .unwrap_or("Open an image or click Capture");
        if self.preview.is_some() && self.pending.is_some() {
            ui.colored_label(MUTED, label);
        }
        frame::show(ui, self.preview.as_mut(), marking, scale, label);
    }

    pub(super) fn close(&mut self) {
        self.visible = false;
        self.close_preview();
    }

    pub(super) fn is_open(&self) -> bool {
        self.visible
    }

    fn close_preview(&mut self) {
        self.preview = None;
        self.saved = None;
        self.error = None;
        self.repeat_at = None;
        // Let FFmpeg finish, but never show an old frame if the window was reopened.
        self.discard_frame = self.pending.is_some();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use openpnp::capture::CameraDevice;

    #[test]
    fn selecting_another_machine_discards_profiles_from_an_inflight_read() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let new_path = dir.path().join("machine.xml");
        std::fs::write(&new_path, r#"<openpnp-machine><machine><cameras><camera id="new"/></cameras></machine></openpnp-machine>"#).unwrap();
        let (sender, result) = mpsc::channel();
        let mut window = CameraWindow {
            visible: true,
            pending: Some(Pending {
                label: "Old read",
                result,
            }),
            ..Default::default()
        };
        window.change_configuration(&ctx, new_path.clone());
        sender
            .send(Ok(Update::Profiles(PathBuf::from("old.xml"), Vec::new())))
            .unwrap();
        window.poll(&ctx);
        assert!(window.profiles.is_none());
        let response = window
            .pending
            .take()
            .unwrap()
            .result
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap();
        assert!(
            matches!(response, Update::Profiles(path, profiles) if path == new_path && profiles.len() == 1)
        );
    }

    #[test]
    fn closing_then_reopening_does_not_restore_an_inflight_snapshot() {
        let ctx = egui::Context::default();
        let (sender, result) = mpsc::channel();
        let mut window = CameraWindow {
            visible: true,
            pending: Some(Pending {
                label: "Test",
                result,
            }),
            ..Default::default()
        };
        window.close_preview();
        window.open();
        sender
            .send(Ok(preview(RgbImage::new(1, 1), 10, None)))
            .unwrap();
        window.poll(&ctx);
        assert!(window.pending.is_none());
        assert!(window.preview.is_none());
    }

    #[test]
    fn repeat_waits_for_completion_and_stops_when_minimized() {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let (sender, result) = mpsc::channel();
        let mut window = CameraWindow {
            visible: true,
            interval: Some(5),
            repeat_at: Some(now),
            pending: Some(Pending {
                label: "Test",
                result,
            }),
            ..Default::default()
        };
        window.repeat(&ctx);
        assert_eq!(window.pending.as_ref().unwrap().label, "Test");
        sender
            .send(Ok(preview(RgbImage::new(1, 1), 10, None)))
            .unwrap();
        let _ = ctx.run(Default::default(), |ctx| window.tick(ctx));
        assert!(window.pending.is_none());
        assert!(window.repeat_at.unwrap() >= now + Duration::from_secs(5));
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .minimized = Some(true);
        let _ = ctx.run(input, |ctx| window.tick(ctx));
        assert!(window.repeat_at.is_none());
    }

    #[test]
    fn broken_transform_disables_capture_but_missing_scale_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        std::fs::write(
            &path,
            r#"<openpnp-machine><machine><cameras>
            <camera id="broken" scale-width="42"/><camera id="valid"/>
        </cameras></machine></openpnp-machine>"#,
        )
        .unwrap();
        let profiles = camera_profiles(&path)
            .unwrap()
            .into_iter()
            .map(Arc::new)
            .collect();
        let mut window = CameraWindow {
            device: "test".into(),
            profile: Some(0),
            profiles: Some((path, profiles)),
            ..Default::default()
        };
        assert!(!window.can_capture());
        window.profile = Some(1);
        assert!(window.can_capture());
        window.profile = None;
        assert!(window.can_capture());
    }

    #[test]
    fn camera_window_stays_responsive_during_background_work_and_renders_result() {
        let ctx = egui::Context::default();
        let mut window = CameraWindow {
            visible: true,
            ..Default::default()
        };
        let (go, wait) = mpsc::channel();
        window.start(&ctx, "Test discovery", move || {
            wait.recv_timeout(Duration::from_secs(3))?;
            Ok(Update::Devices(CameraDevices {
                backend: "v4l2",
                devices: vec![CameraDevice {
                    device: "/dev/video0".into(),
                    name: "Test".into(),
                }],
            }))
        });
        let _ = ctx.run(Default::default(), |ctx| window.tick(ctx));
        assert!(window.pending.is_some());
        go.send(()).unwrap();
        let finish = |window: &mut CameraWindow| {
            let start = std::time::Instant::now();
            while window.pending.is_some() {
                assert!(start.elapsed() < Duration::from_secs(3));
                thread::sleep(Duration::from_millis(5));
                let _ = ctx.run(Default::default(), |ctx| window.tick(ctx));
            }
        };
        finish(&mut window);
        assert_eq!(window.device, "/dev/video0");
        window.start(&ctx, "Test preview", || {
            Ok(preview(RgbImage::new(40, 20), 100, None))
        });
        finish(&mut window);
        assert_eq!(window.preview.as_ref().unwrap().texture.size(), [40, 20]);
        window.repeat_at = Some(Instant::now());
        window.start(&ctx, "Test error", || anyhow::bail!("Failed input"));
        finish(&mut window);
        assert!(window.error.as_deref().unwrap().contains("Failed input"));
        assert!(window.repeat_at.is_none());
        assert!(window.preview.is_some());
    }

    #[test]
    fn dock_panel_renders_a_preview_and_marks_the_camera_open() {
        let ctx = egui::Context::default();
        let Update::Frame(frame, image, source) = preview(RgbImage::new(20, 10), 100, None) else {
            panic!("expected a frame preview");
        };
        let texture = ctx.load_texture("test", image, egui::TextureOptions::LINEAR);
        let mut window = CameraWindow {
            preview: Some(Snapshot {
                frame: Arc::new(frame),
                texture,
                analysis: None,
                mark: fiducials::MarkInput::default(),
                source,
            }),
            ..Default::default()
        };
        assert!(!window.is_open());
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| window.show_panel(ui, None));
        });
        assert!(window.is_open());
        window.close();
        assert!(!window.is_open());
        assert!(window.preview.is_none());
    }
}
