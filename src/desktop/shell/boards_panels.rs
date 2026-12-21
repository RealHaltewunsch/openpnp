//! Boards and Panels display panels.

use openpnp::{
    configuration::{BoardReference, PanelReference},
    model::ErrorHandling,
};

use super::*;
use crate::state::PanelState;

impl Desktop {
    pub(super) fn show_boards_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Boards");
            ui.add_space(8.0);
            let query = search_field(ui, &mut self.ui.panels, "boards", "Filter boards…");
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                return;
            };
            let total = configuration.boards().len();
            ui.label(format!("{total} board reference(s) in boards.xml"));
            if total == 0 {
                ui.label(RichText::new("No boards are listed in boards.xml.").color(MUTED));
            } else {
                let rows: Vec<&BoardReference> = configuration
                    .boards()
                    .iter()
                    .filter(|reference| board_matches(reference, &query))
                    .collect();
                if !query.is_empty() {
                    ui.small(format!("{} of {total} board(s) match", rows.len()));
                }
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    let mut selected = self.ui.panels.selected("boards").map(str::to_owned);
                    if !selected
                        .as_deref()
                        .is_some_and(|key| rows.iter().any(|reference| board_key(reference) == key))
                    {
                        selected = rows.first().map(|reference| board_key(reference));
                    }
                    let columns = [
                        TableColumn::remainder("Board"),
                        TableColumn::initial("Size", 76.0),
                        TableColumn::initial("Plc", 38.0),
                        TableColumn::initial("Fid", 36.0),
                    ];
                    if let Some(clicked) = text_table(
                        ui,
                        "boards_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |reference: &&BoardReference| board_key(reference),
                        |reference: &&BoardReference| board_cells(reference),
                        table_max_height(ui),
                    ) {
                        self.ui.panels.select("boards", clicked.clone());
                        selected = Some(clicked);
                    }
                    let selected_reference = rows.iter().copied().find(|reference| {
                        selected
                            .as_deref()
                            .is_some_and(|key| board_key(reference) == key)
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    let panels = &mut self.ui.panels;
                    detail_area(ui, "boards", |ui| {
                        if let Some(reference) = selected_reference {
                            show_board_details(ui, configuration, panels, reference);
                        } else {
                            ui.label(
                                RichText::new("Select a board reference to see details.")
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Board, placement and fiducial data is shown read-only here. Rust XML edit helpers exist, but edit dialogs and wizards are not connected to this desktop build yet.",
                            )
                            .color(MUTED),
                        );
                    });
                }
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }

    pub(super) fn show_panels_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Panels");
            ui.add_space(8.0);
            let query = search_field(ui, &mut self.ui.panels, "panels", "Filter panels…");
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                return;
            };
            let total = configuration.panels().len();
            ui.label(format!("{total} panel reference(s) in panels.xml"));
            if total == 0 {
                ui.label(RichText::new("No panels are listed in panels.xml.").color(MUTED));
            } else {
                let rows: Vec<&PanelReference> = configuration
                    .panels()
                    .iter()
                    .filter(|reference| panel_matches(reference, &query))
                    .collect();
                if !query.is_empty() {
                    ui.small(format!("{} of {total} panel(s) match", rows.len()));
                }
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    let mut selected = self.ui.panels.selected("panels").map(str::to_owned);
                    if !selected
                        .as_deref()
                        .is_some_and(|key| rows.iter().any(|reference| panel_key(reference) == key))
                    {
                        selected = rows.first().map(|reference| panel_key(reference));
                    }
                    let columns = [
                        TableColumn::remainder("Panel"),
                        TableColumn::initial("Size", 76.0),
                        TableColumn::initial("Plc", 38.0),
                        TableColumn::initial("Fid", 36.0),
                    ];
                    if let Some(clicked) = text_table(
                        ui,
                        "panels_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |reference: &&PanelReference| panel_key(reference),
                        |reference: &&PanelReference| panel_cells(reference),
                        table_max_height(ui),
                    ) {
                        self.ui.panels.select("panels", clicked.clone());
                        selected = Some(clicked);
                    }
                    let selected_reference = rows.iter().copied().find(|reference| {
                        selected
                            .as_deref()
                            .is_some_and(|key| panel_key(reference) == key)
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    let panels = &mut self.ui.panels;
                    detail_area(ui, "panels", |ui| {
                        if let Some(reference) = selected_reference {
                            show_panel_details(ui, configuration, panels, reference);
                        } else {
                            ui.label(
                                RichText::new("Select a panel reference to see details.")
                                    .color(MUTED),
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Panel, child location and placement data is shown read-only here. Rust XML edit helpers exist, but edit dialogs and wizards are not connected to this desktop build yet.",
                            )
                            .color(MUTED),
                        );
                    });
                }
            }
            show_warnings(ui, configuration);
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }
}

