//! Shared read-only UI helpers used by desktop shell panels.

use egui_extras::{Column, TableBuilder};

use super::*;
use crate::state::PanelState;

/// Preferred width rule for a column in [`text_table`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TableColumnWidth {
    Initial(f32),
    Remainder,
}

/// Header and width for one column in a compact panel table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TableColumn {
    pub(super) title: &'static str,
    pub(super) width: TableColumnWidth,
}

impl TableColumn {
    pub(super) const fn initial(title: &'static str, width: f32) -> Self {
        Self {
            title,
            width: TableColumnWidth::Initial(width),
        }
    }

    pub(super) const fn remainder(title: &'static str) -> Self {
        Self {
            title,
            width: TableColumnWidth::Remainder,
        }
    }
}

pub(super) fn show_no_configuration(
    ui: &mut egui::Ui,
    directory: Option<&Path>,
    select_config: &mut bool,
) {
    ui.label(RichText::new("No configuration is loaded.").color(MUTED));
    if let Some(directory) = directory {
        ui.small(directory.display().to_string());
    }
    if ui.button("Select configuration folder…").clicked() {
        *select_config = true;
    }
}

pub(super) fn show_warnings(ui: &mut egui::Ui, configuration: &Configuration) {
    if configuration.warnings().is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(RichText::new("Load warnings").strong().color(AMBER));
    for warning in configuration.warnings() {
        ui.colored_label(AMBER, warning);
    }
}

/// Search box backed by persistent panel state. Returns the normalized query.
pub(super) fn search_field(
    ui: &mut egui::Ui,
    panels: &mut PanelState,
    key: &'static str,
    hint: &str,
) -> String {
    let query = panels.search_mut(key);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 48.0).max(80.0);
        ui.add_sized(
            [width, 22.0],
            egui::TextEdit::singleline(&mut *query).hint_text(hint),
        );
        if !query.is_empty() && ui.small_button("Clear").clicked() {
            query.clear();
        }
    });
    query.trim().to_lowercase()
}

/// Case-insensitive match of a query against any of the supplied fields.
pub(super) fn matches_filter(query: &str, fields: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || fields
            .iter()
            .any(|field| field.to_lowercase().contains(&query))
}

/// Single-line table cell that truncates and shows the full text on hover.
pub(super) fn text_cell(ui: &mut egui::Ui, text: &str) {
    let shown = if text.is_empty() { "-" } else { text };
    let response = ui.add(egui::Label::new(shown).truncate());
    if shown.chars().count() > 16 {
        response.on_hover_text(shown);
    }
}

/// Maximum height for a panel's table so the detail form keeps room below it.
pub(super) fn table_max_height(ui: &egui::Ui) -> f32 {
    (ui.available_height() * 0.42).clamp(110.0, 300.0)
}

/// Virtualized, resizable table with selectable rows. Returns the key of a
/// clicked row.
#[allow(clippy::too_many_arguments)]
pub(super) fn text_table<T>(
    ui: &mut egui::Ui,
    id: &'static str,
    columns: &[TableColumn],
    rows: &[T],
    selected: Option<&str>,
    row_key: impl Fn(&T) -> String,
    row_cells: impl Fn(&T) -> Vec<String>,
    max_height: f32,
) -> Option<String> {
    ui.push_id(("panel_table", id), |ui| {
        let mut clicked = None;
        let mut table = TableBuilder::new(ui)
            .id_salt(id)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .auto_shrink([false, true])
            .max_scroll_height(max_height.max(40.0));
        for column in columns {
            table = table.column(match column.width {
                TableColumnWidth::Initial(width) => {
                    Column::initial(width).clip(true).at_least(36.0)
                }
                TableColumnWidth::Remainder => Column::remainder().clip(true).at_least(56.0),
            });
        }
        table
            .header(22.0, |mut header| {
                for column in columns {
                    header.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(column.title).strong()).truncate());
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, rows.len(), |mut row| {
                    let index = row.index();
                    let item = &rows[index];
                    let key = row_key(item);
                    let cells = row_cells(item);
                    debug_assert_eq!(cells.len(), columns.len());
                    row.set_selected(selected == Some(key.as_str()));
                    for cell in cells {
                        row.col(|ui| {
                            text_cell(ui, &cell);
                        });
                    }
                    if row.response().clicked() {
                        clicked = Some(key);
                    }
                });
            });
        clicked
    })
    .inner
}

