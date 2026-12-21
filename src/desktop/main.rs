#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod camera;
mod commands;
mod dock;
mod job;
#[cfg(feature = "controller")]
mod live_run;
mod playback;
mod preview;
#[cfg(feature = "controller")]
mod setup;
mod shell;
mod state;
mod theme;

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

use anyhow::Context;
use eframe::egui::{self, Color32, RichText};
use openpnp::{
    alignment::{Alignment, read_measurements},
    configuration::Configuration,
    geometry::Side,
    job::{PlacementTarget, write_edited_job},
    machine::default_config_directory,
};

use commands::{AppCommand, CommandQueue};
use playback::Playback;
use shell::MainPanel;
use state::{Navigation, SessionState, StagedPlacement, UiState};
use theme::{AMBER, MUTED, TEAL};

fn main() -> eframe::Result<()> {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native(
        "OpenPnP",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1160.0, 760.0])
                .with_min_inner_size([760.0, 510.0]),
            ..Default::default()
        },
        Box::new(move |context| {
            theme::apply_theme(&context.egui_ctx);

            let mut app = Desktop::default();
            if let Some(directory) = default_config_directory().filter(|path| path.is_dir()) {
                if let Err(error) = app.load_configuration(&directory) {
                    app.error = Some(format!("{}\n{error:#}", directory.display()));
                }
            }
            if let Some(path) = path {
                app.open(path);
            }
            Ok(Box::new(app))
        }),
    )
}

#[derive(Default)]
struct Desktop {
    session: SessionState,
    ui: UiState,
}

impl Deref for Desktop {
    type Target = SessionState;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

impl DerefMut for Desktop {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.session
    }
}

impl Desktop {
    fn open(&mut self, path: PathBuf) {
        self.load(path, false);
    }

    fn load(&mut self, path: PathBuf, saved_copy: bool) {
        if self.session.load(path, saved_copy) {
            self.ui.selection = None;
            self.ui.search.clear();
            self.ui.side = None;
            self.ui.only_pending = false;
            self.ui.preview.fit();
            self.focus_panel(MainPanel::Job);
        }
    }

    pub(crate) fn focus_panel(&mut self, panel: MainPanel) {
        self.ui.dock.open(panel);
    }