fn board_key(reference: &BoardReference) -> String {
    reference.reference.clone()
}

fn panel_key(reference: &PanelReference) -> String {
    reference.reference.clone()
}

fn reference_title(name: Option<&str>, reference: &str) -> String {
    let file_name = reference.rsplit(['/', '\\']).next().unwrap_or(reference);
    match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) if name != file_name => format!("{name} ({file_name})"),
        Some(name) => name.to_owned(),
        None => file_name.to_owned(),
    }
}

fn placement_counts(placements: &[Placement]) -> (usize, usize) {
    let fiducials = placements
        .iter()
        .filter(|placement| placement.is_fiducial())
        .count();
    (placements.len().saturating_sub(fiducials), fiducials)
}

fn board_cells(reference: &BoardReference) -> Vec<String> {
    let (placements, fiducials) = placement_counts(&reference.board.placements);
    vec![
        reference_title(reference.name.as_deref(), &reference.reference),
        format_dimensions(reference.board.dimensions),
        placements.to_string(),
        fiducials.to_string(),
    ]
}

fn panel_cells(reference: &PanelReference) -> Vec<String> {
    let (placements, fiducials) = placement_counts(&reference.panel.placements);
    vec![
        reference_title(reference.name.as_deref(), &reference.reference),
        format_dimensions(reference.panel.dimensions),
        placements.to_string(),
        fiducials.to_string(),
    ]
}

fn board_matches(reference: &BoardReference, query: &str) -> bool {
    let title = reference_title(reference.name.as_deref(), &reference.reference);
    let path = reference.path.display().to_string();
    matches_filter(
        query,
        &[
            &title,
            reference.reference.as_str(),
            path.as_str(),
            reference.name.as_deref().unwrap_or(""),
            reference.class_name.as_deref().unwrap_or(""),
            reference.board.name.as_deref().unwrap_or(""),
        ],
    )
}

fn panel_matches(reference: &PanelReference, query: &str) -> bool {
    let title = reference_title(reference.name.as_deref(), &reference.reference);
    let path = reference.path.display().to_string();
    matches_filter(
        query,
        &[
            &title,
            reference.reference.as_str(),
            path.as_str(),
            reference.name.as_deref().unwrap_or(""),
            reference.class_name.as_deref().unwrap_or(""),
            reference.panel.name.as_deref().unwrap_or(""),
        ],
    )
}

