#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod camera;
#[cfg(feature = "controller")]
mod live_run;
mod playback;
mod preview;
#[cfg(feature = "controller")]
mod setup;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use eframe::egui::{self, Color32, RichText};
use openpnp::{
    alignment::{Alignment, read_measurements},
    geometry::Side,
    job::{
        JobPlan, PlacementStateChange, PlacementTarget, load_job, write_edited_job,
        write_simulated_job,
    },
    machine::{MachineConfiguration, default_config_directory},
};

use playback::Playback;
use preview::Preview;

const BACKGROUND: Color32 = Color32::from_rgb(15, 20, 26);
const SURFACE: Color32 = Color32::from_rgb(23, 31, 40);
const TEXT: Color32 = Color32::from_rgb(230, 238, 242);
const MUTED: Color32 = Color32::from_rgb(149, 169, 181);
const TEAL: Color32 = Color32::from_rgb(88, 220, 187);
const AMBER: Color32 = Color32::from_rgb(242, 187, 98);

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
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "Atkinson Hyperlegible Next".into(),
                Arc::new(egui::FontData::from_static(include_bytes!(
                    "fonts/AtkinsonHyperlegibleNext.ttf"
                ))),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "Atkinson Hyperlegible Next".into());
            context.egui_ctx.set_fonts(fonts);

            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = SURFACE;
            visuals.extreme_bg_color = BACKGROUND;
            visuals.override_text_color = Some(TEXT);
            visuals.selection.bg_fill = Color32::from_rgb(36, 82, 82);
            visuals.hyperlink_color = TEAL;
            context.egui_ctx.set_visuals(visuals);

            let mut app = Desktop {
                config_directory: default_config_directory().filter(|path| path.is_dir()),
                ..Desktop::default()
            };
            if let Some(path) = path {
                app.open(path);
            }
            Ok(Box::new(app))
        }),
    )
}

#[derive(Default)]
struct Desktop {
    job: Option<(PathBuf, JobPlan)>,
    error: Option<String>,
    search: String,
    side: Option<Side>,
    only_pending: bool,
    selection: Option<usize>,
    preview: Preview,
    camera: camera::CameraWindow,
    edits: BTreeMap<usize, StagedPlacement>,
    pending_navigation: Option<Navigation>,
    simulation: Option<Playback>,
    #[cfg(feature = "controller")]
    live_run: Option<live_run::LiveRun>,
    #[cfg(feature = "controller")]
    setup_jog: Option<setup::SetupJog>,
    config_directory: Option<PathBuf>,
    #[cfg(feature = "controller")]
    serial_port: String,
}

impl Desktop {
    fn open(&mut self, path: PathBuf) {
        self.load(path, false);
    }