    fn start_live_run(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "controller")]
        {
            if self.config_directory.is_none() {
                self.select_config(ctx);
            }
            if let (Some((source, plan)), Some(config)) = (&self.job, &self.config_directory) {
                self.live_run = Some(live_run::LiveRun::new(
                    source.clone(),
                    config.clone(),
                    plan.clone(),
                    self.serial_port.trim().to_owned(),
                ));
            }
        }
        #[cfg(not(feature = "controller"))]
        let _ = ctx;
    }

    fn open_machine_setup(&mut self) {
        #[cfg(feature = "controller")]
        if let Some(directory) = self.config_directory.clone() {
            self.setup_jog = Some(setup::SetupJog::new(
                directory,
                self.serial_port.trim().to_owned(),
            ));
        }
    }

    fn select_file(&mut self) {
        let dialog = rfd::FileDialog::new()
            .set_title("Open an OpenPnP job")
            .add_filter("OpenPnP XML", &["xml"]);
        if let Some(path) = dialog.pick_file() {
            self.request_open(path);
        }
    }

    #[cfg(feature = "controller")]
    fn recover_live_job(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Select the live-job journal")
            .add_filter("Live-job journal", &["jsonl"]);
        if let Some(directory) = self.job.as_ref().and_then(|(path, _)| path.parent()) {
            dialog = dialog.set_directory(directory);
        }
        let Some(journal) = dialog.pick_file() else {
            return;
        };
        let result_name = journal.with_extension("").with_extension("");
        let Some(output) = copy_dialog(
            &result_name,
            "Save recovered job beside the original",
            "recovered",
        ) else {
            return;
        };
        match openpnp::runtime::recover_confirmed_job(&journal, &output) {
            Ok(_) => self.request_open(output),
            Err(error) => {
                self.error = Some(format!("Recovering {}\n{error:#}", journal.display()));
            }
        }
    }

    fn request_open(&mut self, path: PathBuf) {
        if self.edits.is_empty() && !self.camera.unexported() {
            self.open(path);
        } else {
            self.ui.pending_navigation = Some(Navigation::Open(path));
        }
    }

    fn save_copy(&mut self) -> bool {
        let Some((source, job)) = &self.job else {
            return false;
        };
        let output = copy_dialog(source, "Save edited OpenPnP job", "edited");
        let Some(output) = output else {
            return false;
        };
        let changes = self.staged_changes(job);
        match write_edited_job(source, &output, &changes) {
            Ok(()) => {
                self.load(output, true);
                true
            }
            Err(error) => {
                self.error = Some(format!(
                    "Saving {}
{error:#}",
                    output.display()
                ));
                false
            }
        }
    }

    fn select_simulation_output(&mut self) {
        let Some((source, _)) = &self.job else { return };
        let Some(output) = copy_dialog(
            source,
            "Save offline simulation beside the source job",
            "simulated",
        ) else {
            return;
        };
        self.error = self
            .export_simulation(&output)
            .err()
            .map(|error| format!("Exporting {}\n{error:#}", output.display()));
    }

    fn select_config(&mut self, ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new().set_title("Select an OpenPnP configuration folder");
        let dialog = match &self.config_directory {
            Some(directory) => dialog.set_directory(directory),
            None => dialog,
        };
        if let Some(directory) = dialog.pick_folder() {
            match Configuration::load(&directory) {
                Ok(configuration) => {
                    if self.config_directory.as_ref() != Some(&directory) {
                        #[cfg(feature = "controller")]
                        self.serial_port.clear();
                        self.camera
                            .change_configuration(ctx, configuration.machine_xml_path());
                    }
                    self.config_directory = Some(directory);
                    self.configuration = Some(configuration);
                    self.error = None;
                }
                Err(error) => self.error = Some(format!("{}\n{error:#}", directory.display())),
            }
        }
    }

    fn simulate_job(&mut self, ctx: &egui::Context, with_measurements: bool) {
        if self.config_directory.is_none() {
            self.select_config(ctx);
        }
        let (Some((_, job)), Some(directory)) = (&self.job, self.config_directory.clone()) else {
            return;
        };
        let measurements = if with_measurements {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Select the fiducial measurements CSV")
                .add_filter("CSV", &["csv"])
                .pick_file()
            else {
                return;
            };
            Some(path)
        } else {
            None
        };
        let result = (|| {
            let job = if let Some(path) = &measurements {
                let reader = std::fs::File::open(path)
                    .with_context(|| format!("opening {}", path.display()))?;
                Alignment::fit(job, &read_measurements(reader)?)
                    .with_context(|| format!("fitting fiducials from {}", path.display()))?
                    .apply(job.clone())?
            } else {
                job.clone()
            };
            Playback::new(job, directory, measurements)
        })();
        match result {
            Ok(report) => {
                self.simulation = Some(report);
                self.error = None;
            }
            Err(error) => {
                self.error = Some(format!(
                    "Offline simulation
{error:#}"
                ))
            }
        }
    }

    fn confirm_navigation(&mut self, ctx: &egui::Context) {
        let Some(navigation) = self.ui.pending_navigation.clone() else {
            return;
        };
        if self.camera.unexported() {
            egui::Window::new("Unexported fiducial measurements")
                .order(egui::Order::Foreground)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("The current job has measurements that have not been exported.");
                    ui.horizontal(|ui| {
                        if ui.button("Review measurements").clicked() {
                            self.ui.pending_navigation = None;
                            self.camera.review_measurements();
                        } else if ui.button("Discard measurements").clicked() {
                            self.camera.reset_job();
                            ctx.request_repaint();
                        } else if ui.button("Cancel").clicked() {
                            self.ui.pending_navigation = None;
                        }
                    });
                });
            return;
        }
        if self.edits.is_empty() {
            self.complete_navigation(navigation, ctx);
            return;
        }
        egui::Window::new("Unsaved placement changes")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(match navigation {
                    Navigation::Open(_) => "Save a copy of the current job before opening another.",
                    Navigation::Close => "Save a copy of the current job before closing.",
                });
                ui.horizontal(|ui| {
                    let saved = ui.button("Save copy…").clicked() && self.save_copy();
                    let discarded = ui.button("Discard").clicked();
                    if saved || discarded {
                        if discarded {
                            self.discard_edits();
                        }
                        self.complete_navigation(navigation, ctx);
                    } else if ui.button("Cancel").clicked() {
                        self.ui.pending_navigation = None;
                    }
                });
            });
    }

    fn complete_navigation(&mut self, navigation: Navigation, ctx: &egui::Context) {
        self.ui.pending_navigation = None;
        match navigation {
            Navigation::Open(path) => self.open(path),
            Navigation::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn show_simulation(&mut self, ctx: &egui::Context) {
        let Some(report) = &mut self.simulation else {
            return;
        };
        let mut open = true;
        let mut export = false;
        let mut error = None;
        egui::Window::new("Offline simulation")
            .open(&mut open)
            .default_size([540.0, 360.0])
            .show(ctx, |ui| {
                export = ui.add_enabled(report.can_export(), egui::Button::new("Export simulated job…"))
                    .on_disabled_hover_text("Pause after at least one completed placement.")
                    .on_hover_text("Save staged edits and simulated placements in a new job. Feeder and nozzle state are excluded.")
                    .clicked();
                if let Err(cause) = report.show(ui) {
                    error = Some(format!("Offline simulation\n{cause:#}"));
                }
            });
        if let Some(error) = error {
            self.error = Some(error);
        }
        if export {
            self.select_simulation_output();
        }
        if !open {
            self.simulation = None;
        }
    }
}

fn copy_dialog(source: &Path, title: &str, suffix: &str) -> Option<PathBuf> {
    let stem = source
        .file_name()
        .unwrap_or(source.as_os_str())
        .to_string_lossy();
    let stem = stem.strip_suffix(".job.xml").unwrap_or(&stem);
    rfd::FileDialog::new()
        .set_title(title)
        .set_directory(
            source
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )
        .set_file_name(format!("{stem}-{suffix}.job.xml"))
        .add_filter("OpenPnP XML", &["xml"])
        .save_file()
}

fn matches_search(row: &PlacementTarget, query: &str) -> bool {
    query.is_empty()
        || [&row.board_id, &row.placement_id]
            .iter()
            .any(|id| id.to_lowercase().contains(query))
        || row
            .part_id
            .as_ref()
            .is_some_and(|part| part.to_lowercase().contains(query))
}

fn selection_details(
    ui: &mut egui::Ui,
    target: &PlacementTarget,
    board_enabled: bool,
) -> StagedPlacement {
    let mut state = StagedPlacement {
        enabled: target.enabled,
        placed: target.already_placed,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&target.placement_id).strong().color(TEAL));
        ui.label(target.part_id.as_deref().unwrap_or("Unassigned"));
        ui.label(format!("{:?} · {}", target.side, target.board_id));
        ui.separator();
        let pose = target.pose;
        ui.label(format!(
            "X {:.3}   Y {:.3}   Z {:.3} mm   θ {:.2}°",
            pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg
        ));
        ui.add_enabled(
            board_enabled,
            egui::Checkbox::new(&mut state.enabled, "Enabled"),
        );
        ui.checkbox(&mut state.placed, "Placed");
    });
    state
}

