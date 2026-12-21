use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::theme::{AMBER, MUTED, TEAL, TEXT};
use anyhow::Result;
use eframe::egui;
use openpnp::{
    configuration::Configuration,
    job::JobPlan,
    runtime::{JobRun, PreviewEvent, PreviewOptions, RunState},
    simulation::OwnedOperation,
};

const INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct Playback {
    run: JobRun,
    job: JobPlan,
    measurements: Option<PathBuf>,
    directory: PathBuf,
    feed_rate: f64,
    options: PreviewOptions,
    preview_error: Option<String>,
    next_tick: Instant,
}

impl Playback {
    pub(super) fn new(
        job: JobPlan,
        directory: PathBuf,
        measurements: Option<PathBuf>,
    ) -> Result<Self> {
        let configuration = Configuration::load(&directory)?;
        let run = JobRun::new(&job, configuration.machine_configuration())?;
        Ok(Self {
            run,
            job,
            measurements,
            directory,
            feed_rate: 600.0,
            options: PreviewOptions::default(),
            preview_error: None,
            next_tick: Instant::now(),
        })
    }

    pub(super) fn completed_placements(&self) -> &[openpnp::job::PlacementStateChange] {
        self.run.placement_changes()
    }

    pub(super) fn can_export(&self) -> bool {
        self.run.state() != RunState::Running && !self.completed_placements().is_empty()
    }

    pub(super) fn single_step(&mut self) -> Result<()> {
        self.run.start()?;
        self.run.step(|_| Ok(()))?;
        if self.run.state() == RunState::Running {
            self.run.pause()?;
        }
        Ok(())
    }

    fn tick(&mut self, now: Instant) -> Result<()> {
        if self.run.state() == RunState::Running && now >= self.next_tick {
            self.run.step(|_| Ok(()))?;
            self.next_tick = now + INTERVAL;
        }
        Ok(())
    }

    fn preview_motion(&mut self) {
        let preview = JobRun::preview(&self.job, &self.directory, self.feed_rate, self.options);
        match preview {
            Ok(run) => {
                self.run = run;
                self.preview_error = None;
            }
            Err(error) => {
                self.preview_error = Some(format!("G-code preview unavailable. {error:#}"));
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> Result<()> {
        if let Some(path) = &self.measurements {
            ui.label(format!(
                "Measured fiducials · {}",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            ))
            .on_hover_text(path.display().to_string());
        }
        if self.run.state() == RunState::Ready && !self.run.has_routes() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Mock outputs");
                ui.checkbox(&mut self.options.vacuum, "Boolean vacuum valve");
                ui.checkbox(&mut self.options.auto_feed, "Auto-feeder");
            });
            ui.horizontal(|ui| {
                ui.label("Feed rate");
                ui.add(egui::DragValue::new(&mut self.feed_rate).suffix(" mm/min"));
                if ui.button("Preview G-code").clicked() {
                    self.preview_motion();
                }
            });
        }
        if self.run.has_routes() {
            ui.label(format!(
                "{} mm/min · Hover over an operation to inspect G-code.",
                self.feed_rate
            ));
        }
        if let Some(error) = &self.preview_error {
            ui.colored_label(AMBER, error);
        }
        if self.options.vacuum || self.options.auto_feed {
            if !self.run.has_routes() {
                ui.label("Preview G-code first, or deselect mock outputs to use logical playback.");
                return Ok(());
            }
            ui.colored_label(
                AMBER,
                "Mock outputs only. Hardware readiness is unverified.",
            );
        }
        let state = self.run.state();
        let now = Instant::now();
        let previous = self.run.completed_operations();
        ui.horizontal(|ui| -> Result<()> {
            let can_start = matches!(state, RunState::Ready | RunState::Paused);
            if state == RunState::Running {
                if ui.button("Pause").clicked() {
                    self.run.request_pause()?;
                }
            } else {
                let label = if state == RunState::Paused {
                    "Resume"
                } else {
                    "Run"
                };
                if ui
                    .add_enabled(can_start, egui::Button::new(label))
                    .clicked()
                {
                    self.run.start()?;
                    self.next_tick = now;
                }
            }
            if ui
                .add_enabled(can_start, egui::Button::new("Step"))
                .clicked()
            {
                self.single_step()?;
            }
            if ui
                .add_enabled(
                    can_start || state == RunState::Running,
                    egui::Button::new("Abort"),
                )
                .clicked()
            {
                self.run.abort()?;
            }
            self.tick(now)?;
            ui.label(format!("{:?}", self.run.state()));
            Ok(())
        })
        .inner?;

        if self.run.state() == RunState::Running {
            ui.ctx()
                .request_repaint_after(self.next_tick.saturating_duration_since(now));
        }
        let done = self.run.completed_operations();
        let total = self.run.total_operations();
        ui.label(format!(
            "{done}/{total} operations · {}/{} placements · {} planned tip changes",
            self.run.placement_changes().len(),
            self.run.total_placements(),
            self.run.tip_changes()
        ));
        if total == 0 {
            ui.label("No pending placements.");
            return Ok(());
        }
        ui.add(egui::ProgressBar::new(done as f32 / total as f32).fill(TEAL));
        ui.separator();
        let height = ui
            .text_style_height(&egui::TextStyle::Body)
            .max(ui.spacing().interact_size.y);
        let mut scroll = egui::ScrollArea::vertical();
        if previous != done {
            scroll = scroll.vertical_scroll_offset(
                done.saturating_sub(3) as f32 * (height + ui.spacing().item_spacing.y),
            );
        }
        scroll.show_rows(ui, height, total, |ui, range| {
            for i in range {
                let color = if i < done {
                    MUTED
                } else if i == done
                    && matches!(
                        self.run.state(),
                        RunState::Ready | RunState::Running | RunState::Paused
                    )
                {
                    TEAL
                } else {
                    TEXT
                };
                let line = format!("{}  {}", i + 1, describe(&self.run.operations()[i]));
                ui.add_sized(
                    [ui.available_width(), height],
                    egui::Label::new(egui::RichText::new(&line).color(color)).truncate(),
                )
                .on_hover_ui(|ui| {
                    ui.label(line);
                    if let Some(step) = self.run.step_preview(i) {
                        for event in step.events() {
                            show_event(ui, event);
                        }
                    }
                });
            }
        });
        Ok(())
    }
}

