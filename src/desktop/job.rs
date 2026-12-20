use eframe::egui::{self, RichText};
use openpnp::geometry::Side;

use super::{AMBER, Desktop, MUTED, SURFACE};
use crate::{matches_search, placement_color, selection_details};

impl Desktop {
    pub(super) fn show_job_panel(&mut self, ctx: &egui::Context) {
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
    }
}