fn show_board_details(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    reference: &BoardReference,
) {
    let board = &reference.board;
    let (placements, fiducials) = placement_counts(&board.placements);
    ui.label(
        RichText::new(format!(
            "Board: {}",
            reference_title(reference.name.as_deref(), &reference.reference)
        ))
        .strong(),
    );
    let fields = vec![
        (
            "Catalog name",
            reference.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Board name",
            board.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Reference", reference.reference.clone()),
        ("Path", reference.path.display().to_string()),
        (
            "Catalog class",
            reference
                .class_name
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Board class",
            board.class_name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Version",
            board
                .version
                .map(|version| version.to_string())
                .unwrap_or_else(|| "-".to_owned()),
        ),
        ("Dimensions", format_dimensions(board.dimensions)),
        ("Placements", placements.to_string()),
        ("Fiducials", fiducials.to_string()),
        (
            "Solder paste pads",
            board.solder_paste_pads.len().to_string(),
        ),
    ];
    detail_form(ui, ("board_details", &reference.reference), &fields);

    ui.add_space(8.0);
    show_placements_section(
        ui,
        configuration,
        panels,
        "board_placements",
        &board.placements,
    );
}

fn show_panel_details(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    reference: &PanelReference,
) {
    let panel = &reference.panel;
    let (placements, fiducials) = placement_counts(&panel.placements);
    ui.label(
        RichText::new(format!(
            "Panel: {}",
            reference_title(reference.name.as_deref(), &reference.reference)
        ))
        .strong(),
    );
    let pseudo_ids = if panel.pseudo_placement_ids.is_empty() {
        "-".to_owned()
    } else {
        panel.pseudo_placement_ids.join(", ")
    };
    let mut fields = vec![
        (
            "Catalog name",
            reference.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Panel name",
            panel.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Reference", reference.reference.clone()),
        ("Path", reference.path.display().to_string()),
        (
            "Catalog class",
            reference
                .class_name
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Panel class",
            panel.class_name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Version",
            panel
                .version
                .map(|version| version.to_string())
                .unwrap_or_else(|| "-".to_owned()),
        ),
        ("Dimensions", format_dimensions(panel.dimensions)),
        ("Placements", placements.to_string()),
        ("Fiducials", fiducials.to_string()),
        ("Child locations", panel.children.len().to_string()),
        ("Pseudo-placement IDs", pseudo_ids),
    ];
    if let Some(legacy) = legacy_panel_summary(panel) {
        fields.push(("Legacy data", legacy));
    }
    detail_form(ui, ("panel_details", &reference.reference), &fields);

    ui.add_space(8.0);
    show_panel_children_section(ui, panels, panel);

    ui.add_space(8.0);
    show_catalog_references(ui, configuration, panel);

    ui.add_space(8.0);
    show_placements_section(
        ui,
        configuration,
        panels,
        "panel_placements",
        &panel.placements,
    );
}

fn show_panel_children_section(ui: &mut egui::Ui, panels: &mut PanelState, panel: &Panel) {
    ui.label(RichText::new("Child locations").strong());
    if panel.children.is_empty() {
        ui.label(RichText::new("No child board or panel locations.").color(MUTED));
        return;
    }
    let query = search_field(ui, panels, "panel_children", "Filter child locations…");
    let rows: Vec<_> = panel
        .children
        .iter()
        .filter(|child| child_matches(child, &query))
        .collect();
    if !query.is_empty() {
        ui.small(format!(
            "{} of {} child location(s) match",
            rows.len(),
            panel.children.len()
        ));
    }
    if rows.is_empty() {
        no_matches_note(ui);
        return;
    }
    let mut selected = panels.selected("panel_children").map(str::to_owned);
    if !selected
        .as_deref()
        .is_some_and(|key| rows.iter().any(|child| child_key(child) == key))
    {
        selected = rows.first().map(|child| child_key(child));
    }
    let columns = [
        TableColumn::remainder("ID"),
        TableColumn::initial("Kind", 46.0),
        TableColumn::initial("File", 68.0),
        TableColumn::initial("On", 36.0),
    ];
    if let Some(clicked) = text_table(
        ui,
        "panel_children",
        &columns,
        &rows,
        selected.as_deref(),
        |child: &&openpnp::model::HolderLocation| child_key(child),
        |child: &&openpnp::model::HolderLocation| {
            vec![
                child.id.clone(),
                holder_kind_label(child.kind).to_owned(),
                child.file_name.clone(),
                if child.locally_enabled { "yes" } else { "no" }.to_owned(),
            ]
        },
        table_max_height(ui).min(170.0),
    ) {
        panels.select("panel_children", clicked.clone());
        selected = Some(clicked);
    }
    if let Some(child) = rows.iter().copied().find(|child| {
        selected
            .as_deref()
            .is_some_and(|key| child_key(child) == key)
    }) {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Child location: {}", child.id)).strong());
        let fields = vec![
            ("ID", child.id.clone()),
            ("Kind", holder_kind_label(child.kind).to_owned()),
            ("File", child.file_name.clone()),
            (
                "Panel ID",
                child.panel_id.clone().unwrap_or_else(|| "-".to_owned()),
            ),
            ("Side", side_label(child.side).to_owned()),
            (
                "Enabled",
                if child.locally_enabled { "yes" } else { "no" }.to_owned(),
            ),
            (
                "Check fiducials",
                if child.check_fiducials { "yes" } else { "no" }.to_owned(),
            ),
            ("Location", format_model_location(child.location)),
            ("Saved location", format_saved_location(child.location)),
        ];
        detail_form(ui, ("panel_child", &child.id), &fields);
    }
}

fn show_catalog_references(ui: &mut egui::Ui, configuration: &Configuration, panel: &Panel) {
    let mut child_references = Vec::new();
    for child in &panel.children {
        if let Some(board) = configuration.board(&child.file_name) {
            child_references.push((child.id.clone(), format!("Board: {}", board.reference)));
        }
    }
    if child_references.is_empty() {
        return;
    }
    ui.label(RichText::new("Catalog references").strong());
    for (child_id, text) in child_references {
        let line = format!("{child_id}: {text}");
        ui.add(egui::Label::new(wrap_value(&line)).wrap_mode(egui::TextWrapMode::Wrap))
            .on_hover_text(line);
    }
}

fn show_placements_section(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    panels: &mut PanelState,
    key: &'static str,
    placements: &[Placement],
) {
    ui.label(RichText::new("Placements and fiducials").strong());
    if placements.is_empty() {
        ui.label(RichText::new("No placements or fiducials.").color(MUTED));
        return;
    }
    let query = search_field(ui, panels, key, "Filter placements…");
    let rows: Vec<&Placement> = placements
        .iter()
        .filter(|placement| placement_matches(placement, &query))
        .collect();
    if !query.is_empty() {
        ui.small(format!(
            "{} of {} placement(s)/fiducial(s) match",
            rows.len(),
            placements.len()
        ));
    }
    if rows.is_empty() {
        no_matches_note(ui);
        return;
    }
    let mut selected = panels.selected(key).map(str::to_owned);
    if !selected.as_deref().is_some_and(|selected| {
        rows.iter()
            .any(|placement| placement_key(placement) == selected)
    }) {
        selected = rows.first().map(|placement| placement_key(placement));
    }
    let columns = [
        TableColumn::remainder("ID"),
        TableColumn::initial("Part", 56.0),
        TableColumn::initial("Side", 42.0),
        TableColumn::initial("Type", 54.0),
    ];
    if let Some(clicked) = text_table(
        ui,
        key,
        &columns,
        &rows,
        selected.as_deref(),
        |placement: &&Placement| placement_key(placement),
        |placement: &&Placement| placement_cells(placement),
        table_max_height(ui).min(170.0),
    ) {
        panels.select(key, clicked.clone());
        selected = Some(clicked);
    }
    if let Some(placement) = rows.iter().copied().find(|placement| {
        selected
            .as_deref()
            .is_some_and(|selected| placement_key(placement) == selected)
    }) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Placement: {} ({})",
                placement.id,
                side_label(placement.side)
            ))
            .strong(),
        );
        let fields = placement_fields(placement);
        detail_form(ui, (key, placement_key(placement)), &fields);
        for warning in placement_warnings(configuration, placement) {
            validation_warning(ui, &warning);
        }
    }
}

