//! Parts and Packages display panels.

use super::*;

const PARTS_KEY: &str = "parts";
const PACKAGES_KEY: &str = "packages";

#[derive(Clone)]
struct PartRow {
    id: String,
    package_id: String,
    height: String,
}

#[derive(Clone)]
struct PackageRow {
    id: String,
    description: String,
    size: String,
    tips: Vec<String>,
}

impl Desktop {
    pub(super) fn show_parts_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        ui.heading("Parts");
        ui.add_space(8.0);
        if let Some(configuration) = self.session.configuration.as_ref() {
            let total = configuration.parts().len();
            ui.label(format!("{total} part(s) in parts.xml"));
            if total == 0 {
                ui.label(RichText::new("No parts are defined in parts.xml.").color(MUTED));
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Parts are shown read-only. Editing parts.xml is not ported to Rust yet.",
                    )
                    .small()
                    .color(MUTED),
                );
            } else {
                let query = search_field(ui, &mut self.ui.panels, PARTS_KEY, "Filter parts…");
                let mut rows: Vec<PartRow> = configuration
                    .parts()
                    .iter()
                    .filter_map(|(id, part)| {
                        let name = part.name.clone().unwrap_or_default();
                        let package_id = part.package_id.clone();
                        let height = match part.height_mm {
                            Some(height) => format!("{height:.3} mm"),
                            None => "unknown".to_owned(),
                        };
                        let fields = [id.as_str(), name.as_str(), package_id.as_str()];
                        matches_filter(&query, &fields).then(|| PartRow {
                            id: id.clone(),
                            package_id,
                            height,
                        })
                    })
                    .collect();
                rows.sort_by(|left, right| left.id.cmp(&right.id));
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    if !query.is_empty() {
                        ui.label(format!(
                            "{} of {total} part(s) match the filter",
                            rows.len()
                        ));
                    }
                    let selected = self
                        .ui
                        .panels
                        .selected(PARTS_KEY)
                        .map(str::to_owned)
                        .filter(|id| rows.iter().any(|row| &row.id == id))
                        .or_else(|| rows.first().map(|row| row.id.clone()));
                    let columns = [
                        TableColumn::remainder("ID"),
                        TableColumn::initial("Package", 62.0),
                        TableColumn::initial("Height", 62.0),
                    ];
                    let table_height = table_max_height(ui);
                    let clicked = text_table(
                        ui,
                        "parts_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |row| row.id.clone(),
                        |row| {
                            vec![
                                row.id.clone(),
                                or_dash(Some(row.package_id.as_str())).to_owned(),
                                row.height.clone(),
                            ]
                        },
                        table_height,
                    );
                    if let Some(key) = &clicked {
                        self.ui.panels.select(PARTS_KEY, key.clone());
                    }
                    let active = clicked.as_deref().or(selected.as_deref());
                    ui.add_space(4.0);
                    ui.label(RichText::new("Part details").strong());
                    detail_area(ui, PARTS_KEY, |ui| {
                        let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                        else {
                            ui.label(
                                RichText::new("Select a part to inspect its details.").color(MUTED),
                            );
                            return;
                        };
                        let Some(part) = configuration.part(&row.id) else {
                            ui.label(
                                RichText::new("The selected part is no longer in parts.xml.")
                                    .color(MUTED),
                            );
                            return;
                        };
                        let package = configuration.package(&part.package_id);
                        let package_tips = package
                            .map(|package| sorted_tips(package.compatible_nozzle_tip_ids.clone()))
                            .or_else(|| {
                                configuration
                                    .package_tips(&part.package_id)
                                    .map(|tips| sorted_tips(tips.iter().cloned().collect()))
                            })
                            .unwrap_or_default();
                        let mut fields = vec![
                            ("ID", part.id.clone()),
                            (
                                "Name",
                                part.name
                                    .clone()
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            (
                                "Package",
                                if part.package_id.trim().is_empty() {
                                    "-".to_owned()
                                } else {
                                    part.package_id.clone()
                                },
                            ),
                            (
                                "Package status",
                                if part.package_id.trim().is_empty() {
                                    "not assigned".to_owned()
                                } else if package.is_some() {
                                    "defined in packages.xml".to_owned()
                                } else {
                                    "missing from packages.xml".to_owned()
                                },
                            ),
                        ];
                        if let Some(package) = package {
                            fields.push((
                                "Package description",
                                package
                                    .description
                                    .clone()
                                    .unwrap_or_else(|| "-".to_owned()),
                            ));
                            fields.push((
                                "Tape specification",
                                package
                                    .tape_specification
                                    .clone()
                                    .unwrap_or_else(|| "-".to_owned()),
                            ));
                        }
                        fields.extend([
                            (
                                "Compatible nozzle tips",
                                if package_tips.is_empty() {
                                    "none".to_owned()
                                } else {
                                    package_tips.join(", ")
                                },
                            ),
                            ("Height (saved)", format_optional_length(Some(part.height))),
                            (
                                "Height (mm)",
                                part.height_mm
                                    .map(|height| format!("{height:.3} mm"))
                                    .unwrap_or_else(|| "unknown".to_owned()),
                            ),
                            (
                                "Through-board depth",
                                format_optional_length(Some(part.through_board_depth)),
                            ),
                            ("Speed", part.speed.to_string()),
                            ("Pick retries", part.pick_retry_count.to_string()),
                        ]);
                        detail_form(ui, &row.id, &fields);
                        for warning in part_validation_messages(
                            &part.package_id,
                            package.is_some(),
                            !part.is_part_height_unknown(),
                        ) {
                            validation_warning(ui, &warning);
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Parts are shown read-only. Editing parts.xml is not ported to Rust yet.")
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

    pub(super) fn show_packages_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        ui.heading("Packages");
        ui.add_space(8.0);
        if let Some(configuration) = self.session.configuration.as_ref() {
            let mut ids: Vec<String> = configuration
                .packages_catalog()
                .keys()
                .chain(configuration.packages().keys())
                .cloned()
                .collect();
            ids.sort_unstable();
            ids.dedup();
            let total = ids.len();
            ui.label(format!("{total} package(s) in packages.xml"));
            if total == 0 {
                ui.label(RichText::new("No packages are defined in packages.xml.").color(MUTED));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Packages are shown read-only. Editing packages.xml is not ported to Rust yet.")
                        .small()
                        .color(MUTED),
                );
            } else {
                let query = search_field(ui, &mut self.ui.panels, PACKAGES_KEY, "Filter packages…");
                let all_rows: Vec<PackageRow> = ids
                    .iter()
                    .map(|id| package_row(configuration, id))
                    .collect();
                let rows: Vec<PackageRow> = all_rows
                    .into_iter()
                    .filter(|row| {
                        let catalog = configuration.package(&row.id);
                        let tape = catalog
                            .and_then(|package| package.tape_specification.as_deref())
                            .unwrap_or("");
                        let tips = row.tips.join(" ");
                        let fields = [
                            row.id.as_str(),
                            row.description.as_str(),
                            tape,
                            row.size.as_str(),
                            tips.as_str(),
                        ];
                        matches_filter(&query, &fields)
                    })
                    .collect();
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    if !query.is_empty() {
                        ui.label(format!(
                            "{} of {total} package(s) match the filter",
                            rows.len()
                        ));
                    }
                    let selected = self
                        .ui
                        .panels
                        .selected(PACKAGES_KEY)
                        .map(str::to_owned)
                        .filter(|id| rows.iter().any(|row| &row.id == id))
                        .or_else(|| rows.first().map(|row| row.id.clone()));
                    let columns = [
                        TableColumn::remainder("ID"),
                        TableColumn::initial("Description", 64.0),
                        TableColumn::initial("Size", 58.0),
                        TableColumn::initial("Tips", 36.0),
                    ];
                    let table_height = table_max_height(ui);
                    let clicked = text_table(
                        ui,
                        "packages_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |row| row.id.clone(),
                        |row| {
                            vec![
                                row.id.clone(),
                                row.description.clone(),
                                row.size.clone(),
                                if row.tips.is_empty() {
                                    "-".to_owned()
                                } else {
                                    row.tips.len().to_string()
                                },
                            ]
                        },
                        table_height,
                    );
                    if let Some(key) = &clicked {
                        self.ui.panels.select(PACKAGES_KEY, key.clone());
                    }
                    let active = clicked.as_deref().or(selected.as_deref());
                    ui.add_space(4.0);
                    ui.label(RichText::new("Package details").strong());
                    detail_area(ui, PACKAGES_KEY, |ui| {
                        let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                        else {
                            ui.label(
                                RichText::new("Select a package to inspect its details.")
                                    .color(MUTED),
                            );
                            return;
                        };
                        let package = configuration.package(&row.id);
                        let catalog_present = package.is_some();
                        let tips = if row.tips.is_empty() {
                            "none".to_owned()
                        } else {
                            row.tips.join(", ")
                        };
                        let used_by = used_by_parts(configuration, &row.id);
                        let mut fields = vec![
                            ("ID", row.id.clone()),
                            (
                                "Description",
                                package
                                    .and_then(|package| package.description.clone())
                                    .filter(|description| !description.is_empty())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            (
                                "Tape specification",
                                package
                                    .and_then(|package| package.tape_specification.clone())
                                    .filter(|tape| !tape.is_empty())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            ("Body size", row.size.clone()),
                            (
                                "Pads",
                                package
                                    .map(|package| package.footprint.pads.len().to_string())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            (
                                "Pick vacuum level",
                                package
                                    .map(|package| package.pick_vacuum_level.to_string())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            (
                                "Place blow-off level",
                                package
                                    .map(|package| package.place_blow_off_level.to_string())
                                    .unwrap_or_else(|| "-".to_owned()),
                            ),
                            ("Compatible nozzle tips", tips),
                            (
                                "Used by",
                                if used_by.is_empty() {
                                    "no parts".to_owned()
                                } else {
                                    format!("{} part(s): {}", used_by.len(), used_by.join(", "))
                                },
                            ),
                        ];
                        if !catalog_present {
                            fields.push((
                                "Catalog status",
                                "missing from packages catalog; only legacy tip data is loaded"
                                    .to_owned(),
                            ));
                        }
                        detail_form(ui, &row.id, &fields);
                        for warning in package_validation_messages(catalog_present, row.tips.len())
                        {
                            validation_warning(ui, &warning);
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Packages are shown read-only. Editing packages.xml is not ported to Rust yet.")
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

fn sorted_tips(mut tips: Vec<String>) -> Vec<String> {
    tips.sort_unstable();
    tips.dedup();
    tips
}

fn package_row(configuration: &Configuration, id: &str) -> PackageRow {
    let package = configuration.package(id);
    let description = package
        .and_then(|package| package.description.clone())
        .unwrap_or_default();
    let size = package
        .map(|package| {
            let width = package.body_width();
            let height = package.body_height();
            let units = width.units().map(LengthUnit::short_name).unwrap_or("?");
            format!("{:.2} × {:.2} {units}", width.value(), height.value())
        })
        .unwrap_or_else(|| "-".to_owned());
    let tips = package
        .map(|package| sorted_tips(package.compatible_nozzle_tip_ids.clone()))
        .or_else(|| {
            configuration
                .packages()
                .get(id)
                .map(|tips| sorted_tips(tips.iter().cloned().collect()))
        })
        .unwrap_or_default();
    PackageRow {
        id: id.to_owned(),
        description,
        size,
        tips,
    }
}

fn used_by_parts(configuration: &Configuration, package_id: &str) -> Vec<String> {
    let mut parts: Vec<String> = configuration
        .parts()
        .iter()
        .filter(|(_, part)| part.package_id == package_id)
        .map(|(id, _)| id.clone())
        .collect();
    parts.sort_unstable();
    parts
}

fn part_validation_messages(
    package_id: &str,
    package_defined: bool,
    height_known: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if package_id.trim().is_empty() {
        warnings.push("No package is assigned.".to_owned());
    } else if !package_defined {
        warnings.push(format!(
            "Package {package_id:?} is not defined in packages.xml."
        ));
    }
    if !height_known {
        warnings.push("Part height is unknown or not positive.".to_owned());
    }
    warnings
}

fn package_validation_messages(catalog_present: bool, tip_count: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    if !catalog_present {
        warnings.push(
            "Only legacy compatible-tip data is loaded; package details are missing from packages.xml."
                .to_owned(),
        );
    }
    if tip_count == 0 {
        warnings.push("No compatible nozzle tips listed.".to_owned());
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_validation_flags_missing_package_and_unknown_height() {
        let warnings = part_validation_messages("MISSING", false, false);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("MISSING"));
        assert!(warnings[1].contains("height"));
        assert_eq!(part_validation_messages("", false, true).len(), 1);
        assert!(part_validation_messages("R0805", true, true).is_empty());
    }

    #[test]
    fn package_validation_flags_missing_catalog_and_empty_tips() {
        let warnings = package_validation_messages(false, 0);
        assert_eq!(warnings.len(), 2);
        assert_eq!(package_validation_messages(true, 1).len(), 0);
        assert_eq!(package_validation_messages(true, 0).len(), 1);
    }
}