    fn load(&mut self, path: PathBuf, saved_copy: bool) {
        match load_job(&path) {
            Ok(job) => {
                // A placement-only save keeps the same mark identities. If a
                // referenced board changed separately, do not mix the two jobs.
                let same_marks = saved_copy
                    && self.job.as_ref().is_some_and(|(_, source)| {
                        source.fiducials.len() == job.fiducials.len()
                            && source.fiducials.iter().zip(&job.fiducials).all(|(a, b)| {
                                a.holder_id == b.holder_id
                                    && a.fiducial_id == b.fiducial_id
                                    && a.pose == b.pose
                                    && a.side == b.side
                            })
                    });
                if !same_marks {
                    if saved_copy && self.camera.unexported() {
                        self.error = Some(format!(
                            "Saved {}. Its fiducials changed, so the original job remains open for measurement export.",
                            path.display()
                        ));
                        return;
                    }
                    self.camera.reset_job();
                }
                self.job = Some((path, job));
                self.error = None;
                self.selection = None;
                self.search.clear();
                self.side = None;
                self.only_pending = false;
                self.preview.fit();
                self.edits.clear();
                self.simulation = None;
            }
            Err(error) => {
                self.error = Some(format!("{}\n{error:#}", path.display()));
            }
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
            self.pending_navigation = Some(Navigation::Open(path));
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

    fn staged_changes(&self, job: &JobPlan) -> Vec<PlacementStateChange> {
        self.edits
            .iter()
            .map(|(index, original)| {
                let row = &job.placements[*index];
                PlacementStateChange {
                    board_id: row.board_id.clone(),
                    placement_id: row.placement_id.clone(),
                    enabled: (row.enabled != original.enabled).then_some(row.enabled),
                    placed: (row.already_placed != original.placed).then_some(row.already_placed),
                }
            })
            .collect()
    }

    fn export_simulation(&self, output: &Path) -> anyhow::Result<()> {
        let (Some((source, job)), Some(report)) = (&self.job, &self.simulation) else {
            anyhow::bail!("no simulation available")
        };
        anyhow::ensure!(
            report.can_export(),
            "pause after a simulated placement before exporting"
        );
        let mut changes = self.staged_changes(job);
        changes.extend_from_slice(report.completed_placements());
        write_simulated_job(source, output, &changes)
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
            match MachineConfiguration::load(&directory) {
                Ok(_) => {
                    if self.config_directory.as_ref() != Some(&directory) {
                        #[cfg(feature = "controller")]
                        self.serial_port.clear();
                        self.camera
                            .change_configuration(ctx, directory.join("machine.xml"));
                    }
                    self.config_directory = Some(directory);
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

    fn stage(&mut self, index: usize, state: StagedPlacement) {
        let Some((_, job)) = &mut self.job else {
            return;
        };
        let row = &mut job.placements[index];
        let before = StagedPlacement {
            enabled: row.enabled,
            placed: row.already_placed,
        };
        if state != before {
            let original = self.edits.entry(index).or_insert(before);
            if *original == state {
                self.edits.remove(&index);
            }
            row.enabled = state.enabled;
            row.already_placed = state.placed;
            self.simulation = None;
        }
    }

    fn discard_edits(&mut self) {
        if let Some((_, job)) = &mut self.job {
            for (index, original) in std::mem::take(&mut self.edits) {
                job.placements[index].enabled = original.enabled;
                job.placements[index].already_placed = original.placed;
            }
        }
        self.simulation = None;
    }

    fn confirm_navigation(&mut self, ctx: &egui::Context) {
        let Some(navigation) = self.pending_navigation.clone() else {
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
                            self.pending_navigation = None;
                            self.camera.review_measurements();
                        } else if ui.button("Discard measurements").clicked() {
                            self.camera.reset_job();
                            ctx.request_repaint();
                        } else if ui.button("Cancel").clicked() {
                            self.pending_navigation = None;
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
                        self.pending_navigation = None;
                    }
                });
            });
    }

    fn complete_navigation(&mut self, navigation: Navigation, ctx: &egui::Context) {
        self.pending_navigation = None;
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
        egui::Window::new("Offline simulation")
            .open(&mut open)
            .default_size([540.0, 360.0])
            .show(ctx, |ui| {
                export = ui.add_enabled(report.can_export(), egui::Button::new("Export simulated job…"))
                    .on_disabled_hover_text("Pause after at least one completed placement.")
                    .on_hover_text("Save staged edits and simulated placements in a new job. Feeder and nozzle state are excluded.")
                    .clicked();
                if let Err(error) = report.show(ui) {
                    self.error = Some(format!("Offline simulation\n{error:#}"));
                }
            });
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

#[derive(Clone)]
enum Navigation {
    Open(PathBuf),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StagedPlacement {
    enabled: bool,
    placed: bool,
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
            self.pending_navigation = Some(Navigation::Close);
        }
        let open_shortcut =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
        if open_shortcut {
            self.select_file();
        }
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        });
        if let Some(path) = dropped {
            self.request_open(path);
        }
        let save_shortcut =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        if save_shortcut && !self.edits.is_empty() {
            self.save_copy();
        }

        egui::TopBottomPanel::top("job_toolbar")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("OpenPnP").size(23.0).strong());
                    ui.separator();
                    ui.menu_button("Job", |ui| {
                        if ui.button("Open job…").clicked() {
                            ui.close_menu();
                            self.select_file();
                        }
                        if ui
                            .add_enabled(!self.edits.is_empty(), egui::Button::new("Save copy…"))
                            .clicked()
                        {
                            ui.close_menu();
                            self.save_copy();
                        }
                        if ui
                            .add_enabled(
                                !self.edits.is_empty(),
                                egui::Button::new("Discard changes"),
                            )
                            .clicked()
                        {
                            ui.close_menu();
                            self.discard_edits();
                        }
                        if ui
                            .add_enabled(self.job.is_some(), egui::Button::new("Simulate…"))
                            .clicked()
                        {
                            ui.close_menu();
                            self.simulate_job(ui.ctx(), false);
                        }
                        #[cfg(feature = "controller")]
                        if ui.button("Recover interrupted job…")
                            .on_hover_text("Export confirmed placements. The machine reservation stays in place.")
                            .clicked()
                        {
                            ui.close_menu();
                            self.recover_live_job();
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
                                if self.config_directory.is_none() {
                                    self.select_config(ui.ctx());
                                }
                                if let (Some((source, plan)), Some(config)) =
                                    (&self.job, &self.config_directory)
                                {
                                    self.live_run = Some(live_run::LiveRun::new(
                                        source.clone(),
                                        config.clone(),
                                        plan.clone(),
                                        self.serial_port.trim().to_owned(),
                                    ));
                                }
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
                            self.simulate_job(ui.ctx(), true);
                        }
                    });
                    ui.menu_button("Machine", |ui| {
                        if let Some(directory) = &self.config_directory {
                            ui.label(directory.display().to_string());
                        }
                        if ui.button("Select configuration folder…").clicked() {
                            ui.close_menu();
                            self.select_config(ui.ctx());
                        }
                        #[cfg(feature = "controller")]
                        if let Some(directory) = &self.config_directory {
                            ui.label("Serial port override");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.serial_port)
                                    .hint_text("Use configured connection"),
                            );
                            if ui.button("Machine setup…").clicked() {
                                ui.close_menu();
                                self.setup_jog = Some(setup::SetupJog::new(
                                    directory.clone(),
                                    self.serial_port.trim().to_owned(),
                                ));
                            }
                        }
                    });
                    if ui.button("Camera…").clicked() {
                        self.camera.open();
                        if let Some(directory) = &self.config_directory {
                            self.camera
                                .load_default_profiles(ui.ctx(), directory.join("machine.xml"));
                        }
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
        if let Some(error) = &self.error {
            let dismiss = egui::TopBottomPanel::top("job_error")
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let dismiss = ui.button("Dismiss").clicked();
                        ui.label(RichText::new(error).color(AMBER));
                        dismiss
                    })
                    .inner
                })
                .inner;
            if dismiss {
                self.error = None;
            }
        }

        let Some((_, job)) = &self.job else {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(ui.available_height() * 0.4);
                ui.vertical_centered(|ui| {
                    if ui.button("Open an OpenPnP job…").clicked() {
                        self.select_file();
                    }
                });
            });
            self.camera.show(ctx, None);
            return;
        };

        if job.simulated {
            egui::TopBottomPanel::top("simulation_warning").show(ctx, |ui| {
                ui.colored_label(AMBER, "Offline simulation · Placed entries include simulated placements. Do not use for production.");
            });
        }

        let visible = egui::SidePanel::left("placements")
            .default_width(280.0)
            .min_width(210.0)
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(12))
            .show(ctx, |ui| {
                ui.heading("Placements");
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(f32::INFINITY)
                        .hint_text("Find reference, board or part"),
                );
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.side, None, "Both sides");
                    ui.selectable_value(&mut self.side, Some(Side::Top), "Top");
                    ui.selectable_value(&mut self.side, Some(Side::Bottom), "Bottom");
                });
                ui.checkbox(&mut self.only_pending, "Pending only");
                ui.separator();

                let query = self.search.trim().to_lowercase();
                let visible = job
                    .placements
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        self.side.is_none_or(|side| row.side == side)
                            && (!self.only_pending || (row.enabled && !row.already_placed))
                            && matches_search(row, &query)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if self
                    .selection
                    .is_some_and(|index| visible.binary_search(&index).is_err())
                {
                    self.selection = None;
                }
                if visible.is_empty() {
                    ui.label(RichText::new("No matching placements").color(MUTED));
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show_rows(ui, 24.0, visible.len(), |ui, range| {
                            for index in &visible[range] {
                                let row = &job.placements[*index];
                                let text = format!("{} · {}", row.placement_id, row.board_id);
                                let label = RichText::new(text).color(placement_color(row));
                                if ui
                                    .selectable_label(self.selection == Some(*index), label)
                                    .on_hover_text(row.part_id.as_deref().unwrap_or("Unassigned"))
                                    .clicked()
                                {
                                    self.selection = Some(*index);
                                }
                            }
                        });
                }
                visible
            })
            .inner;

        let edit = egui::CentralPanel::default()
            .show(ctx, |ui| {
                let mut edit = None;
                ui.horizontal(|ui| {
                    ui.heading("Machine preview");
                    if ui.button("Fit").clicked() {
                        self.preview.fit();
                    }
                });
                if let Some(index) = self.selection {
                    let target = &job.placements[index];
                    let board_enabled = job
                        .boards
                        .iter()
                        .any(|board| board.id == target.board_id && board.enabled);
                    let state = selection_details(ui, target, board_enabled);
                    edit = Some((index, state));
                }
                ui.add_space(6.0);
                self.preview
                    .show(ui, job, &visible, self.side, &mut self.selection);
                edit
            })
            .inner;
        if let Some((index, state)) = edit {
            self.stage(index, state);
        }
        self.confirm_navigation(ctx);
        self.show_simulation(ctx);
        self.camera.show(ctx, self.job.as_ref().map(|(_, job)| job));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use openpnp::{machine::MachineConfiguration, runtime::JobRun};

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
        let config = MachineConfiguration::load(fixtures).unwrap();
        let restarted = JobRun::new(&copy, &config).unwrap();
        assert_eq!(restarted.total_placements(), 94);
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
