//! Feeder panel and saved feeder display details.

use super::*;

impl Desktop {
    pub(super) fn show_feeders_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Feeders");
            ui.add_space(8.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            let machine = ConfigMachine::from_configuration(configuration);
            let feeders = sorted_configured_feeders(&machine);
            ui.label(format!("{} enabled feeder(s)", feeders.len()));
            if feeders.is_empty() {
                ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("feeders_table")
                        .striped(true)
                        .num_columns(6)
                        .show(ui, |ui| {
                            for header in [
                                "Feeder ID",
                                "Name",
                                "Part ID",
                                "Enabled",
                                "Feed retries",
                                "Pick retries",
                            ] {
                                ui.label(RichText::new(header).strong());
                            }
                            ui.end_row();
                            for feeder in feeders {
                                ui.label(feeder.configured_id());
                                ui.label(feeder.configured_name());
                                ui.label(or_dash(feeder.configured_part_id()));
                                ui.label(if feeder.configured_enabled() {
                                    "yes"
                                } else {
                                    "no"
                                });
                                ui.label(feeder.feed_retry_count().to_string());
                                ui.label(feeder.pick_retry_count().to_string());
                                ui.end_row();
                            }
                        });
                });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Feeder configuration is shown read-only. Feeder editing and live feeding are not ported to Rust yet.",
                )
                .color(MUTED),
            );
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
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