/// Break long unbroken identifiers and paths so they stay readable in narrow
/// detail forms instead of extending past the panel edge.
pub(super) fn wrap_value(text: &str) -> String {
    const LIMIT: usize = 28;
    let mut output = String::with_capacity(text.len() + 8);
    for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
            output.push('\n');
        }
        let mut current = String::new();
        for (word_index, word) in line.split(' ').enumerate() {
            if word_index > 0 {
                current.push(' ');
            }
            if word.chars().count() <= LIMIT {
                current.push_str(word);
                continue;
            }
            if !current.trim().is_empty() {
                output.push_str(&current);
                output.push('\n');
                current.clear();
            }
            let mut chunk = String::new();
            let mut chunk_len = 0usize;
            for ch in word.chars() {
                chunk.push(ch);
                chunk_len += 1;
                let is_separator = matches!(ch, '/' | '\\' | '_' | '-' | '.' | ':' | ',');
                if chunk_len >= LIMIT || (is_separator && chunk_len >= LIMIT - 10) {
                    output.push_str(&chunk);
                    output.push('\n');
                    chunk.clear();
                    chunk_len = 0;
                }
            }
            current = chunk;
        }
        if !current.is_empty() {
            output.push_str(&current);
        }
    }
    output.trim_end_matches('\n').to_owned()
}

/// Label/value form fields that wrap at the panel width instead of clipping.
pub(super) fn detail_form(ui: &mut egui::Ui, id: impl std::hash::Hash, fields: &[(&str, String)]) {
    ui.push_id(("detail_form", id), |ui| {
        for (label, value) in fields {
            ui.add(egui::Label::new(
                RichText::new(*label).small().strong().color(MUTED),
            ));
            let value = if value.is_empty() {
                "-".to_owned()
            } else {
                wrap_value(value)
            };
            ui.add(egui::Label::new(value).wrap_mode(egui::TextWrapMode::Wrap));
            ui.add_space(2.0);
        }
    });
}

/// Scrollable detail area below a panel table, using the remaining height.
pub(super) fn detail_area(
    ui: &mut egui::Ui,
    key: &'static str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::ScrollArea::vertical()
        .id_salt(("panel_detail", key))
        .auto_shrink([false, false])
        .show(ui, add_contents);
}

pub(super) fn validation_warning(ui: &mut egui::Ui, text: &str) {
    ui.colored_label(AMBER, format!("Validation: {text}"));
}

pub(super) fn no_matches_note(ui: &mut egui::Ui) {
    ui.label(RichText::new("No entries match the current filter.").color(MUTED));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_matches_any_field_case_insensitively() {
        assert!(matches_filter("", &["anything"]));
        assert!(matches_filter("  R0805 ", &["part id", "R0805 package"]));
        assert!(matches_filter("10k", &["R-0805-10K", "0805"]));
        assert!(!matches_filter("missing", &["R-0805-10K", "0805"]));
    }

    #[test]
    fn wrap_value_splits_long_identifiers_and_paths() {
        let wrapped =
            wrap_value("C:\\Users\\Julius\\Downloads\\blade10-operations\\board.board.xml");
        assert!(wrapped.lines().all(|line| line.chars().count() <= 28));
        assert!(wrapped.lines().count() > 1);
        let id = wrap_value("DFN-6_L4.0-W4.0-P1.0-TL-EP2.7-GX2431D");
        assert!(id.lines().all(|line| line.chars().count() <= 28));
        assert!(id.replace('\n', "").contains("GX2431D"));
        assert_eq!(wrap_value("short"), "short");
    }
}