fn placement_key(placement: &Placement) -> String {
    format!("{}|{}", placement.id, side_label(placement.side))
}

fn child_key(child: &openpnp::model::HolderLocation) -> String {
    child.id.clone()
}

fn placement_type_label(placement: &Placement) -> &'static str {
    if placement.is_fiducial() {
        "Fiducial"
    } else {
        "Placement"
    }
}

fn error_handling_label(handling: ErrorHandling) -> &'static str {
    match handling {
        ErrorHandling::Default => "Default",
        ErrorHandling::Alert => "Alert",
        ErrorHandling::Defer => "Defer",
    }
}

fn format_saved_location(location: Location) -> String {
    format!(
        "x {:.3} y {:.3} z {:.3} rotation {:.2} ({})",
        location.x(),
        location.y(),
        location.z(),
        location.rotation(),
        location.units().map(LengthUnit::short_name).unwrap_or("?")
    )
}

fn placement_cells(placement: &Placement) -> Vec<String> {
    vec![
        placement.id.clone(),
        or_dash(placement.part_id.as_deref()).to_owned(),
        side_label(placement.side).to_owned(),
        placement_type_label(placement).to_owned(),
    ]
}

fn placement_fields(placement: &Placement) -> Vec<(&'static str, String)> {
    vec![
        ("ID", placement.id.clone()),
        (
            "Part",
            placement.part_id.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Side", side_label(placement.side).to_owned()),
        ("Type", placement_type_label(placement).to_owned()),
        (
            "Enabled",
            if placement.enabled { "yes" } else { "no" }.to_owned(),
        ),
        ("Location", format_model_location(placement.location)),
        ("Saved location", format_saved_location(placement.location)),
        (
            "Comments",
            placement.comments.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        ("Rank", placement.rank.to_string()),
        (
            "Error handling",
            error_handling_label(placement.error_handling).to_owned(),
        ),
    ]
}

fn placement_matches(placement: &Placement, query: &str) -> bool {
    let location = format_model_location(placement.location);
    matches_filter(
        query,
        &[
            placement.id.as_str(),
            placement.part_id.as_deref().unwrap_or(""),
            placement_type_label(placement),
            side_label(placement.side),
            placement.comments.as_deref().unwrap_or(""),
            error_handling_label(placement.error_handling),
            location.as_str(),
        ],
    )
}

fn child_matches(child: &openpnp::model::HolderLocation, query: &str) -> bool {
    let location = format_model_location(child.location);
    matches_filter(
        query,
        &[
            child.id.as_str(),
            holder_kind_label(child.kind),
            child.file_name.as_str(),
            side_label(child.side),
            child.panel_id.as_deref().unwrap_or(""),
            location.as_str(),
        ],
    )
}

fn placement_warnings(configuration: &Configuration, placement: &Placement) -> Vec<String> {
    let mut warnings = Vec::new();
    let part_id = placement
        .part_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    match part_id {
        Some(part_id) if configuration.part(part_id).is_none() => {
            warnings.push(format!("Part {part_id:?} is not defined in parts.xml."));
        }
        None if placement.enabled && !placement.is_fiducial() => {
            warnings.push("Enabled placement has no part assigned.".to_owned());
        }
        _ => {}
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    use openpnp::model::{Board, Panel, PlacementType};

    fn board_reference(xml: &str) -> BoardReference {
        let board = Board::from_xml(xml).unwrap();
        BoardReference {
            reference: "boards/demo.board.xml".to_owned(),
            path: Path::new("boards/demo.board.xml").to_path_buf(),
            name: Some("Demo".to_owned()),
            class_name: None,
            board,
        }
    }

    #[test]
    fn filters_board_references_by_title_reference_and_class() {
        let reference = board_reference(
            r#"<openpnp-board name="Demo"><placements>
                <placement id="R1" side="Top" part-id="P1"/>
            </placements></openpnp-board>"#,
        );
        assert!(board_matches(&reference, "demo"));
        assert!(board_matches(&reference, "boards/demo"));
        assert!(!board_matches(&reference, "missing"));
        assert_eq!(
            board_cells(&reference),
            vec![
                "Demo (demo.board.xml)".to_owned(),
                format_dimensions(reference.board.dimensions),
                "1".to_owned(),
                "0".to_owned(),
            ]
        );
    }

    #[test]
    fn placement_keys_include_side_and_warnings_flag_missing_parts() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let configuration = Configuration::load(fixtures).unwrap();
        let placement = Placement {
            id: "R1".to_owned(),
            part_id: Some("missing-part".to_owned()),
            placement_type: PlacementType::Placement,
            comments: None,
            error_handling: ErrorHandling::Default,
            enabled: true,
            rank: 0,
            side: Side::Top,
            location: Location::origin(),
        };
        assert_eq!(placement_key(&placement), "R1|Top");
        assert!(placement_matches(&placement, "missing-part"));
        let warnings = placement_warnings(&configuration, &placement);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("missing-part"));

        let fiducial = Placement {
            id: "F1".to_owned(),
            part_id: None,
            placement_type: PlacementType::Fiducial,
            ..placement
        };
        assert!(placement_warnings(&configuration, &fiducial).is_empty());
    }

    #[test]
    fn formats_panel_details_and_filters_children() {
        let panel = Panel::from_xml(
            r#"<openpnp-panel name="Array">
                <children>
                    <board-location id="B1" file-name="demo.board.xml" side="Top"/>
                </children>
            </openpnp-panel>"#,
        )
        .unwrap();
        assert_eq!(panel.children.len(), 1);
        let child = &panel.children[0];
        assert!(child_matches(child, "b1"));
        assert!(child_matches(child, "demo.board"));
        assert!(!child_matches(child, "missing"));
        assert_eq!(child_key(child), "B1");
    }
}
