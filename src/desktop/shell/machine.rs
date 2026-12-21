//! Machine Setup panel and read-only machine structure display.

use super::*;
use crate::state::PanelState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MachineSection {
    All,
    Drivers,
    Axes,
    Heads,
    Cameras,
    Actuators,
    Feeders,
    NozzleTips,
    RefNozzles,
    RefCameras,
    RefHeads,
    RefActuators,
    RefDrivers,
    RefAxes,
}

const SECTIONS: [MachineSection; 14] = [
    MachineSection::All,
    MachineSection::Drivers,
    MachineSection::Axes,
    MachineSection::Heads,
    MachineSection::Cameras,
    MachineSection::Actuators,
    MachineSection::Feeders,
    MachineSection::NozzleTips,
    MachineSection::RefNozzles,
    MachineSection::RefCameras,
    MachineSection::RefHeads,
    MachineSection::RefActuators,
    MachineSection::RefDrivers,
    MachineSection::RefAxes,
];

impl MachineSection {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Drivers => "Drivers",
            Self::Axes => "Axes",
            Self::Heads => "Heads",
            Self::Cameras => "Cameras",
            Self::Actuators => "Actuators",
            Self::Feeders => "Feeders",
            Self::NozzleTips => "Nozzle tips",
            Self::RefNozzles => "Ref. nozzles",
            Self::RefCameras => "Ref. cameras",
            Self::RefHeads => "Ref. heads",
            Self::RefActuators => "Ref. actuators",
            Self::RefDrivers => "Ref. drivers",
            Self::RefAxes => "Ref. axes",
        }
    }
}

struct ComponentRow {
    key: String,
    cells: Vec<String>,
    search: String,
    fields: Vec<(&'static str, String)>,
    warnings: Vec<String>,
}

impl ComponentRow {
    fn new(
        key: impl Into<String>,
        cells: Vec<String>,
        fields: Vec<(&'static str, String)>,
    ) -> Self {
        let key = key.into();
        let mut search = key.clone();
        for cell in &cells {
            search.push(' ');
            search.push_str(cell);
        }
        for (label, value) in &fields {
            search.push(' ');
            search.push_str(label);
            search.push(' ');
            search.push_str(value);
        }
        Self {
            key,
            cells,
            fields,
            search,
            warnings: Vec::new(),
        }
    }

    fn with_search(mut self, extra: &str) -> Self {
        self.search.push(' ');
        self.search.push_str(extra);
        self
    }

    fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
        self
    }
}

impl Desktop {
    pub(super) fn show_machine_setup_panel(
        &mut self,
        ui: &mut egui::Ui,
        commands: &mut CommandQueue,
    ) {
        let mut select_config = false;
        let mut open_setup = false;
        ui.heading("Machine Setup");
        ui.add_space(8.0);

        let config_directory = self.config_directory.clone();
        let configuration = self.session.configuration.as_ref();
        let panels = &mut self.ui.panels;
        egui::ScrollArea::vertical()
            .id_salt("machine_setup_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                #[cfg(feature = "controller")]
                {
                    if let Some(directory) = &config_directory {
                        ui.add(
                            egui::Label::new(wrap_value(&format!(
                                "Configuration: {}",
                                directory.display()
                            )))
                            .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                        if ui.button("Open setup tab").clicked() {
                            open_setup = true;
                        }
                        ui.small(
                            "Safe-Z jog, visual homing, fiducial measurement and passive tip change are available in the Setup tab.",
                        );
                    } else {
                        ui.label("No configuration folder selected.");
                        if ui.button("Select configuration folder…").clicked() {
                            select_config = true;
                        }
                    }
                }
                #[cfg(not(feature = "controller"))]
                {
                    if let Some(directory) = &config_directory {
                        ui.add(
                            egui::Label::new(wrap_value(&format!(
                                "Configuration: {}",
                                directory.display()
                            )))
                            .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    }
                    ui.label(
                        "Machine setup actions are not available in this build because the controller feature is disabled.",
                    );
                }
                ui.add_space(10.0);
                let Some(configuration) = configuration else {
                    show_no_configuration(ui, config_directory.as_deref(), &mut select_config);
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "Component wizards and editing are not ported to Rust yet. This view is read-only.",
                        )
                        .color(MUTED),
                    );
                    return;
                };
                let machine = ConfigMachine::from_configuration(configuration);
                ui.label(RichText::new("Machine summary").strong());
                detail_form(
                    ui,
                    "machine_summary",
                    &[
                        ("Name", machine.configured_name().to_owned()),
                        ("ID", machine.configured_id().to_owned()),
                        (
                            "Class",
                            or_dash(machine.configured_class_name()).to_owned(),
                        ),
                    ],
                );
                ui.add_space(6.0);
                let query = search_field(ui, panels, "machine", "Filter machine components…");
                if panels.machine_section >= SECTIONS.len() {
                    panels.machine_section = 0;
                }
                ui.horizontal_wrapped(|ui| {
                    for (index, section) in SECTIONS.iter().enumerate() {
                        if ui
                            .selectable_label(panels.machine_section == index, section.label())
                            .clicked()
                        {
                            panels.machine_section = index;
                        }
                    }
                });
                let section = SECTIONS[panels.machine_section];
                ui.add_space(4.0);
                show_configured_machine(ui, &machine, configuration, &query, section, panels);
                show_warnings(ui, configuration);
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Component wizards and editing are not ported to Rust yet. This view is read-only.",
                    )
                    .color(MUTED),
                );
            });

        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        if open_setup {
            commands.push(AppCommand::OpenMachineSetup);
        }
    }
}

