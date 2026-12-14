#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod preview;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Color32, RichText};
use openpnp::{
    geometry::Side,
    job::{JobPlan, PlacementStateChange, PlacementTarget, load_job, write_edited_job},
    machine::MachineConfiguration,
    simulation::{Operation, simulate},
};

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

            let mut app = Desktop::default();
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
    edits: BTreeMap<usize, StagedPlacement>,
    pending_navigation: Option<Navigation>,
    simulation: Option<SimulationReport>,
}

impl Desktop {
    fn open(&mut self, path: PathBuf) {
        match load_job(&path) {
            Ok(job) => {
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

    fn request_open(&mut self, path: PathBuf) {
        if self.edits.is_empty() {
            self.open(path);
        } else {
            self.pending_navigation = Some(Navigation::Open(path));
        }
    }

    fn save_copy(&mut self) -> bool {
        let Some((source, job)) = &self.job else {
            return false;
        };
        let stem = source
            .file_name()
            .unwrap_or(source.as_os_str())
            .to_string_lossy();
        let stem = stem.strip_suffix(".job.xml").unwrap_or(&stem);
        let output = rfd::FileDialog::new()
            .set_title("Save edited OpenPnP job")
            .set_directory(
                source
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new(".")),
            )
            .set_file_name(format!("{stem}-edited.job.xml"))
            .add_filter("OpenPnP XML", &["xml"])
            .save_file();
        let Some(output) = output else {
            return false;
        };
        let changes = self
            .edits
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
            .collect::<Vec<_>>();
        match write_edited_job(source, &output, &changes) {
            Ok(()) => {
                self.open(output);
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

    fn simulate_job(&mut self) {
        let Some((_, job)) = &self.job else { return };
        let Some(directory) = rfd::FileDialog::new()
            .set_title("Select an OpenPnP configuration folder")
            .pick_folder()
        else {
            return;
        };
        let result = MachineConfiguration::load(&directory).and_then(|config| {
            let result = simulate(job, &config)?;
            let operations = result
                .operations
                .iter()
                .map(|operation| match operation {
                    Operation::LoadTip { nozzle_id, tip_id } => {
                        format!("{nozzle_id} loads {tip_id}")
                    }
                    Operation::UnloadTip { nozzle_id, tip_id } => {
                        format!("{nozzle_id} unloads {tip_id}")
                    }
                    Operation::Feed {
                        feeder_id,
                        part_id,
                        pocket,
                    } => {
                        let pocket = pocket
                            .map(|pocket| format!(" · pocket {pocket}"))
                            .unwrap_or_default();
                        format!("{feeder_id} feeds {part_id}{pocket}")
                    }
                    Operation::Pick {
                        nozzle_id,
                        feeder_id,
                        part_id,
                        ..
                    } => format!("{nozzle_id} picks {part_id} from {feeder_id}"),
                    Operation::Place {
                        nozzle_id,
                        board_id,
                        placement_id,
                        ..
                    } => format!("{nozzle_id} places {placement_id} on {board_id}"),
                })
                .collect();
            Ok(SimulationReport {
                placements: result.placements,
                tip_changes: result.tip_changes,
                operations,
            })
        });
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
                        self.pending_navigation = None;
                        if discarded {
                            self.discard_edits();
                        }
                        match &navigation {
                            Navigation::Open(path) => self.open(path.clone()),
                            Navigation::Close => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                            }
                        }
                    } else if ui.button("Cancel").clicked() {
                        self.pending_navigation = None;
                    }
                });
            });
    }

    fn show_simulation(&mut self, ctx: &egui::Context) {
        let Some(report) = &self.simulation else {
            return;
        };
        let mut open = true;
        egui::Window::new("Offline simulation")
            .open(&mut open)
            .default_size([540.0, 360.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} placements · {} tip changes",
                    report.placements, report.tip_changes
                ));
                ui.separator();
                egui::ScrollArea::vertical().show_rows(
                    ui,
                    18.0,
                    report.operations.len(),
                    |ui, range| {
                        for line in &report.operations[range] {
                            ui.label(line);
                        }
                    },
                );
            });
        if !open {
            self.simulation = None;
        }
    }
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

struct SimulationReport {
    placements: usize,
    tip_changes: usize,
    operations: Vec<String>,
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !self.edits.is_empty() && ctx.input(|input| input.viewport().close_requested()) {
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
                            self.simulate_job();
                        }
                    });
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
            return;
        };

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