fn show_event(ui: &mut egui::Ui, event: PreviewEvent<'_>) {
    use PreviewEvent::*;
    ui.separator();
    let name = match event {
        Feed(_) => "Feed",
        SkipFeed => {
            ui.label("Feed command skipped by configuration.");
            return;
        }
        Approach(_) => "Approach",
        Contact(_) => "Contact",
        Pump(_) => "Shared pump",
        Vacuum(_) => "Vacuum",
        Retract(_) => "Retract",
        PostPick(_) => "Post-pick",
    };
    match event {
        Approach(point) | Contact(point) | Retract(point) => {
            for movement in &point.driver_commands {
                ui.strong(format!("{name} · {}", movement.driver_id));
                for command in &movement.commands {
                    ui.monospace(command);
                }
            }
        }
        Feed(openpnp::routes::FeederActuation::Numeric(action))
        | PostPick(openpnp::routes::FeederActuation::Numeric(action)) => {
            ui.strong(format!(
                "{name} {} · {} · {}",
                action.value, action.actuator_id, action.driver_id
            ));
            for command in &action.commands {
                ui.monospace(command);
            }
        }
        Feed(openpnp::routes::FeederActuation::String(action))
        | PostPick(openpnp::routes::FeederActuation::String(action)) => {
            ui.strong(format!(
                "{name} {} · {} · {}",
                action.value, action.actuator_id, action.driver_id
            ));
            for command in &action.commands {
                ui.monospace(command);
            }
        }
        Feed(openpnp::routes::FeederActuation::Boolean(action))
        | PostPick(openpnp::routes::FeederActuation::Boolean(action))
        | Pump(action)
        | Vacuum(action) => {
            ui.strong(format!(
                "{name} {} · {} · {}",
                if action.on { "on" } else { "off" },
                action.actuator_id,
                action.driver_id
            ));
            for command in &action.commands {
                ui.monospace(command);
            }
            if action.dwell_ms > 0 {
                ui.label(format!("Dwell {} ms", action.dwell_ms));
            }
        }
        SkipFeed => (),
    }
}

fn describe(operation: &OwnedOperation) -> String {
    match operation {
        OwnedOperation::LoadTip { nozzle_id, tip_id } => {
            format!("{nozzle_id} loads {tip_id}")
        }
        OwnedOperation::UnloadTip { nozzle_id, tip_id } => {
            format!("{nozzle_id} unloads {tip_id}")
        }
        OwnedOperation::Feed {
            feeder_id,
            part_id,
            pocket,
        } => {
            let pocket = pocket
                .map(|pocket| format!(" · pocket {pocket}"))
                .unwrap_or_default();
            format!("{feeder_id} feeds {part_id}{pocket}")
        }
        OwnedOperation::Pick {
            nozzle_id,
            feeder_id,
            part_id,
            ..
        } => format!("{nozzle_id} picks {part_id} from {feeder_id}"),
        OwnedOperation::Place {
            nozzle_id,
            board_id,
            placement_id,
            ..
        } => format!("{nozzle_id} places {placement_id} on {board_id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpnp::job::load_job;
    use std::path::Path;

    fn fixture() -> Playback {
        let dir = Path::new("src/test/resources/config/JobProcessorTest");
        let job = load_job(dir.join("pnp-test-panelized.job.xml")).unwrap();
        Playback::new(job, dir.to_owned(), None).unwrap()
    }

    #[test]
    fn failed_motion_preflight_preserves_logical_playback() {
        let mut playback = fixture();
        playback.feed_rate = 0.0;
        playback.preview_motion();
        assert!(playback.preview_error.is_some());
        assert!(!playback.run.has_routes());
        playback.single_step().unwrap();
        assert_eq!(playback.run.completed_operations(), 1);
    }

    #[test]
    fn step_pauses_until_final_operation() {
        let mut playback = fixture();
        for index in 0..290 {
            playback.single_step().unwrap();
            assert_eq!(playback.run.completed_operations(), index + 1);
            if index < 289 {
                assert_eq!(playback.run.state(), RunState::Paused);
            }
        }
        assert_eq!(playback.run.state(), RunState::Completed);
        assert_eq!(playback.run.placement_changes().len(), 96);
    }

    #[test]
    fn delayed_frame_advances_once_and_respects_pause_and_abort() {
        let mut playback = fixture();
        let start = playback.next_tick;
        playback.run.start().unwrap();
        playback.tick(start).unwrap();
        playback.tick(start + INTERVAL / 2).unwrap();
        assert_eq!(playback.run.completed_operations(), 1);
        playback.tick(start + 10 * INTERVAL).unwrap();
        assert_eq!(playback.run.completed_operations(), 2);
        playback.run.pause().unwrap();
        playback.tick(start + 20 * INTERVAL).unwrap();
        assert_eq!(playback.run.completed_operations(), 2);
        playback.run.start().unwrap();
        playback.tick(start + 30 * INTERVAL).unwrap();
        playback.run.abort().unwrap();
        playback.tick(start + 40 * INTERVAL).unwrap();
        assert_eq!(playback.run.completed_operations(), 3);
        assert!(playback.run.placement_changes().is_empty());
    }
}
