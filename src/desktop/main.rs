#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod preview;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Color32, RichText};
use openpnp::{
    geometry::Side,
    job::{JobPlan, PlacementTarget, load_job},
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
            self.open(path);
        }
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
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
            self.open(path);
        }

        egui::TopBottomPanel::top("job_toolbar")
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("OpenPnP").size(23.0).strong());
                    ui.separator();
                    if ui.button("Open job…").clicked() {
                        self.select_file();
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

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Machine preview");
                if ui.button("Fit").clicked() {
                    self.preview.fit();
                }
            });
            if let Some(index) = self.selection {
                selection_details(ui, &job.placements[index]);
            }
            ui.add_space(6.0);
            self.preview
                .show(ui, job, &visible, self.side, &mut self.selection);
        });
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

fn selection_details(ui: &mut egui::Ui, target: &PlacementTarget) {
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
    });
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