fn placement_color(row: &PlacementTarget) -> Color32 {
    if !row.enabled {
        MUTED
    } else if row.already_placed {
        Color32::from_rgb(129, 158, 238)
    } else {
        match row.side {
            Side::Top => TEAL,
            Side::Bottom => AMBER,
        }
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(feature = "controller")]
        if let Some(jog) = &mut self.setup_jog {
            let open = jog.show(ctx);
            if jog.running() && ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            if open {
                return;
            }
            self.setup_jog = None;
        }
        #[cfg(feature = "controller")]
        if let Some(run) = &mut self.live_run {
            let open = run.show(ctx);
            if run.running() {
                if ctx.input(|input| input.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    run.cancel();
                }
                return;
            }
            if !open {
                self.live_run = None;
            } else {
                return;
            }
        }
        if (!self.edits.is_empty() || self.camera.unexported())
            && ctx.input(|input| input.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ui.pending_navigation = Some(Navigation::Close);
        }
        let mut commands = CommandQueue::new();
        let open_shortcut =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
        if open_shortcut {
            commands.push(AppCommand::OpenJob);
        }
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        });
        if let Some(path) = dropped {
            commands.push(AppCommand::OpenPath(path));
        }
        let save_shortcut =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        if save_shortcut && !self.edits.is_empty() {
            commands.push(AppCommand::SaveCopy);
        }

        self.show_shell(ctx, &mut commands);
        self.confirm_navigation(ctx);
        self.show_simulation(ctx);
        self.session
            .camera
            .show(ctx, self.session.job.as_ref().map(|(_, job)| job));
        for command in commands.drain() {
            command.apply(self, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpnp::job::load_job;
    use openpnp::runtime::JobRun;

    #[test]
    fn simulated_copy_restarts_with_remaining_placements_and_preserves_source() {
        let fixtures = Path::new("src/test/resources/config/JobProcessorTest");
        let dir = tempfile::tempdir().unwrap();
        let name = "pnp-test-panelized.job.xml";
        for file in [name, "pnp-test.board.xml", "pnp-test.panel.xml"] {
            std::fs::copy(fixtures.join(file), dir.path().join(file)).unwrap();
        }
        let source = dir.path().join(name);
        let original = std::fs::read(&source).unwrap();
        let mut desktop = Desktop::default();
        desktop.open(source.clone());
        desktop.stage(
            0,
            StagedPlacement {
                enabled: false,
                placed: false,
            },
        );
        let job = &desktop.job.as_ref().unwrap().1;
        assert!(!job.simulated);
        assert_eq!(job.pending().count(), 95);
        desktop.simulation = Some(Playback::new(job.clone(), fixtures.to_owned(), None).unwrap());
        let output = dir.path().join("offline-simulated.job.xml");
        assert!(desktop.export_simulation(&output).is_err());
        let playback = desktop.simulation.as_mut().unwrap();
        for _ in 0..4 {
            playback.single_step().unwrap();
        }
        assert_eq!(playback.completed_placements().len(), 1);
        desktop.export_simulation(&output).unwrap();
        assert!(desktop.export_simulation(&source).is_err());
        assert!(desktop.export_simulation(&output).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert_eq!(desktop.edits.len(), 1);
        assert_eq!(desktop.job.as_ref().unwrap().1.pending().count(), 95);

        let copy = load_job(output).unwrap();
        assert!(copy.simulated);
        assert!(!copy.placements[0].enabled);
        let config = Configuration::load(fixtures).unwrap();
        let restarted = JobRun::new(&copy, config.machine_configuration()).unwrap();
        assert_eq!(restarted.total_placements(), 94);
    }

    #[test]
    fn loading_configuration_populates_desktop_state_and_keeps_old_config_on_error() {
        let fixtures = Path::new("src/test/resources/config/JobProcessorTest");
        let mut desktop = Desktop::default();
        assert!(desktop.configuration.is_none());
        desktop.load_configuration(fixtures).unwrap();
        assert_eq!(desktop.config_directory.as_deref(), Some(fixtures));
        let configuration = desktop.configuration.as_ref().unwrap();
        assert_eq!(configuration.directory(), fixtures);
        assert_eq!(
            configuration.machine_xml_path(),
            fixtures.join("machine.xml")
        );
        assert!(configuration.parts().contains_key("R0805-1K"));
        assert!(configuration.packages().contains_key("R0805"));
        assert_eq!(configuration.nozzles().len(), 2);

        let missing = tempfile::tempdir().unwrap();
        assert!(desktop.load_configuration(missing.path()).is_err());
        assert_eq!(desktop.config_directory.as_deref(), Some(fixtures));
        assert!(desktop.configuration.is_some());
    }

    #[test]
    fn staging_can_be_reversed_without_creating_a_job_change() {
        let mut desktop = Desktop::default();
        desktop.open(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/EAT001/EAT001.job.xml"));
        let index = desktop
            .job
            .as_ref()
            .unwrap()
            .1
            .placements
            .iter()
            .position(|row| row.enabled)
            .unwrap();
        desktop.stage(
            index,
            StagedPlacement {
                enabled: false,
                placed: true,
            },
        );
        assert_eq!(desktop.edits.len(), 1);
        assert!(desktop.job.as_ref().unwrap().1.placements[index].already_placed);

        desktop.stage(
            index,
            StagedPlacement {
                enabled: true,
                placed: false,
            },
        );
        assert!(desktop.edits.is_empty());
    }
}