fn show_configured_machine(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
    query: &str,
    section: MachineSection,
    panels: &mut PanelState,
) {
    let all = section == MachineSection::All;
    let table_height = if all {
        132.0
    } else {
        (ui.available_height() * 0.45).clamp(120.0, 320.0)
    };
    if all || section == MachineSection::Drivers {
        show_drivers(ui, machine, query, panels, table_height);
    }
    if all || section == MachineSection::Axes {
        show_axes(ui, machine, query, panels, table_height);
    }
    if all || section == MachineSection::Heads {
        show_heads(ui, machine, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::Cameras {
        show_machine_cameras(ui, machine, query, panels, table_height);
    }
    if all || section == MachineSection::Actuators {
        show_machine_actuators(ui, machine, query, panels, table_height);
    }
    if all || section == MachineSection::Feeders {
        show_feeders(ui, machine, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::NozzleTips {
        show_nozzle_tips(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefNozzles {
        show_reference_nozzles(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefCameras {
        show_reference_cameras(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefHeads {
        show_reference_heads(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefActuators {
        show_reference_actuators(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefDrivers {
        show_reference_drivers(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::RefAxes {
        show_reference_axes(ui, configuration, query, panels, table_height);
    }
}

fn count_label(matched: usize, total: usize, noun: &str) -> String {
    if matched == total {
        format!("{total} {noun}(s)")
    } else {
        format!("{matched} of {total} {noun}(s)")
    }
}

fn missing_reference(label: &str, id: &str, exists: bool) -> Option<String> {
    (!exists).then(|| format!("{label} {id:?} is not configured"))
}

#[allow(clippy::too_many_arguments)]
fn show_component_section(
    ui: &mut egui::Ui,
    title: &str,
    empty_message: &str,
    noun: &str,
    columns: &[TableColumn],
    rows: Vec<ComponentRow>,
    query: &str,
    table_id: &'static str,
    selection_key: &'static str,
    panels: &mut PanelState,
    table_height: f32,
    extra: impl FnOnce(&mut egui::Ui, &ComponentRow, &mut PanelState),
) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong());
    let total = rows.len();
    if total == 0 {
        ui.label(RichText::new(empty_message).color(MUTED));
        return;
    }
    let filtered: Vec<&ComponentRow> = rows
        .iter()
        .filter(|row| matches_filter(query, &[row.search.as_str()]))
        .collect();
    ui.small(count_label(filtered.len(), total, noun));
    if filtered.is_empty() {
        no_matches_note(ui);
        return;
    }
    let selected_key = panels.selected(selection_key).map(str::to_owned);
    let mut effective = selected_key
        .filter(|key| filtered.iter().any(|row| row.key.as_str() == key.as_str()))
        .or_else(|| filtered.first().map(|row| row.key.clone()));
    if let Some(clicked) = text_table(
        ui,
        table_id,
        columns,
        &filtered,
        effective.as_deref(),
        |row| row.key.clone(),
        |row| row.cells.clone(),
        table_height,
    ) {
        panels.select(selection_key, clicked.clone());
        effective = Some(clicked);
    }
    if let Some(selected) = effective
        .as_deref()
        .and_then(|key| filtered.iter().copied().find(|row| row.key.as_str() == key))
    {
        detail_form(ui, (selection_key, selected.key.as_str()), &selected.fields);
        for warning in &selected.warnings {
            validation_warning(ui, warning);
        }
        extra(ui, selected, panels);
    }
}

fn show_drivers(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 64.0),
        TableColumn::remainder("Name / class"),
    ];
    let rows: Vec<ComponentRow> = machine
        .configured_drivers()
        .iter()
        .map(|driver| {
            let used_by: Vec<&str> = machine
                .configured_axes()
                .iter()
                .filter(|axis| axis.driver_id() == Some(driver.configured_id()))
                .map(|axis| axis.configured_id())
                .collect();
            ComponentRow::new(
                driver.configured_id(),
                vec![
                    driver.configured_id().to_owned(),
                    format!(
                        "{} — {}",
                        driver.configured_name(),
                        or_dash(driver.configured_class_name())
                    ),
                ],
                vec![
                    ("ID", driver.configured_id().to_owned()),
                    ("Name", driver.configured_name().to_owned()),
                    ("Class", or_dash(driver.configured_class_name()).to_owned()),
                    (
                        "Communications",
                        or_dash(driver.communications()).to_owned(),
                    ),
                    (
                        "Axes using driver",
                        if used_by.is_empty() {
                            "-".to_owned()
                        } else {
                            used_by.join(", ")
                        },
                    ),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Drivers",
        "No drivers are configured.",
        "driver",
        &columns,
        rows,
        query,
        "structure_drivers",
        "machine_driver",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_axes(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 56.0),
        TableColumn::initial("Type", 40.0),
        TableColumn::remainder("Name / driver"),
    ];
    let rows: Vec<ComponentRow> = machine
        .configured_axes()
        .iter()
        .map(|axis| {
            let mut warnings = Vec::new();
            if let Some(driver) = axis.driver_id() {
                let exists = machine
                    .configured_drivers()
                    .iter()
                    .any(|configured| configured.configured_id() == driver);
                warnings.extend(missing_reference("driver", driver, exists));
            }
            if let Some(input) = axis.configured_input_axis_id() {
                let exists = machine
                    .configured_axes()
                    .iter()
                    .any(|configured| configured.configured_id() == input);
                warnings.extend(missing_reference("input axis", input, exists));
            }
            ComponentRow::new(
                axis.configured_id(),
                vec![
                    axis.configured_id().to_owned(),
                    axis_type_label(axis.configured_axis_type()).to_owned(),
                    format!("{} — {}", axis.configured_name(), or_dash(axis.driver_id())),
                ],
                vec![
                    ("ID", axis.configured_id().to_owned()),
                    ("Name", axis.configured_name().to_owned()),
                    (
                        "Type",
                        axis_type_label(axis.configured_axis_type()).to_owned(),
                    ),
                    ("Letter", or_dash(axis.configured_letter()).to_owned()),
                    ("Driver", or_dash(axis.driver_id()).to_owned()),
                    (
                        "Input axis",
                        or_dash(axis.configured_input_axis_id()).to_owned(),
                    ),
                    ("Class", or_dash(axis.configured_class_name()).to_owned()),
                    (
                        "Coordinate",
                        format!("{:.3} mm", axis.configured_coordinate()),
                    ),
                ],
            )
            .with_warnings(warnings)
        })
        .collect();
    show_component_section(
        ui,
        "Axes",
        "No axes are configured.",
        "axis",
        &columns,
        rows,
        query,
        "structure_axes",
        "machine_axis",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_heads(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 60.0),
        TableColumn::remainder("Name / class"),
    ];
    let rows: Vec<ComponentRow> = machine
        .configured_heads()
        .iter()
        .map(|head| {
            let mut nested = Vec::new();
            for nozzle in head.configured_nozzles() {
                nested.push(nozzle.configured_id().to_owned());
                nested.push(nozzle.configured_name().to_owned());
                nested.push(or_dash(nozzle.configured_class_name()).to_owned());
                nested.push(or_dash(nozzle.configured_loaded_tip()).to_owned());
                nested.extend(nozzle.compatible_tip_ids().iter().cloned());
            }
            for camera in head.configured_cameras() {
                nested.push(camera.configured_id().to_owned());
                nested.push(camera.configured_name().to_owned());
                nested.push(looking_label(camera.configured_looking()).to_owned());
                nested.push(or_dash(camera.configured_class_name()).to_owned());
            }
            for actuator in head.configured_actuators() {
                nested.push(actuator.configured_id().to_owned());
                nested.push(actuator.configured_name().to_owned());
                nested.push(or_dash(actuator.configured_class_name()).to_owned());
            }
            let head_key = head.configured_id().to_owned();
            ComponentRow::new(
                head_key.clone(),
                vec![
                    head_key.clone(),
                    format!(
                        "{} — {}",
                        head.configured_name(),
                        or_dash(head.configured_class_name())
                    ),
                ],
                vec![
                    ("ID", head_key),
                    ("Name", head.configured_name().to_owned()),
                    ("Class", or_dash(head.configured_class_name()).to_owned()),
                    ("Machine", head.configured_machine_id().to_owned()),
                    ("Nozzles", head.configured_nozzles().len().to_string()),
                    ("Cameras", head.configured_cameras().len().to_string()),
                    ("Actuators", head.configured_actuators().len().to_string()),
                ],
            )
            .with_search(&nested.join(" "))
        })
        .collect();
    show_component_section(
        ui,
        "Heads",
        "No heads are configured.",
        "head",
        &columns,
        rows,
        query,
        "structure_heads",
        "machine_head",
        panels,
        table_height,
        |ui, row, panels| {
            show_head_children(ui, machine, configuration, &row.key, query, panels);
        },
    );
}

fn show_head_children(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
    head_key: &str,
    query: &str,
    panels: &mut PanelState,
) {
    let Some(head) = machine
        .configured_heads()
        .iter()
        .find(|head| head.configured_id() == head_key)
    else {
        return;
    };
    let nozzle_columns = [
        TableColumn::initial("ID", 56.0),
        TableColumn::initial("Tip", 52.0),
        TableColumn::remainder("Name / changer"),
    ];
    let nozzle_rows: Vec<ComponentRow> = head
        .configured_nozzles()
        .iter()
        .map(|nozzle| {
            let mut warnings = Vec::new();
            if let Some(tip) = nozzle.configured_loaded_tip() {
                warnings.extend(missing_reference(
                    "nozzle tip",
                    tip,
                    configuration.nozzle_tip(tip).is_some(),
                ));
            }
            for tip in nozzle.compatible_tip_ids() {
                warnings.extend(missing_reference(
                    "compatible nozzle tip",
                    tip,
                    configuration.nozzle_tip(tip).is_some(),
                ));
            }
            let compatible = if nozzle.compatible_tip_ids().is_empty() {
                "-".to_owned()
            } else {
                nozzle.compatible_tip_ids().join(", ")
            };
            ComponentRow::new(
                format!("{}:{}", head.configured_id(), nozzle.configured_id()),
                vec![
                    nozzle.configured_id().to_owned(),
                    or_dash(nozzle.configured_loaded_tip()).to_owned(),
                    format!(
                        "{} ({})",
                        nozzle.configured_name(),
                        yes_no(nozzle.changer_enabled())
                    ),
                ],
                vec![
                    ("ID", nozzle.configured_id().to_owned()),
                    ("Name", nozzle.configured_name().to_owned()),
                    ("Class", or_dash(nozzle.configured_class_name()).to_owned()),
                    (
                        "Loaded tip",
                        or_dash(nozzle.configured_loaded_tip()).to_owned(),
                    ),
                    ("Changer", yes_no(nozzle.changer_enabled()).to_owned()),
                    ("Compatible tips", compatible),
                    ("Part", or_dash(nozzle.configured_part_id()).to_owned()),
                ],
            )
            .with_warnings(warnings)
        })
        .collect();
    show_component_section(
        ui,
        "Nozzles",
        "No nozzles are configured on this head.",
        "nozzle",
        &nozzle_columns,
        nozzle_rows,
        query,
        "head_nozzles",
        "machine_head_nozzle",
        panels,
        110.0,
        |_, _, _| {},
    );

    let camera_columns = [
        TableColumn::initial("ID", 60.0),
        TableColumn::remainder("Name / looking"),
    ];
    let camera_rows: Vec<ComponentRow> = head
        .configured_cameras()
        .iter()
        .map(|camera| {
            ComponentRow::new(
                format!("{}:{}", head.configured_id(), camera.configured_id()),
                vec![
                    camera.configured_id().to_owned(),
                    format!(
                        "{} — {}",
                        camera.configured_name(),
                        looking_label(camera.configured_looking())
                    ),
                ],
                vec![
                    ("ID", camera.configured_id().to_owned()),
                    ("Name", camera.configured_name().to_owned()),
                    (
                        "Looking",
                        looking_label(camera.configured_looking()).to_owned(),
                    ),
                    ("Width", camera.configured_width().to_string()),
                    ("Height", camera.configured_height().to_string()),
                    ("Class", or_dash(camera.configured_class_name()).to_owned()),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Cameras on selected head",
        "No cameras are configured on this head.",
        "camera",
        &camera_columns,
        camera_rows,
        query,
        "head_cameras",
        "machine_head_camera",
        panels,
        110.0,
        |_, _, _| {},
    );

    let actuator_columns = [
        TableColumn::initial("ID", 60.0),
        TableColumn::remainder("Name / driver"),
    ];
    let actuator_rows: Vec<ComponentRow> = head
        .configured_actuators()
        .iter()
        .map(|actuator| {
            let mut warnings = Vec::new();
            if let Some(driver) = actuator.configured_driver_id() {
                let exists = machine
                    .configured_drivers()
                    .iter()
                    .any(|configured| configured.configured_id() == driver);
                warnings.extend(missing_reference("driver", driver, exists));
            }
            ComponentRow::new(
                format!("{}:{}", head.configured_id(), actuator.configured_id()),
                vec![
                    actuator.configured_id().to_owned(),
                    format!(
                        "{} — {}",
                        actuator.configured_name(),
                        or_dash(actuator.configured_driver_id())
                    ),
                ],
                vec![
                    ("ID", actuator.configured_id().to_owned()),
                    ("Name", actuator.configured_name().to_owned()),
                    (
                        "Driver",
                        or_dash(actuator.configured_driver_id()).to_owned(),
                    ),
                    (
                        "Class",
                        or_dash(actuator.configured_class_name()).to_owned(),
                    ),
                ],
            )
            .with_warnings(warnings)
        })
        .collect();
    show_component_section(
        ui,
        "Actuators on selected head",
        "No actuators are configured on this head.",
        "actuator",
        &actuator_columns,
        actuator_rows,
        query,
        "head_actuators",
        "machine_head_actuator",
        panels,
        110.0,
        |_, _, _| {},
    );
}

fn show_machine_cameras(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 56.0),
        TableColumn::initial("Look", 42.0),
        TableColumn::remainder("Name"),
    ];
    let rows: Vec<ComponentRow> = machine
        .configured_cameras()
        .iter()
        .map(|camera| {
            ComponentRow::new(
                camera.configured_id(),
                vec![
                    camera.configured_id().to_owned(),
                    looking_label(camera.configured_looking()).to_owned(),
                    camera.configured_name().to_owned(),
                ],
                vec![
                    ("ID", camera.configured_id().to_owned()),
                    ("Name", camera.configured_name().to_owned()),
                    (
                        "Looking",
                        looking_label(camera.configured_looking()).to_owned(),
                    ),
                    ("Width", camera.configured_width().to_string()),
                    ("Height", camera.configured_height().to_string()),
                    ("Class", or_dash(camera.configured_class_name()).to_owned()),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Cameras",
        "No cameras are configured.",
        "camera",
        &columns,
        rows,
        query,
        "structure_cameras",
        "machine_camera",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_machine_actuators(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 60.0),
        TableColumn::remainder("Name / driver"),
    ];
    let rows: Vec<ComponentRow> = machine
        .configured_actuators()
        .iter()
        .map(|actuator| {
            let mut warnings = Vec::new();
            if let Some(driver) = actuator.configured_driver_id() {
                let exists = machine
                    .configured_drivers()
                    .iter()
                    .any(|configured| configured.configured_id() == driver);
                warnings.extend(missing_reference("driver", driver, exists));
            }
            ComponentRow::new(
                actuator.configured_id(),
                vec![
                    actuator.configured_id().to_owned(),
                    format!(
                        "{} — {}",
                        actuator.configured_name(),
                        or_dash(actuator.configured_driver_id())
                    ),
                ],
                vec![
                    ("ID", actuator.configured_id().to_owned()),
                    ("Name", actuator.configured_name().to_owned()),
                    (
                        "Driver",
                        or_dash(actuator.configured_driver_id()).to_owned(),
                    ),
                    (
                        "Class",
                        or_dash(actuator.configured_class_name()).to_owned(),
                    ),
                ],
            )
            .with_warnings(warnings)
        })
        .collect();
    show_component_section(
        ui,
        "Actuators",
        "No actuators are configured.",
        "actuator",
        &columns,
        rows,
        query,
        "structure_actuators",
        "machine_actuator",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_feeders(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 58.0),
        TableColumn::initial("Part", 60.0),
        TableColumn::remainder("Name / enabled"),
    ];
    let feeders = sorted_configured_feeders(machine);
    let details = feeder_display_details(configuration);
    let rows: Vec<ComponentRow> = feeders
        .iter()
        .map(|feeder| {
            let detail = details.get(feeder.configured_id());
            let mut warnings = Vec::new();
            if let Some(part_id) = feeder.configured_part_id() {
                warnings.extend(missing_reference(
                    "part",
                    part_id,
                    configuration.part(part_id).is_some(),
                ));
            }
            let saved_state = detail
                .map(|detail| detail.saved_state.join("; "))
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "-".to_owned());
            let mut saved = Vec::new();
            if let Some(location) = detail.and_then(|detail| detail.location.as_deref()) {
                saved.push(format!("pick location {location}"));
            }
            if let Some(detail) = detail {
                saved.extend(detail.saved_state.iter().cloned());
            }
            ComponentRow::new(
                feeder.configured_id(),
                vec![
                    feeder.configured_id().to_owned(),
                    or_dash(feeder.configured_part_id()).to_owned(),
                    format!(
                        "{} ({})",
                        feeder.configured_name(),
                        yes_no(feeder.configured_enabled())
                    ),
                ],
                vec![
                    ("ID", feeder.configured_id().to_owned()),
                    ("Name", feeder.configured_name().to_owned()),
                    ("Part", or_dash(feeder.configured_part_id()).to_owned()),
                    ("Enabled", yes_no(feeder.configured_enabled()).to_owned()),
                    ("Feed retries", feeder.feed_retry_count().to_string()),
                    ("Pick retries", feeder.pick_retry_count().to_string()),
                    (
                        "Class / type",
                        or_dash(detail.and_then(|detail| detail.class_name.as_deref())).to_owned(),
                    ),
                    (
                        "Feed options",
                        or_dash(detail.and_then(|detail| detail.feed_options.as_deref()))
                            .to_owned(),
                    ),
                    (
                        "Pick location",
                        detail
                            .and_then(|detail| detail.location.clone())
                            .unwrap_or_else(|| "-".to_owned()),
                    ),
                    ("Saved state", saved_state),
                    (
                        "Saved feeder state",
                        if saved.is_empty() {
                            "-".to_owned()
                        } else {
                            saved.join("; ")
                        },
                    ),
                ],
            )
            .with_warnings(warnings)
        })
        .collect();
    show_component_section(
        ui,
        "Feeders",
        "No enabled feeders are configured.",
        "feeder",
        &columns,
        rows,
        query,
        "structure_feeders",
        "machine_feeder",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_nozzle_tips(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let columns = [
        TableColumn::initial("ID", 62.0),
        TableColumn::remainder("Name / summary"),
    ];
    let rows: Vec<ComponentRow> = sorted_nozzle_tips(configuration)
        .iter()
        .map(|tip| {
            let name = tip.name.as_deref().unwrap_or("-");
            let summary = format_nozzle_tip_summary(tip);
            let location = match tip.vision_calibration_location() {
                Some(location) => format_model_location(location),
                None => "none".to_owned(),
            };
            ComponentRow::new(
                tip.id.clone(),
                vec![tip.id.clone(), format!("{name} — {summary}")],
                vec![
                    ("ID", tip.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    ("Class", or_dash(tip.class_name.as_deref()).to_owned()),
                    ("Changer", format_nozzle_tip_changer(tip)),
                    ("Part detection", format_nozzle_tip_part_detection(tip)),
                    ("Calibration", format_nozzle_tip_calibration(tip)),
                    ("Vision calibration location", location),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Nozzle tips",
        "No nozzle tips are configured.",
        "nozzle tip",
        &columns,
        rows,
        query,
        "structure_nozzle_tips",
        "machine_tip",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn reference_columns() -> [TableColumn; 2] {
    [
        TableColumn::initial("ID", 62.0),
        TableColumn::remainder("Name / summary"),
    ]
}

fn reference_cells(id: &str, name: &str, summary: &str) -> Vec<String> {
    vec![id.to_owned(), format!("{name} — {summary}")]
}

#[allow(clippy::too_many_arguments)]
fn show_reference_nozzles(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_nozzles(configuration)
        .iter()
        .map(|nozzle| {
            let name = nozzle.name.as_deref().unwrap_or("-");
            let summary = format_reference_nozzle_summary(nozzle);
            let compatible = if nozzle.compatible_nozzle_tip_ids.is_empty() {
                "-".to_owned()
            } else {
                nozzle.compatible_nozzle_tip_ids.join(", ")
            };
            let mut offsets: Vec<_> = nozzle.bottom_camera_offsets.iter().collect();
            offsets.sort_unstable_by(|left, right| left.0.cmp(right.0));
            let offsets_text = if offsets.is_empty() {
                "none".to_owned()
            } else {
                offsets
                    .iter()
                    .map(|(camera_id, offset)| {
                        format!(
                            "Bottom camera offset {camera_id}: {}",
                            format_model_location(**offset)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            ComponentRow::new(
                nozzle.id.clone(),
                reference_cells(&nozzle.id, name, &summary),
                vec![
                    ("ID", nozzle.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class / head",
                        format!(
                            "Class: {}; head: {}",
                            or_dash(nozzle.class_name.as_deref()),
                            or_dash(nozzle.head_id.as_deref())
                        ),
                    ),
                    ("Axes and offsets", format_reference_nozzle_axes(nozzle)),
                    (
                        "Actuators and changer",
                        format_reference_nozzle_actuators(nozzle),
                    ),
                    ("Compatible tips", compatible),
                    ("Bottom camera offsets", offsets_text),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference nozzles",
        "No reference nozzles are configured.",
        "reference nozzle",
        &reference_columns(),
        rows,
        query,
        "structure_ref_nozzles",
        "machine_ref_nozzle",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_reference_cameras(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_cameras(configuration)
        .iter()
        .map(|camera| {
            let name = camera.name.as_deref().unwrap_or("-");
            let summary = format_reference_camera_summary(camera);
            ComponentRow::new(
                camera.id.clone(),
                reference_cells(&camera.id, name, &summary),
                vec![
                    ("ID", camera.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class / head",
                        format!(
                            "Class: {}; head: {}",
                            or_dash(camera.class_name.as_deref()),
                            or_dash(camera.head_id.as_deref())
                        ),
                    ),
                    ("Mounting", format_reference_camera_mounting(camera)),
                    ("Optics", format_reference_camera_optics(camera)),
                    (
                        "Transform and light",
                        format_reference_camera_transform(camera),
                    ),
                    ("Capture", format_reference_camera_capture(camera)),
                    ("Settling", format_reference_camera_settling(camera)),
                    ("Calibration", format_reference_camera_calibration(camera)),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference cameras",
        "No reference cameras are configured.",
        "reference camera",
        &reference_columns(),
        rows,
        query,
        "structure_ref_cameras",
        "machine_ref_camera",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_reference_heads(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_heads(configuration)
        .iter()
        .map(|head| {
            let name = head.name.as_deref().unwrap_or("-");
            let summary = format_reference_head_summary(head);
            ComponentRow::new(
                head.id.clone(),
                reference_cells(&head.id, name, &summary),
                vec![
                    ("ID", head.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class",
                        format!("Class: {}", or_dash(head.class_name.as_deref())),
                    ),
                    ("Homing and pump", format_reference_head_homing(head)),
                    ("Park and limits", format_reference_head_limits(head)),
                    ("Fiducials", format_reference_head_fiducials(head)),
                    (
                        "Nozzle solution and children",
                        format_reference_head_children(head),
                    ),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference heads",
        "No reference heads are configured.",
        "reference head",
        &reference_columns(),
        rows,
        query,
        "structure_ref_heads",
        "machine_ref_head",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_reference_actuators(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_actuators(configuration)
        .iter()
        .map(|actuator| {
            let name = actuator.name.as_deref().unwrap_or("-");
            let summary = format_reference_actuator_summary(actuator);
            ComponentRow::new(
                actuator.id.clone(),
                reference_cells(&actuator.id, name, &summary),
                vec![
                    ("ID", actuator.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class / head",
                        format!(
                            "Class: {}; head: {}",
                            or_dash(actuator.class_name.as_deref()),
                            or_dash(actuator.head_id.as_deref())
                        ),
                    ),
                    (
                        "Driver and values",
                        format_reference_actuator_values(actuator),
                    ),
                    (
                        "Coordination",
                        format_reference_actuator_coordination(actuator),
                    ),
                    ("Interlock", format_reference_actuator_interlock(actuator)),
                    ("Machine states", format_reference_actuator_states(actuator)),
                    ("Axes and offsets", format_reference_actuator_axes(actuator)),
                    ("Profiles", format_reference_actuator_profiles(actuator)),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference actuators",
        "No reference actuators are configured.",
        "reference actuator",
        &reference_columns(),
        rows,
        query,
        "structure_ref_actuators",
        "machine_ref_actuator",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_reference_drivers(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_drivers(configuration)
        .iter()
        .map(|driver| {
            let name = driver.name.as_deref().unwrap_or("-");
            let summary = format_reference_driver_summary(driver);
            ComponentRow::new(
                driver.id.clone(),
                reference_cells(&driver.id, name, &summary),
                vec![
                    ("ID", driver.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class",
                        format!("Class: {}", or_dash(driver.class_name.as_deref())),
                    ),
                    (
                        "Communications",
                        format_reference_driver_communications(driver),
                    ),
                    (
                        "Motion and rates",
                        format_reference_driver_motion_rates(driver),
                    ),
                    ("Async settings", format_reference_driver_async(driver)),
                    ("Commands", format_reference_driver_commands(driver)),
                    ("Axis bindings", format_reference_driver_axes(driver)),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference drivers",
        "No reference drivers are configured.",
        "reference driver",
        &reference_columns(),
        rows,
        query,
        "structure_ref_drivers",
        "machine_ref_driver",
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_reference_axes(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let rows: Vec<ComponentRow> = sorted_reference_axes(configuration)
        .iter()
        .map(|axis| {
            let name = axis.name.as_deref().unwrap_or("-");
            let summary = format_reference_axis_summary(axis);
            ComponentRow::new(
                axis.id.clone(),
                reference_cells(&axis.id, name, &summary),
                vec![
                    ("ID", axis.id.clone()),
                    ("Name", name.to_owned()),
                    ("Summary", summary),
                    (
                        "Class / kind",
                        format!(
                            "Class: {}; kind: {}",
                            or_dash(axis.class_name.as_deref()),
                            axis_kind_label(axis.kind)
                        ),
                    ),
                    ("Motion and rates", format_reference_axis_motion(axis)),
                    ("Limits and safe zone", format_reference_axis_limits(axis)),
                    ("Backlash and homing", format_reference_axis_backlash(axis)),
                    ("Linear transform", format_reference_axis_transform(axis)),
                    ("Mapped and cam", format_reference_axis_mapped_cam(axis)),
                ],
            )
        })
        .collect();
    show_component_section(
        ui,
        "Reference axes",
        "No reference axes are configured.",
        "reference axis",
        &reference_columns(),
        rows,
        query,
        "structure_ref_axes",
        "machine_ref_axis",
        panels,
        table_height,
        |_, _, _| {},
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_label_switches_to_filtered_ratio() {
        assert_eq!(count_label(2, 2, "driver"), "2 driver(s)");
        assert_eq!(count_label(1, 3, "driver"), "1 of 3 driver(s)");
    }

    #[test]
    fn missing_reference_only_warns_when_absent() {
        assert_eq!(missing_reference("driver", "D1", true), None);
        assert_eq!(
            missing_reference("driver", "D1", false).as_deref(),
            Some("driver \"D1\" is not configured")
        );
    }

    #[test]
    fn component_row_search_includes_cells_fields_and_extra() {
        let row = ComponentRow::new(
            "row-1",
            vec!["Visible cell".to_owned()],
            vec![("Class", "com.example.Driver".to_owned())],
        )
        .with_search("nested-nozzle");
        assert!(row.search.contains("row-1"));
        assert!(row.search.contains("Visible cell"));
        assert!(row.search.contains("com.example.Driver"));
        assert!(row.search.contains("nested-nozzle"));
    }
}
