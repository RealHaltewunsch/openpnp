//! Feeder panel and saved feeder display details.

use super::*;

const FEEDERS_KEY: &str = "feeders";

#[derive(Clone)]
struct FeederRow {
    id: String,
    name: String,
    part_id: Option<String>,
    enabled: bool,
    feed_retries: u32,
    pick_retries: u32,
    class_name: Option<String>,
    feed_options: Option<String>,
    location: Option<String>,
    saved_state: Vec<String>,
}

impl Desktop {
    pub(super) fn show_feeders_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        ui.heading("Feeders");
        ui.add_space(8.0);
        if let Some(configuration) = self.session.configuration.as_ref() {
            let machine = ConfigMachine::from_configuration(configuration);
            let feeders = sorted_configured_feeders(&machine);
            let details = feeder_display_details(configuration);
            let total = feeders.len();
            ui.label(format!("{total} configured feeder(s)"));
            if total == 0 {
                ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Feeder configuration is shown read-only. Feeder editing and live feeding are not ported to Rust yet.")
                        .small()
                        .color(MUTED),
                );
            } else {
                let query = search_field(ui, &mut self.ui.panels, FEEDERS_KEY, "Filter feeders…");
                let all_rows: Vec<FeederRow> = feeders
                    .iter()
                    .map(|feeder| feeder_row(feeder, details.get(feeder.configured_id())))
                    .collect();
                let rows: Vec<FeederRow> = all_rows
                    .into_iter()
                    .filter(|row| {
                        let part = row.part_id.as_deref().unwrap_or("");
                        let saved = row.saved_state.join(" ");
                        let fields = [
                            row.id.as_str(),
                            row.name.as_str(),
                            part,
                            row.class_name.as_deref().unwrap_or(""),
                            row.feed_options.as_deref().unwrap_or(""),
                            row.location.as_deref().unwrap_or(""),
                            saved.as_str(),
                        ];
                        matches_filter(&query, &fields)
                    })
                    .collect();
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    if !query.is_empty() {
                        ui.label(format!(
                            "{} of {total} configured feeder(s) match the filter",
                            rows.len()
                        ));
                    }
                    let selected = self
                        .ui
                        .panels
                        .selected(FEEDERS_KEY)
                        .map(str::to_owned)
                        .filter(|id| rows.iter().any(|row| &row.id == id))
                        .or_else(|| rows.first().map(|row| row.id.clone()));
                    let columns = [
                        TableColumn::remainder("Feeder ID"),
                        TableColumn::initial("Part", 60.0),
                        TableColumn::initial("Enabled", 44.0),
                        TableColumn::initial("Retries", 50.0),
                    ];
                    let table_height = table_max_height(ui);
                    let clicked = text_table(
                        ui,
                        "feeders_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |row| row.id.clone(),
                        |row| {
                            vec![
                                row.id.clone(),
                                or_dash(row.part_id.as_deref()).to_owned(),
                                if row.enabled { "yes" } else { "no" }.to_owned(),
                                format!("{}/{}", row.feed_retries, row.pick_retries),
                            ]
                        },
                        table_height,
                    );
                    if let Some(key) = &clicked {
                        self.ui.panels.select(FEEDERS_KEY, key.clone());
                    }
                    let active = clicked.as_deref().or(selected.as_deref());
                    ui.add_space(4.0);
                    ui.label(RichText::new("Feeder details").strong());
                    detail_area(ui, FEEDERS_KEY, |ui| {
                        let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                        else {
                            ui.label(
                                RichText::new("Select a feeder to inspect its details.")
                                    .color(MUTED),
                            );
                            return;
                        };
                        let part_defined = row
                            .part_id
                            .as_deref()
                            .is_some_and(|id| configuration.part(id).is_some());
                        let part_status = match row.part_id.as_deref() {
                            None => "not assigned",
                            Some(_) if part_defined => "defined in parts.xml",
                            Some(_) => "missing from parts.xml",
                        };
                        let fields = vec![
                            ("Feeder ID", row.id.clone()),
                            (
                                "Name",
                                if row.name.is_empty() {
                                    "-".to_owned()
                                } else {
                                    row.name.clone()
                                },
                            ),
                            (
                                "Part ID",
                                row.part_id
                                    .clone()
                                    .filter(|part| !part.is_empty())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            ("Part status", part_status.to_owned()),
                            ("Enabled", if row.enabled { "yes" } else { "no" }.to_owned()),
                            ("Feed retries", row.feed_retries.to_string()),
                            ("Pick retries", row.pick_retries.to_string()),
                            ("Class/type", or_dash(row.class_name.as_deref()).to_owned()),
                            (
                                "Feed options",
                                or_dash(row.feed_options.as_deref()).to_owned(),
                            ),
                            ("Pick location", or_dash(row.location.as_deref()).to_owned()),
                            (
                                "Saved state",
                                if row.saved_state.is_empty() {
                                    "none".to_owned()
                                } else {
                                    row.saved_state.join("; ")
                                },
                            ),
                        ];
                        detail_form(ui, &row.id, &fields);
                        for warning in
                            feeder_validation_messages(row.part_id.as_deref(), part_defined)
                        {
                            validation_warning(ui, &warning);
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Feeder configuration is shown read-only. Feeder editing and live feeding are not ported to Rust yet.")
                                .small()
                                .color(MUTED),
                        );
                    });
                }
            }
        } else {
            show_no_configuration(
                ui,
                self.session.config_directory.as_deref(),
                &mut select_config,
            );
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }
}

