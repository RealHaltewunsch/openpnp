use eframe::egui::{self, RichText};
use openpnp::geometry::Side;

use super::Desktop;
use crate::commands::{AppCommand, CommandQueue};
use crate::theme::{AMBER, MUTED, SURFACE};
use crate::{matches_search, placement_color, selection_details};

impl Desktop {
    pub(super) fn show_job_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let Self {
            session,
            ui: ui_state,
        } = self;
        let Some((_, job)) = &session.job else {
            ui.add_space(ui.available_height() * 0.4);
            ui.vertical_centered(|ui| {
                if ui.button("Open an OpenPnP job…").clicked() {
                    commands.push(AppCommand::OpenJob);
                }
            });
            return;
        };

        if job.simulated {
            egui::TopBottomPanel::top("simulation_warning").show_inside(ui, |ui| {
                ui.colored_label(AMBER, "Offline simulation · Placed entries include simulated placements. Do not use for production.");
            });
        }

        let visible = egui::SidePanel::left("placements")
            .default_width(235.0)
            .min_width(185.0)
            .frame(egui::Frame::default().fill(SURFACE).inner_margin(12))
            .show_inside(ui, |ui| {
                ui.heading("Placements");
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.search)
                        .desired_width(f32::INFINITY)
                        .hint_text("Find reference, board or part"),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut ui_state.side, None, "Both sides");
                    ui.selectable_value(&mut ui_state.side, Some(Side::Top), "Top");
                    ui.selectable_value(&mut ui_state.side, Some(Side::Bottom), "Bottom");
                });
                ui.checkbox(&mut ui_state.only_pending, "Pending only");
                ui.separator();

                let query = ui_state.search.trim().to_lowercase();
                let visible = job
                    .placements
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        ui_state.side.is_none_or(|side| row.side == side)
                            && (!ui_state.only_pending || (row.enabled && !row.already_placed))
                            && matches_search(row, &query)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if ui_state
                    .selection
                    .is_some_and(|index| visible.binary_search(&index).is_err())
                {
                    ui_state.selection = None;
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
                                    .selectable_label(ui_state.selection == Some(*index), label)
                                    .on_hover_text(row.part_id.as_deref().unwrap_or("Unassigned"))
                                    .clicked()
                                {
                                    ui_state.selection = Some(*index);
                                }
                            }
                        });
                }
                visible
            })
            .inner;

        let edit = egui::CentralPanel::default()
            .show_inside(ui, |ui| {
                let mut edit = None;
                ui.horizontal(|ui| {
                    ui.heading("Machine preview");
                    if ui.button("Fit").clicked() {
                        ui_state.preview.fit();
                    }
                });
                if let Some(index) = ui_state.selection {
                    let target = &job.placements[index];
                    let board_enabled = job
                        .boards
                        .iter()
                        .any(|board| board.id == target.board_id && board.enabled);
                    let state = selection_details(ui, target, board_enabled);
                    edit = Some((index, state));
                }
                ui.add_space(6.0);
                ui_state
                    .preview
                    .show(ui, job, &visible, ui_state.side, &mut ui_state.selection);
                edit
            })
            .inner;
        if let Some((index, state)) = edit {
            session.stage(index, state);
        }
    }
}