fn feeder_row(feeder: &ConfigFeeder, detail: Option<&FeederDisplayDetail>) -> FeederRow {
    FeederRow {
        id: feeder.configured_id().to_owned(),
        name: feeder.configured_name().to_owned(),
        part_id: feeder.configured_part_id().map(str::to_owned),
        enabled: feeder.configured_enabled(),
        feed_retries: feeder.feed_retry_count(),
        pick_retries: feeder.pick_retry_count(),
        class_name: detail.and_then(|detail| detail.class_name.clone()),
        feed_options: detail.and_then(|detail| detail.feed_options.clone()),
        location: detail.and_then(|detail| detail.location.clone()),
        saved_state: detail
            .map(|detail| detail.saved_state.clone())
            .unwrap_or_default(),
    }
}

fn feeder_validation_messages(part_id: Option<&str>, part_defined: bool) -> Vec<String> {
    match part_id {
        None => vec!["No part is assigned to this feeder.".to_owned()],
        Some(id) if !part_defined => {
            vec![format!("Part {id:?} is not defined in parts.xml.")]
        }
        Some(_) => Vec::new(),
    }
}

/// Configured enabled feeders sorted by feeder ID.
pub(super) fn sorted_configured_feeders(machine: &ConfigMachine) -> Vec<&ConfigFeeder> {
    let mut feeders: Vec<_> = machine.configured_feeders().iter().collect();
    feeders.sort_unstable_by(|left, right| left.configured_id().cmp(right.configured_id()));
    feeders
}

/// Read-only saved feeder details from `machine.xml` for display. The public
/// `ConfigFeeder` API only exposes identity and retry counters, so the desktop
/// panel reads tolerant class/location/feed-option details from the saved file
/// without changing the core configuration model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FeederDisplayDetail {
    pub(super) class_name: Option<String>,
    pub(super) feed_options: Option<String>,
    pub(super) location: Option<String>,
    pub(super) saved_state: Vec<String>,
}

pub(super) fn feeder_display_details(
    configuration: &Configuration,
) -> HashMap<String, FeederDisplayDetail> {
    let mut details = HashMap::new();
    let Ok(source) = fs::read_to_string(configuration.machine_xml_path()) else {
        return details;
    };
    let Ok(document) = roxmltree::Document::parse(&source) else {
        return details;
    };
    let Some(machine) = document
        .descendants()
        .find(|node| node.is_element() && node.has_tag_name("machine"))
    else {
        return details;
    };
    for wrapper in machine.children().filter(|node| {
        node.is_element() && (node.has_tag_name("feeders") || node.has_tag_name("feeder"))
    }) {
        let feeders: Vec<_> = if wrapper.has_tag_name("feeders") {
            wrapper
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("feeder"))
                .collect()
        } else {
            vec![wrapper]
        };
        for feeder in feeders {
            let Some(id) = feeder
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            if details.contains_key(id) {
                continue;
            }
            let class_name = feeder
                .attribute("class")
                .map(str::trim)
                .filter(|class| !class.is_empty())
                .map(|class| class.rsplit('.').next().unwrap_or(class).to_owned());
            let feed_options = feeder
                .attribute("feed-options")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let location = feeder
                .children()
                .find(|node| node.is_element() && node.has_tag_name("location"))
                .map(format_saved_location_node);
            let mut saved_state = Vec::new();
            for attribute in [
                "actuator-name",
                "post-pick-actuator-name",
                "move-before-feed",
                "recycle-support",
                "feed-count",
                "max-feed-count",
                "feed-retry-count",
                "pick-retry-count",
                "tape-type",
            ] {
                if let Some(value) = feeder
                    .attribute(attribute)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    saved_state.push(format!("{attribute} {value}"));
                }
            }
            for child in feeder.children().filter(|node| node.is_element()) {
                let name = child.tag_name().name();
                if !matches!(name, "part-pitch" | "feed-speed" | "part-pitch-mm") {
                    continue;
                }
                let value = child
                    .attribute("value")
                    .or_else(|| child.text())
                    .map(str::trim);
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    let units = child.attribute("units").map(str::trim);
                    saved_state.push(match units.filter(|units| !units.is_empty()) {
                        Some(units) => format!("{name} {value} {units}"),
                        None => format!("{name} {value}"),
                    });
                }
            }
            details.insert(
                id.to_owned(),
                FeederDisplayDetail {
                    class_name,
                    feed_options,
                    location,
                    saved_state,
                },
            );
        }
    }
    details
}

pub(super) fn format_saved_location_node(node: roxmltree::Node<'_, '_>) -> String {
    let units = node.attribute("units").unwrap_or("?");
    let coordinate = |name: &str| node.attribute(name).unwrap_or("?");
    format!(
        "x {} y {} z {} rotation {} ({units})",
        coordinate("x"),
        coordinate("y"),
        coordinate("z"),
        coordinate("rotation")
    )
}

/// Enabled feeders as `(feeder_id, part_id)`, sorted by feeder ID.
#[cfg(test)]
pub(super) fn sorted_feeders(configuration: &Configuration) -> Vec<(&str, &str)> {
    let mut feeders: Vec<_> = configuration
        .feeder_ids()
        .map(|(part_id, feeder_id)| (feeder_id, part_id))
        .collect();
    feeders.sort_unstable_by(|left, right| left.0.cmp(right.0));
    feeders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feeder_validation_flags_missing_part_assignments() {
        let missing = feeder_validation_messages(Some("MISSING"), false);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("MISSING"));
        assert_eq!(feeder_validation_messages(None, false).len(), 1);
        assert!(feeder_validation_messages(Some("R0805"), true).is_empty());
    }
}
