//! Machine Setup panel, machine structure display and motion-control editing.

use std::path::Path;

use openpnp::{
    configuration::edit::{
        ActuatorProfileEdit, ActuatorProfileValueEdit, ActuatorProfilesEdit, ActuatorValues,
        DriverCommandEdit, DriverValues, InterlockMonitorValues, MotionLocation, SignalerValues,
        actuator_values_file, add_actuator, add_driver, add_signaler, driver_values_file,
        remove_actuator, remove_driver, remove_signaler, signaler_values_file, update_actuator,
        update_driver, update_signaler,
    },
    model::Length,
    motion_profile::MotionPlannerConfig,
};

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
    Signalers,
    MotionPlanner,
}

const SECTIONS: [MachineSection; 16] = [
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
    MachineSection::Signalers,
    MachineSection::MotionPlanner,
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
            Self::Signalers => "Signalers",
            Self::MotionPlanner => "Motion planner",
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
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new(MACHINE_SETUP_VISIBLE_FRAME_KEY), pass);
        });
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
                        RichText::new("Select a configuration folder to view and edit machine setup.")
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
                        "Drivers, actuators and signalers can be edited here with lossless machine.xml updates. Axis, head, camera and nozzle-tip wizards remain read-only.",
                    )
                    .color(MUTED),
                );
            });

        self.show_machine_motion_dialog(ui.ctx());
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
    if all || section == MachineSection::Signalers {
        show_signalers(ui, configuration, query, panels, table_height);
    }
    if all || section == MachineSection::MotionPlanner {
        show_motion_planner(ui, configuration);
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

fn filtered_component_rows<'a>(rows: &'a [ComponentRow], query: &str) -> Vec<&'a ComponentRow> {
    rows.iter()
        .filter(|row| matches_filter(query, &[row.search.as_str()]))
        .collect()
}

/// Pick the saved selection only when it is visible under the current filter,
/// otherwise fall back to the first visible row.
fn selected_visible_key<'a>(
    rows: &'a [ComponentRow],
    query: &str,
    panels: &PanelState,
    selection_key: &'static str,
) -> Option<&'a str> {
    let selected = panels.selected(selection_key);
    let filtered = filtered_component_rows(rows, query);
    filtered
        .iter()
        .copied()
        .find(|row| selected == Some(row.key.as_str()))
        .or_else(|| filtered.first().copied())
        .map(|row| row.key.as_str())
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
    let filtered = filtered_component_rows(&rows, query);
    ui.small(count_label(filtered.len(), total, noun));
    if filtered.is_empty() {
        no_matches_note(ui);
        return;
    }
    let mut effective =
        selected_visible_key(&rows, query, panels, selection_key).map(str::to_owned);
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
    let saved = actuator_values_file(configuration.machine_xml_path());
    let saved_values = saved.as_ref().ok().cloned().unwrap_or_default();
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
    let selected = selected_visible_key(&rows, query, panels, MOTION_ACTUATOR_SELECTION_KEY)
        .map(str::to_owned);
    let selected_values = selected
        .as_deref()
        .and_then(|id| saved_values.iter().find(|values| values.id == id));
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add actuator…").clicked() {
            set_machine_dialog(
                ui,
                MotionDialog::ActuatorEdit(Box::new(ActuatorDialogState::new_add())),
            );
        }
        let edit = ui.add_enabled(
            selected_values.is_some(),
            egui::Button::new("Edit actuator…"),
        );
        if edit.clicked() {
            if let Some(values) = selected_values {
                set_machine_dialog(
                    ui,
                    MotionDialog::ActuatorEdit(Box::new(ActuatorDialogState::new_edit(values))),
                );
            }
        }
        let delete = ui.add_enabled(
            selected_values.is_some(),
            egui::Button::new("Delete actuator…"),
        );
        if delete.clicked() {
            if let Some(id) = &selected {
                set_machine_dialog(
                    ui,
                    MotionDialog::ActuatorDelete(MotionDeleteState::new(
                        MotionKind::Actuator,
                        id.clone(),
                    )),
                );
            }
        }
    });
    if let Err(error) = &saved {
        validation_warning(ui, &format!("Reading saved actuators failed: {error:#}"));
    }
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
    let saved = driver_values_file(configuration.machine_xml_path());
    let saved_values = saved.as_ref().ok().cloned().unwrap_or_default();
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
    let selected =
        selected_visible_key(&rows, query, panels, MOTION_DRIVER_SELECTION_KEY).map(str::to_owned);
    let selected_values = selected
        .as_deref()
        .and_then(|id| saved_values.iter().find(|values| values.id == id));
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add driver…").clicked() {
            set_machine_dialog(
                ui,
                MotionDialog::DriverEdit(Box::new(DriverDialogState::new_add())),
            );
        }
        let edit = ui.add_enabled(selected_values.is_some(), egui::Button::new("Edit driver…"));
        if edit.clicked() {
            if let Some(values) = selected_values {
                set_machine_dialog(
                    ui,
                    MotionDialog::DriverEdit(Box::new(DriverDialogState::new_edit(values))),
                );
            }
        }
        let delete = ui.add_enabled(
            selected_values.is_some(),
            egui::Button::new("Delete driver…"),
        );
        if delete.clicked() {
            if let Some(id) = &selected {
                set_machine_dialog(
                    ui,
                    MotionDialog::DriverDelete(MotionDeleteState::new(
                        MotionKind::Driver,
                        id.clone(),
                    )),
                );
            }
        }
    });
    if let Err(error) = &saved {
        validation_warning(ui, &format!("Reading saved drivers failed: {error:#}"));
    }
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

const MOTION_DRIVER_SELECTION_KEY: &str = "machine_ref_driver";
const MOTION_ACTUATOR_SELECTION_KEY: &str = "machine_ref_actuator";
const MOTION_SIGNALER_SELECTION_KEY: &str = "machine_signaler";
const MACHINE_DIALOG_KEY: &str = "machine_motion_dialog";
const MACHINE_DIALOG_FRAME_KEY: &str = "machine_motion_dialog_frame";
const MACHINE_DIALOG_GENERATION_KEY: &str = "machine_motion_dialog_generation";
const MACHINE_SETUP_VISIBLE_FRAME_KEY: &str = "machine_setup_visible_frame";
const DEFAULT_MOTION_DRIVER_CLASS: &str = "org.openpnp.machine.reference.driver.GcodeDriver";
const DEFAULT_MOTION_ACTUATOR_CLASS: &str = "org.openpnp.machine.reference.ReferenceActuator";
const DEFAULT_MOTION_SIGNALER_CLASS: &str =
    "org.openpnp.machine.reference.signaler.ActuatorSignaler";

const MOTION_DRIVER_CLASSES: [(&str, &str); 4] = [
    (
        "GcodeDriver",
        "org.openpnp.machine.reference.driver.GcodeDriver",
    ),
    (
        "GcodeAsyncDriver",
        "org.openpnp.machine.reference.driver.GcodeAsyncDriver",
    ),
    (
        "NullDriver",
        "org.openpnp.machine.reference.driver.NullDriver",
    ),
    ("NeoDen4Driver", "org.openpnp.machine.neoden4.NeoDen4Driver"),
];

const MOTION_ACTUATOR_CLASSES: [(&str, &str); 5] = [
    (
        "ReferenceActuator",
        "org.openpnp.machine.reference.ReferenceActuator",
    ),
    ("HttpActuator", "org.openpnp.machine.reference.HttpActuator"),
    (
        "ScriptActuator",
        "org.openpnp.machine.reference.ScriptActuator",
    ),
    (
        "ThermistorToLinearSensorActuator",
        "org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator",
    ),
    (
        "NeoDen4FeederActuator",
        "org.openpnp.machine.neoden4.NeoDen4FeederActuator",
    ),
];

const MOTION_SIGNALER_CLASSES: [(&str, &str); 3] = [
    (
        "Actuator signaler",
        "org.openpnp.machine.reference.signaler.ActuatorSignaler",
    ),
    (
        "Sound signaler",
        "org.openpnp.machine.reference.signaler.SoundSignaler",
    ),
    (
        "NeoDen4 signaler",
        "org.openpnp.machine.neoden4.Neoden4Signaler",
    ),
];

const MOTION_CONTROL_TYPES: [&str; 7] = [
    "ToolpathFeedRate",
    "EuclideanAxisLimits",
    "ConstantAcceleration",
    "ModeratedConstantAcceleration",
    "SimpleSCurve",
    "Simulated3rdOrderControl",
    "Full3rdOrderControl",
];
const MOTION_DRIVER_COMMUNICATIONS: [&str; 2] = ["serial", "tcp"];
const MOTION_LINE_ENDINGS: [&str; 3] = ["CR", "LF", "CRLF"];
const MOTION_FLOW_CONTROL: [&str; 3] = ["Off", "RtsCts", "XonXoff"];
const MOTION_DATA_BITS: [&str; 4] = ["Five", "Six", "Seven", "Eight"];
const MOTION_STOP_BITS: [&str; 3] = ["One", "OnePointFive", "Two"];
const MOTION_PARITIES: [&str; 5] = ["None", "Odd", "Even", "Mark", "Space"];
const MOTION_VALUE_TYPES: [&str; 4] = ["Double", "Boolean", "String", "Profile"];
const MOTION_COORDINATIONS: [&str; 4] = [
    "None",
    "CommandStillstand",
    "WaitForStillstand",
    "WaitForUnconditionalCoordination",
];
const MOTION_MACHINE_STATES: [&str; 6] = [
    "LeaveAsIs",
    "AssumeUnknown",
    "AssumeActuatedOff",
    "AssumeActuatedOn",
    "ActuateOff",
    "ActuateOn",
];
const MOTION_INTERLOCK_TYPES: [&str; 11] = [
    "SignalAxesMoving",
    "SignalAxesStandingStill",
    "SignalAxesInsideSafeZone",
    "SignalAxesOutsideSafeZone",
    "SignalAxesParked",
    "SignalAxesUnparked",
    "ConfirmInRangeBeforeAxesMove",
    "ConfirmInRangeAfterAxesMove",
    "ConfirmMatchBeforeAxesMove",
    "ConfirmMatchAfterAxesMove",
    "None",
];
const MOTION_CONDITIONAL_STATES: [&str; 8] = [
    "SwitchedOff",
    "SwitchedJustOff",
    "SwitchedOn",
    "SwitchedJustOn",
    "SwitchedOffOrUnknown",
    "SwitchedJustOffOrUnknown",
    "SwitchedOnOrUnknown",
    "SwitchedJustOnOrUnknown",
];
const MOTION_JOB_STATES: [&str; 4] = ["STOPPED", "RUNNING", "ERROR", "FINISHED"];
const MOTION_UNITS: [LengthUnit; 7] = [
    LengthUnit::Meters,
    LengthUnit::Centimeters,
    LengthUnit::Millimeters,
    LengthUnit::Feet,
    LengthUnit::Inches,
    LengthUnit::Mils,
    LengthUnit::Microns,
];
const MOTION_MILLIMETERS_INDEX: usize = 2;

fn motion_short_class(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn motion_units_index(unit: LengthUnit) -> usize {
    MOTION_UNITS
        .iter()
        .position(|candidate| *candidate == unit)
        .unwrap_or(MOTION_MILLIMETERS_INDEX)
}

fn motion_units_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Meters => "Meters (m)",
        LengthUnit::Centimeters => "Centimeters (cm)",
        LengthUnit::Millimeters => "Millimeters (mm)",
        LengthUnit::Feet => "Feet (ft)",
        LengthUnit::Inches => "Inches (in)",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns (µm)",
    }
}

fn motion_number_text(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn motion_trimmed(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn motion_optional_string_value(original: &Option<String>, text: &str) -> Option<String> {
    match motion_trimmed(text) {
        Some(value) => Some(value),
        None => original.clone().filter(|value| value.trim().is_empty()),
    }
}

fn motion_text_value(original: Option<&String>) -> String {
    original.cloned().unwrap_or_default()
}

fn motion_f64_text(value: Option<f64>) -> String {
    value.map(motion_number_text).unwrap_or_default()
}

fn motion_bool_value(original: Option<bool>, ui_value: bool, default: bool) -> Option<bool> {
    if ui_value == original.unwrap_or(default) {
        original
    } else {
        Some(ui_value)
    }
}

fn motion_parse_f64(label: &str, text: &str) -> Result<f64, String> {
    let value = text
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{label} must be a number."))?;
    if !value.is_finite() {
        return Err(format!("{label} must be a finite number."));
    }
    Ok(value)
}

fn motion_parse_opt_f64(label: &str, text: &str) -> Result<Option<f64>, String> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        motion_parse_f64(label, text).map(Some)
    }
}

fn motion_parse_opt_i32(label: &str, text: &str) -> Result<Option<i32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<i32>()
        .map(Some)
        .map_err(|_| format!("{label} must be a whole number."))
}

fn motion_parse_opt_u32(label: &str, text: &str) -> Result<Option<u32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u32>()
        .map(Some)
        .map_err(|_| format!("{label} must be a non-negative whole number."))
}

fn motion_parse_opt_u16(label: &str, text: &str) -> Result<Option<u16>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u16>()
        .map(Some)
        .map_err(|_| format!("{label} must be a whole number between 0 and 65535."))
}

fn motion_parse_opt_i64(label: &str, text: &str) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<i64>()
        .map(Some)
        .map_err(|_| format!("{label} must be a whole number."))
}

#[derive(Clone, Debug, PartialEq)]
struct MotionLocationForm {
    present: bool,
    units: usize,
    x: String,
    y: String,
    z: String,
    rotation: String,
}

impl MotionLocationForm {
    fn from_option(value: Option<MotionLocation>) -> Self {
        match value {
            Some(location) => Self {
                present: true,
                units: motion_units_index(location.units),
                x: motion_number_text(location.x),
                y: motion_number_text(location.y),
                z: motion_number_text(location.z),
                rotation: motion_number_text(location.rotation),
            },
            None => Self {
                present: false,
                units: MOTION_MILLIMETERS_INDEX,
                x: "0".to_owned(),
                y: "0".to_owned(),
                z: "0".to_owned(),
                rotation: "0".to_owned(),
            },
        }
    }

    fn to_option(&self, label: &str) -> Result<Option<MotionLocation>, String> {
        if !self.present {
            return Ok(None);
        }
        let units = MOTION_UNITS
            .get(self.units)
            .copied()
            .ok_or_else(|| format!("{label}: select valid length units."))?;
        Ok(Some(MotionLocation {
            units,
            x: motion_parse_f64(&format!("{label} X"), &self.x)?,
            y: motion_parse_f64(&format!("{label} Y"), &self.y)?,
            z: motion_parse_f64(&format!("{label} Z"), &self.z)?,
            rotation: motion_parse_f64(&format!("{label} rotation"), &self.rotation)?,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MotionLengthForm {
    present: bool,
    value: String,
    units: usize,
}

impl MotionLengthForm {
    fn from_option(value: Option<Length>) -> Self {
        match value {
            Some(length) => Self {
                present: true,
                value: motion_number_text(length.value()),
                units: motion_units_index(length.units().unwrap_or(LengthUnit::Millimeters)),
            },
            None => Self {
                present: false,
                value: "0".to_owned(),
                units: MOTION_MILLIMETERS_INDEX,
            },
        }
    }

    fn to_option(&self, label: &str) -> Result<Option<Length>, String> {
        if !self.present {
            return Ok(None);
        }
        let units = MOTION_UNITS
            .get(self.units)
            .copied()
            .ok_or_else(|| format!("{label}: select valid length units."))?;
        let value = motion_parse_f64(label, &self.value)?;
        Ok(Some(Length::new(value, units)))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MotionProfileValueForm {
    present: bool,
    class_name: String,
    value: String,
}

impl MotionProfileValueForm {
    fn from_value(value: Option<&ActuatorProfileValueEdit>) -> Self {
        match value {
            Some(value) => Self {
                present: true,
                class_name: value.class_name.clone().unwrap_or_default(),
                value: value.value.clone(),
            },
            None => Self {
                present: false,
                class_name: String::new(),
                value: String::new(),
            },
        }
    }

    fn to_value(&self) -> Option<ActuatorProfileValueEdit> {
        if !self.present {
            return None;
        }
        Some(ActuatorProfileValueEdit {
            class_name: motion_trimmed(&self.class_name),
            value: self.value.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MotionProfileForm {
    name: String,
    default_on: bool,
    default_off: bool,
    values: Vec<MotionProfileValueForm>,
}

impl MotionProfileForm {
    fn new() -> Self {
        Self {
            name: String::new(),
            default_on: false,
            default_off: false,
            values: (0..6)
                .map(|_| MotionProfileValueForm::from_value(None))
                .collect(),
        }
    }

    fn from_profile(profile: &ActuatorProfileEdit) -> Self {
        Self {
            name: profile.name.clone(),
            default_on: profile.default_on,
            default_off: profile.default_off,
            values: (1..=6)
                .map(|slot| MotionProfileValueForm::from_value(profile.value(slot)))
                .collect(),
        }
    }

    fn to_profile(&self) -> ActuatorProfileEdit {
        let mut profile = ActuatorProfileEdit {
            name: self.name.clone(),
            default_on: self.default_on,
            default_off: self.default_off,
            value1: None,
            value2: None,
            value3: None,
            value4: None,
            value5: None,
            value6: None,
        };
        for (slot, value) in self.values.iter().take(6).enumerate() {
            if let Some(value) = value.to_value() {
                profile.set_value(slot + 1, Some(value));
            }
        }
        profile
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MotionProfilesForm {
    linked: [String; 6],
    profiles: Vec<MotionProfileForm>,
}

impl MotionProfilesForm {
    fn from_option(value: Option<&ActuatorProfilesEdit>) -> Self {
        match value {
            Some(profiles) => Self {
                linked: std::array::from_fn(|index| {
                    profiles.actuator_ids[index].clone().unwrap_or_default()
                }),
                profiles: profiles
                    .profiles
                    .iter()
                    .map(MotionProfileForm::from_profile)
                    .collect(),
            },
            None => Self {
                linked: std::array::from_fn(|_| String::new()),
                profiles: Vec::new(),
            },
        }
    }

    fn to_value(&self) -> ActuatorProfilesEdit {
        ActuatorProfilesEdit {
            actuator_ids: std::array::from_fn(|index| motion_trimmed(&self.linked[index])),
            profiles: self
                .profiles
                .iter()
                .map(MotionProfileForm::to_profile)
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MotionInterlockForm {
    present: bool,
    interlock_type: Option<String>,
    axis1: String,
    axis2: String,
    axis3: String,
    axis4: String,
    good_min: String,
    good_max: String,
    pattern: String,
    by_regex: bool,
    conditional_actuator_id: String,
    conditional_actuator_state: Option<String>,
    speed_min: String,
    speed_max: String,
}

impl MotionInterlockForm {
    fn from_option(value: Option<&InterlockMonitorValues>) -> Self {
        match value {
            Some(monitor) => Self {
                present: true,
                interlock_type: monitor.interlock_type.clone(),
                axis1: motion_text_value(monitor.interlock_axis1_id.as_ref()),
                axis2: motion_text_value(monitor.interlock_axis2_id.as_ref()),
                axis3: motion_text_value(monitor.interlock_axis3_id.as_ref()),
                axis4: motion_text_value(monitor.interlock_axis4_id.as_ref()),
                good_min: motion_f64_text(monitor.confirmation_good_min),
                good_max: motion_f64_text(monitor.confirmation_good_max),
                pattern: motion_text_value(monitor.confirmation_pattern.as_ref()),
                by_regex: monitor.confirmation_by_regex.unwrap_or(false),
                conditional_actuator_id: motion_text_value(
                    monitor.conditional_actuator_id.as_ref(),
                ),
                conditional_actuator_state: Some(
                    monitor
                        .conditional_actuator_state
                        .clone()
                        .unwrap_or_else(|| "SwitchedOn".to_owned()),
                ),
                speed_min: motion_f64_text(monitor.conditional_speed_min),
                speed_max: motion_f64_text(monitor.conditional_speed_max),
            },
            None => Self {
                present: false,
                interlock_type: None,
                axis1: String::new(),
                axis2: String::new(),
                axis3: String::new(),
                axis4: String::new(),
                good_min: String::new(),
                good_max: String::new(),
                pattern: String::new(),
                by_regex: false,
                conditional_actuator_id: String::new(),
                conditional_actuator_state: Some("SwitchedOn".to_owned()),
                speed_min: String::new(),
                speed_max: String::new(),
            },
        }
    }

    fn to_value(
        &self,
        original: Option<&InterlockMonitorValues>,
    ) -> Result<Option<InterlockMonitorValues>, String> {
        if !self.present {
            return Ok(None);
        }
        let original_regex = original.and_then(|monitor| monitor.confirmation_by_regex);
        let conditional_actuator_state = if self.conditional_actuator_state.as_deref()
            == Some("SwitchedOn")
            && original
                .and_then(|monitor| monitor.conditional_actuator_state.as_deref())
                .is_none()
        {
            None
        } else {
            self.conditional_actuator_state.clone()
        };
        Ok(Some(InterlockMonitorValues {
            interlock_type: self.interlock_type.clone(),
            interlock_axis1_id: motion_trimmed(&self.axis1),
            interlock_axis2_id: motion_trimmed(&self.axis2),
            interlock_axis3_id: motion_trimmed(&self.axis3),
            interlock_axis4_id: motion_trimmed(&self.axis4),
            confirmation_good_min: motion_parse_opt_f64(
                "Interlock confirmation minimum",
                &self.good_min,
            )?,
            confirmation_good_max: motion_parse_opt_f64(
                "Interlock confirmation maximum",
                &self.good_max,
            )?,
            confirmation_pattern: motion_trimmed(&self.pattern),
            confirmation_by_regex: motion_bool_value(original_regex, self.by_regex, false),
            conditional_actuator_id: motion_trimmed(&self.conditional_actuator_id),
            conditional_actuator_state,
            conditional_speed_min: motion_parse_opt_f64(
                "Interlock conditional speed minimum",
                &self.speed_min,
            )?,
            conditional_speed_max: motion_parse_opt_f64(
                "Interlock conditional speed maximum",
                &self.speed_max,
            )?,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DriverCommandForm {
    command_type: String,
    mount_id: String,
    lines: String,
    original_lines: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
struct DriverDialogState {
    original_id: Option<String>,
    id: String,
    name: String,
    class_name: String,
    motion_control_type: Option<String>,
    communications: Option<String>,
    connection_keep_alive: bool,
    sync_initial_location: bool,
    allow_unhomed_motion: bool,
    units: Option<LengthUnit>,
    max_feed_rate: String,
    backlash_offset_x: String,
    backlash_offset_y: String,
    backlash_offset_z: String,
    backlash_offset_r: String,
    non_squareness_factor: String,
    backlash_feed_rate_factor: String,
    infinity_timeout_ms: String,
    homing_fiducial_location: MotionLocationForm,
    send_on_change_feed_rate: bool,
    send_on_change_acceleration: bool,
    send_on_change_jerk: bool,
    timeout_ms: String,
    connect_wait_ms: String,
    dollar_wait_ms: String,
    visual_homing_enabled: bool,
    backslash_escaped_characters_enabled: bool,
    remove_comments: bool,
    compress_gcode: bool,
    logging_gcode: bool,
    supporting_pre_move: bool,
    using_letter_variables: bool,
    compression_excludes: String,
    serial_port_name: String,
    serial_baud: String,
    serial_flow_control: Option<String>,
    serial_data_bits: Option<String>,
    serial_stop_bits: Option<String>,
    serial_parity: Option<String>,
    serial_set_dtr: bool,
    serial_set_rts: bool,
    serial_line_ending: Option<String>,
    tcp_ip_address: String,
    tcp_port: String,
    tcp_line_ending: Option<String>,
    simulated_line_ending: Option<String>,
    feed_rate_mm_per_minute: String,
    writer_polling_interval: String,
    writer_queue_timeout: String,
    max_commands_queued: String,
    confirmation_flow_control: bool,
    reported_location_confirmation: bool,
    interpolation_max_steps: String,
    interpolation_jerk_steps: String,
    interpolation_time_step: String,
    interpolation_min_step: String,
    junction_deviation: MotionLengthForm,
    commands: Vec<DriverCommandForm>,
    base: DriverValues,
    error: Option<String>,
    baseline: Option<Box<DriverDialogState>>,
    confirm_discard: bool,
}

impl DriverDialogState {
    fn new_add() -> Self {
        Self::new_add_for_class(DEFAULT_MOTION_DRIVER_CLASS)
    }

    fn new_add_for_class(class_name: &str) -> Self {
        let values = DriverValues::default_for_class("", class_name);
        Self::from_parts(None, values)
    }

    fn new_edit(values: &DriverValues) -> Self {
        Self::from_parts(Some(values.id.clone()), values.clone())
    }

    fn from_parts(original_id: Option<String>, base: DriverValues) -> Self {
        let serial_port_name = base.serial_port_name.clone().unwrap_or_default();
        let tcp_ip_address = base.tcp_ip_address.clone().unwrap_or_default();
        let mut state = Self {
            original_id,
            id: base.id.clone(),
            name: base.name.clone().unwrap_or_default(),
            class_name: base.class_name.clone(),
            motion_control_type: base.motion_control_type.clone(),
            communications: base.communications.clone(),
            connection_keep_alive: base.connection_keep_alive.unwrap_or(false),
            sync_initial_location: base.sync_initial_location.unwrap_or(false),
            allow_unhomed_motion: base.allow_unhomed_motion.unwrap_or(false),
            units: base.units,
            max_feed_rate: motion_f64_text(base.max_feed_rate),
            backlash_offset_x: motion_f64_text(base.backlash_offset_x),
            backlash_offset_y: motion_f64_text(base.backlash_offset_y),
            backlash_offset_z: motion_f64_text(base.backlash_offset_z),
            backlash_offset_r: motion_f64_text(base.backlash_offset_r),
            non_squareness_factor: motion_f64_text(base.non_squareness_factor),
            backlash_feed_rate_factor: motion_f64_text(base.backlash_feed_rate_factor),
            infinity_timeout_ms: base
                .infinity_timeout_milliseconds
                .map(|value| value.to_string())
                .unwrap_or_default(),
            homing_fiducial_location: MotionLocationForm::from_option(
                base.homing_fiducial_location,
            ),
            send_on_change_feed_rate: base.send_on_change_feed_rate.unwrap_or(false),
            send_on_change_acceleration: base.send_on_change_acceleration.unwrap_or(false),
            send_on_change_jerk: base.send_on_change_jerk.unwrap_or(false),
            timeout_ms: base
                .timeout_milliseconds
                .map(|value| value.to_string())
                .unwrap_or_default(),
            connect_wait_ms: base
                .connect_wait_time_milliseconds
                .map(|value| value.to_string())
                .unwrap_or_default(),
            dollar_wait_ms: base
                .dollar_wait_time_milliseconds
                .map(|value| value.to_string())
                .unwrap_or_default(),
            visual_homing_enabled: base.visual_homing_enabled.unwrap_or(true),
            backslash_escaped_characters_enabled: base
                .backslash_escaped_characters_enabled
                .unwrap_or(false),
            remove_comments: base.remove_comments.unwrap_or(false),
            compress_gcode: base.compress_gcode.unwrap_or(false),
            logging_gcode: base.logging_gcode.unwrap_or(false),
            supporting_pre_move: base.supporting_pre_move.unwrap_or(false),
            using_letter_variables: base.using_letter_variables.unwrap_or(true),
            compression_excludes: base.compression_excludes.clone().unwrap_or_default(),
            serial_port_name,
            serial_baud: base
                .serial_baud
                .map(|value| value.to_string())
                .unwrap_or_default(),
            serial_flow_control: base.serial_flow_control.clone(),
            serial_data_bits: base.serial_data_bits.clone(),
            serial_stop_bits: base.serial_stop_bits.clone(),
            serial_parity: base.serial_parity.clone(),
            serial_set_dtr: base.serial_set_dtr.unwrap_or(false),
            serial_set_rts: base.serial_set_rts.unwrap_or(false),
            serial_line_ending: base.serial_line_ending.clone(),
            tcp_ip_address,
            tcp_port: base
                .tcp_port
                .map(|value| value.to_string())
                .unwrap_or_default(),
            tcp_line_ending: base.tcp_line_ending.clone(),
            simulated_line_ending: base.simulated_line_ending.clone(),
            feed_rate_mm_per_minute: motion_f64_text(base.feed_rate_mm_per_minute),
            writer_polling_interval: base
                .writer_polling_interval
                .map(|value| value.to_string())
                .unwrap_or_default(),
            writer_queue_timeout: base
                .writer_queue_timeout
                .map(|value| value.to_string())
                .unwrap_or_default(),
            max_commands_queued: base
                .max_commands_queued
                .map(|value| value.to_string())
                .unwrap_or_default(),
            confirmation_flow_control: base.confirmation_flow_control.unwrap_or(true),
            reported_location_confirmation: base.reported_location_confirmation.unwrap_or(true),
            interpolation_max_steps: base
                .interpolation_max_steps
                .map(|value| value.to_string())
                .unwrap_or_default(),
            interpolation_jerk_steps: base
                .interpolation_jerk_steps
                .map(|value| value.to_string())
                .unwrap_or_default(),
            interpolation_time_step: motion_f64_text(base.interpolation_time_step),
            interpolation_min_step: base
                .interpolation_min_step
                .map(|value| value.to_string())
                .unwrap_or_default(),
            junction_deviation: MotionLengthForm::from_option(base.junction_deviation),
            commands: base
                .commands
                .iter()
                .map(|command| DriverCommandForm {
                    command_type: command.command_type.clone(),
                    mount_id: command.head_mountable_id.clone().unwrap_or_default(),
                    lines: command.lines.join("\n"),
                    original_lines: Some(command.lines.clone()),
                })
                .collect(),
            base,
            error: None,
            baseline: None,
            confirm_discard: false,
        };
        state.baseline = Some(Box::new(state.normalized()));
        state
    }

    fn normalized(&self) -> Self {
        let mut state = self.clone();
        state.error = None;
        state.confirm_discard = false;
        state.baseline = None;
        state
    }

    fn is_modified(&self) -> bool {
        let current = self.normalized();
        self.baseline
            .as_deref()
            .is_some_and(|baseline| baseline != &current)
    }

    fn is_confirming_discard(&self) -> bool {
        self.confirm_discard
    }

    fn set_confirming_discard(&mut self, confirming: bool) {
        self.confirm_discard = confirming;
    }

    fn reset_class(&mut self, class_name: &str) {
        let baseline = self.baseline.take();
        let mut next = Self::new_add_for_class(class_name);
        next.original_id = self.original_id.clone();
        next.base.firmware_configuration = self.base.firmware_configuration.clone();
        next.id = std::mem::take(&mut self.id);
        next.name = std::mem::take(&mut self.name);
        next.baseline = baseline;
        *self = next;
    }

    #[cfg(test)]
    fn short_class(&self) -> &str {
        motion_short_class(&self.class_name)
    }
}

fn parse_driver_dialog(state: &DriverDialogState) -> Result<DriverValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Driver ID must not be empty.".to_owned());
    }
    let base = &state.base;
    let mut values = base.clone();
    values.id = id;
    values.name = motion_optional_string_value(&base.name, &state.name);
    values.class_name = state.class_name.trim().to_owned();
    values.motion_control_type = state.motion_control_type.clone();
    values.communications = state.communications.clone();
    values.connection_keep_alive = motion_bool_value(
        base.connection_keep_alive,
        state.connection_keep_alive,
        false,
    );
    values.sync_initial_location = motion_bool_value(
        base.sync_initial_location,
        state.sync_initial_location,
        false,
    );
    values.allow_unhomed_motion =
        motion_bool_value(base.allow_unhomed_motion, state.allow_unhomed_motion, false);
    values.units = state.units;
    values.max_feed_rate = motion_parse_opt_f64("Max feed rate", &state.max_feed_rate)?;
    values.backlash_offset_x = motion_parse_opt_f64("Backlash offset X", &state.backlash_offset_x)?;
    values.backlash_offset_y = motion_parse_opt_f64("Backlash offset Y", &state.backlash_offset_y)?;
    values.backlash_offset_z = motion_parse_opt_f64("Backlash offset Z", &state.backlash_offset_z)?;
    values.backlash_offset_r = motion_parse_opt_f64("Backlash offset R", &state.backlash_offset_r)?;
    values.non_squareness_factor =
        motion_parse_opt_f64("Non-squareness factor", &state.non_squareness_factor)?;
    values.backlash_feed_rate_factor = motion_parse_opt_f64(
        "Backlash feed rate factor",
        &state.backlash_feed_rate_factor,
    )?;
    values.infinity_timeout_milliseconds =
        motion_parse_opt_i32("Infinity timeout", &state.infinity_timeout_ms)?;
    values.homing_fiducial_location = state
        .homing_fiducial_location
        .to_option("Homing fiducial location")?;
    values.send_on_change_feed_rate = motion_bool_value(
        base.send_on_change_feed_rate,
        state.send_on_change_feed_rate,
        false,
    );
    values.send_on_change_acceleration = motion_bool_value(
        base.send_on_change_acceleration,
        state.send_on_change_acceleration,
        false,
    );
    values.send_on_change_jerk =
        motion_bool_value(base.send_on_change_jerk, state.send_on_change_jerk, false);
    values.timeout_milliseconds = motion_parse_opt_i32("Timeout", &state.timeout_ms)?;
    values.connect_wait_time_milliseconds =
        motion_parse_opt_i32("Connect wait time", &state.connect_wait_ms)?;
    values.dollar_wait_time_milliseconds =
        motion_parse_opt_i32("Dollar wait time", &state.dollar_wait_ms)?;
    values.visual_homing_enabled = motion_bool_value(
        base.visual_homing_enabled,
        state.visual_homing_enabled,
        true,
    );
    values.backslash_escaped_characters_enabled = motion_bool_value(
        base.backslash_escaped_characters_enabled,
        state.backslash_escaped_characters_enabled,
        false,
    );
    values.remove_comments = motion_bool_value(base.remove_comments, state.remove_comments, false);
    values.compress_gcode = motion_bool_value(base.compress_gcode, state.compress_gcode, false);
    values.logging_gcode = motion_bool_value(base.logging_gcode, state.logging_gcode, false);
    values.supporting_pre_move =
        motion_bool_value(base.supporting_pre_move, state.supporting_pre_move, false);
    values.using_letter_variables = motion_bool_value(
        base.using_letter_variables,
        state.using_letter_variables,
        true,
    );
    values.compression_excludes =
        motion_optional_string_value(&base.compression_excludes, &state.compression_excludes);
    values.serial_port_name =
        motion_optional_string_value(&base.serial_port_name, &state.serial_port_name);
    values.serial_baud = motion_parse_opt_u32("Serial baud", &state.serial_baud)?;
    values.serial_flow_control = state.serial_flow_control.clone();
    values.serial_data_bits = state.serial_data_bits.clone();
    values.serial_stop_bits = state.serial_stop_bits.clone();
    values.serial_parity = state.serial_parity.clone();
    values.serial_set_dtr = motion_bool_value(base.serial_set_dtr, state.serial_set_dtr, false);
    values.serial_set_rts = motion_bool_value(base.serial_set_rts, state.serial_set_rts, false);
    values.serial_line_ending = state.serial_line_ending.clone();
    values.tcp_ip_address =
        motion_optional_string_value(&base.tcp_ip_address, &state.tcp_ip_address);
    values.tcp_port = motion_parse_opt_u16("TCP port", &state.tcp_port)?;
    values.tcp_line_ending = state.tcp_line_ending.clone();
    values.simulated_line_ending = state.simulated_line_ending.clone();
    values.feed_rate_mm_per_minute =
        motion_parse_opt_f64("Feed rate mm/min", &state.feed_rate_mm_per_minute)?;
    values.writer_polling_interval =
        motion_parse_opt_i64("Writer polling interval", &state.writer_polling_interval)?;
    values.writer_queue_timeout =
        motion_parse_opt_i64("Writer queue timeout", &state.writer_queue_timeout)?;
    values.max_commands_queued =
        motion_parse_opt_i32("Max commands queued", &state.max_commands_queued)?;
    values.confirmation_flow_control = motion_bool_value(
        base.confirmation_flow_control,
        state.confirmation_flow_control,
        true,
    );
    values.reported_location_confirmation = motion_bool_value(
        base.reported_location_confirmation,
        state.reported_location_confirmation,
        true,
    );
    values.interpolation_max_steps =
        motion_parse_opt_i32("Interpolation max steps", &state.interpolation_max_steps)?;
    values.interpolation_jerk_steps =
        motion_parse_opt_i32("Interpolation jerk steps", &state.interpolation_jerk_steps)?;
    values.interpolation_time_step =
        motion_parse_opt_f64("Interpolation time step", &state.interpolation_time_step)?;
    values.interpolation_min_step =
        motion_parse_opt_i32("Interpolation min step", &state.interpolation_min_step)?;
    values.junction_deviation = state.junction_deviation.to_option("Junction deviation")?;
    values.commands = state
        .commands
        .iter()
        .map(|command| DriverCommandEdit {
            command_type: command.command_type.trim().to_owned(),
            head_mountable_id: motion_optional_string_value(&None, &command.mount_id),
            lines: command
                .original_lines
                .as_ref()
                .filter(|original| command.lines == original.join("\n"))
                .cloned()
                .unwrap_or_else(|| command.lines.split('\n').map(str::to_owned).collect()),
        })
        .collect();
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

#[derive(Clone, Debug, PartialEq)]
struct ActuatorDialogState {
    original_id: Option<String>,
    original_head_id: Option<String>,
    id: String,
    name: String,
    class_name: String,
    head_id: Option<String>,
    value_type: Option<String>,
    value_type_confirmed: bool,
    default_on_double: String,
    default_off_double: String,
    default_on_string: String,
    default_off_string: String,
    interlock_actuator: bool,
    driver_id: String,
    index: String,
    coordinated_before_actuate_enum: Option<String>,
    coordinated_after_actuate_enum: Option<String>,
    coordinated_before_read_enum: Option<String>,
    axis_x_id: String,
    axis_y_id: String,
    axis_z_id: String,
    axis_rotation_id: String,
    head_offsets: MotionLocationForm,
    safe_z: MotionLengthForm,
    enabled_actuation: Option<String>,
    homed_actuation: Option<String>,
    disabled_actuation: Option<String>,
    http_on_url: String,
    http_off_url: String,
    http_param_url: String,
    http_read_url: String,
    http_regex: String,
    script_name: String,
    thermistor_a: String,
    thermistor_b: String,
    thermistor_c: String,
    thermistor_adc_max: String,
    thermistor_v_ref: String,
    thermistor_r1: String,
    thermistor_r2: String,
    thermistor_scale: String,
    thermistor_offset: String,
    interlock: MotionInterlockForm,
    profiles_present: bool,
    profiles: MotionProfilesForm,
    base: ActuatorValues,
    error: Option<String>,
    baseline: Option<Box<ActuatorDialogState>>,
    confirm_discard: bool,
}

impl ActuatorDialogState {
    fn new_add() -> Self {
        Self::new_add_for_class(DEFAULT_MOTION_ACTUATOR_CLASS)
    }

    fn new_add_for_class(class_name: &str) -> Self {
        let values = ActuatorValues::default_for_class("", class_name);
        Self::from_parts(None, None, values)
    }

    fn new_edit(values: &ActuatorValues) -> Self {
        Self::from_parts(
            Some(values.id.clone()),
            values.head_id.clone(),
            values.clone(),
        )
    }

    fn from_parts(
        original_id: Option<String>,
        original_head_id: Option<String>,
        base: ActuatorValues,
    ) -> Self {
        let settings = &base.settings;
        let mut state = Self {
            original_id,
            original_head_id,
            id: base.id.clone(),
            name: base.name.clone().unwrap_or_default(),
            class_name: base.class_name.clone(),
            head_id: base.head_id.clone(),
            value_type: base.value_type.clone(),
            value_type_confirmed: base.value_type_confirmed.unwrap_or(false),
            default_on_double: motion_f64_text(base.default_on_double),
            default_off_double: motion_f64_text(base.default_off_double),
            default_on_string: base.default_on_string.clone().unwrap_or_default(),
            default_off_string: base.default_off_string.clone().unwrap_or_default(),
            interlock_actuator: base.interlock_actuator.unwrap_or(false),
            driver_id: base.driver_id.clone().unwrap_or_default(),
            index: base
                .index
                .map(|value| value.to_string())
                .unwrap_or_default(),
            coordinated_before_actuate_enum: base.coordinated_before_actuate_enum.clone(),
            coordinated_after_actuate_enum: base.coordinated_after_actuate_enum.clone(),
            coordinated_before_read_enum: base.coordinated_before_read_enum.clone(),
            axis_x_id: base.axis_x_id.clone().unwrap_or_default(),
            axis_y_id: base.axis_y_id.clone().unwrap_or_default(),
            axis_z_id: base.axis_z_id.clone().unwrap_or_default(),
            axis_rotation_id: base.axis_rotation_id.clone().unwrap_or_default(),
            head_offsets: MotionLocationForm::from_option(base.head_offsets),
            safe_z: MotionLengthForm::from_option(base.safe_z),
            enabled_actuation: base.enabled_actuation.clone(),
            homed_actuation: base.homed_actuation.clone(),
            disabled_actuation: base.disabled_actuation.clone(),
            http_on_url: motion_text_value(settings.http_on_url.as_ref()),
            http_off_url: motion_text_value(settings.http_off_url.as_ref()),
            http_param_url: motion_text_value(settings.http_param_url.as_ref()),
            http_read_url: motion_text_value(settings.http_read_url.as_ref()),
            http_regex: motion_text_value(settings.http_regex.as_ref()),
            script_name: motion_text_value(settings.script_name.as_ref()),
            thermistor_a: motion_f64_text(settings.thermistor_a),
            thermistor_b: motion_f64_text(settings.thermistor_b),
            thermistor_c: motion_f64_text(settings.thermistor_c),
            thermistor_adc_max: motion_f64_text(settings.thermistor_adc_max),
            thermistor_v_ref: motion_f64_text(settings.thermistor_v_ref),
            thermistor_r1: motion_f64_text(settings.thermistor_r1),
            thermistor_r2: motion_f64_text(settings.thermistor_r2),
            thermistor_scale: motion_f64_text(settings.thermistor_scale),
            thermistor_offset: motion_f64_text(settings.thermistor_offset),
            interlock: MotionInterlockForm::from_option(settings.interlock_monitor.as_ref()),
            profiles_present: settings.actuator_profiles.is_some(),
            profiles: MotionProfilesForm::from_option(settings.actuator_profiles.as_ref()),
            base,
            error: None,
            baseline: None,
            confirm_discard: false,
        };
        state.baseline = Some(Box::new(state.normalized()));
        state
    }

    fn normalized(&self) -> Self {
        let mut state = self.clone();
        state.error = None;
        state.confirm_discard = false;
        state.baseline = None;
        state
    }

    fn is_modified(&self) -> bool {
        let current = self.normalized();
        self.baseline
            .as_deref()
            .is_some_and(|baseline| baseline != &current)
    }

    fn is_confirming_discard(&self) -> bool {
        self.confirm_discard
    }

    fn set_confirming_discard(&mut self, confirming: bool) {
        self.confirm_discard = confirming;
    }

    fn reset_class(&mut self, class_name: &str) {
        let baseline = self.baseline.take();
        let mut next = Self::new_add_for_class(class_name);
        next.original_id = self.original_id.clone();
        next.original_head_id = self.original_head_id.clone();
        next.id = std::mem::take(&mut self.id);
        next.name = std::mem::take(&mut self.name);
        next.head_id = self.head_id.clone();
        next.driver_id = std::mem::take(&mut self.driver_id);
        next.index = std::mem::take(&mut self.index);
        next.baseline = baseline;
        *self = next;
    }

    fn short_class(&self) -> &str {
        motion_short_class(&self.class_name)
    }
}

fn parse_actuator_dialog(state: &ActuatorDialogState) -> Result<ActuatorValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Actuator ID must not be empty.".to_owned());
    }
    let base = &state.base;
    let mut values = base.clone();
    values.id = id;
    values.name = motion_optional_string_value(&base.name, &state.name);
    values.class_name = state.class_name.trim().to_owned();
    values.head_id = state.head_id.clone();
    values.value_type = state.value_type.clone();
    values.value_type_confirmed =
        motion_bool_value(base.value_type_confirmed, state.value_type_confirmed, false);
    values.default_on_double = motion_parse_opt_f64("Default on double", &state.default_on_double)?;
    values.default_off_double =
        motion_parse_opt_f64("Default off double", &state.default_off_double)?;
    values.default_on_string =
        motion_optional_string_value(&base.default_on_string, &state.default_on_string);
    values.default_off_string =
        motion_optional_string_value(&base.default_off_string, &state.default_off_string);
    values.interlock_actuator =
        motion_bool_value(base.interlock_actuator, state.interlock_actuator, false);
    values.driver_id = motion_optional_string_value(&base.driver_id, &state.driver_id);
    values.index = motion_parse_opt_i32("Index", &state.index)?;
    values.coordinated_before_actuate_enum = state.coordinated_before_actuate_enum.clone();
    values.coordinated_after_actuate_enum = state.coordinated_after_actuate_enum.clone();
    values.coordinated_before_read_enum = state.coordinated_before_read_enum.clone();
    values.axis_x_id = motion_optional_string_value(&base.axis_x_id, &state.axis_x_id);
    values.axis_y_id = motion_optional_string_value(&base.axis_y_id, &state.axis_y_id);
    values.axis_z_id = motion_optional_string_value(&base.axis_z_id, &state.axis_z_id);
    values.axis_rotation_id =
        motion_optional_string_value(&base.axis_rotation_id, &state.axis_rotation_id);
    values.head_offsets = state.head_offsets.to_option("Head offsets")?;
    values.safe_z = state.safe_z.to_option("Safe Z")?;
    values.enabled_actuation = state.enabled_actuation.clone();
    values.homed_actuation = state.homed_actuation.clone();
    values.disabled_actuation = state.disabled_actuation.clone();
    let settings = &base.settings;
    values.settings.http_on_url =
        motion_optional_string_value(&settings.http_on_url, &state.http_on_url);
    values.settings.http_off_url =
        motion_optional_string_value(&settings.http_off_url, &state.http_off_url);
    values.settings.http_param_url =
        motion_optional_string_value(&settings.http_param_url, &state.http_param_url);
    values.settings.http_read_url =
        motion_optional_string_value(&settings.http_read_url, &state.http_read_url);
    values.settings.http_regex =
        motion_optional_string_value(&settings.http_regex, &state.http_regex);
    values.settings.script_name =
        motion_optional_string_value(&settings.script_name, &state.script_name);
    values.settings.thermistor_a = motion_parse_opt_f64("Thermistor A", &state.thermistor_a)?;
    values.settings.thermistor_b = motion_parse_opt_f64("Thermistor B", &state.thermistor_b)?;
    values.settings.thermistor_c = motion_parse_opt_f64("Thermistor C", &state.thermistor_c)?;
    values.settings.thermistor_adc_max =
        motion_parse_opt_f64("Thermistor ADC max", &state.thermistor_adc_max)?;
    values.settings.thermistor_v_ref =
        motion_parse_opt_f64("Thermistor V ref", &state.thermistor_v_ref)?;
    values.settings.thermistor_r1 = motion_parse_opt_f64("Thermistor R1", &state.thermistor_r1)?;
    values.settings.thermistor_r2 = motion_parse_opt_f64("Thermistor R2", &state.thermistor_r2)?;
    values.settings.thermistor_scale =
        motion_parse_opt_f64("Thermistor scale", &state.thermistor_scale)?;
    values.settings.thermistor_offset =
        motion_parse_opt_f64("Thermistor offset", &state.thermistor_offset)?;
    values.settings.interlock_monitor = state
        .interlock
        .to_value(settings.interlock_monitor.as_ref())?;
    values.settings.actuator_profiles = if state.profiles_present {
        Some(state.profiles.to_value())
    } else {
        None
    };
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

#[derive(Clone, Debug, PartialEq)]
struct SignalerDialogState {
    original_id: Option<String>,
    id: String,
    name: String,
    class_name: String,
    actuator_id: String,
    job_state: Option<String>,
    enable_error_sound: bool,
    enable_finished_sound: bool,
    base: SignalerValues,
    error: Option<String>,
    baseline: Option<Box<SignalerDialogState>>,
    confirm_discard: bool,
}

impl SignalerDialogState {
    fn new_add() -> Self {
        Self::new_add_for_class(DEFAULT_MOTION_SIGNALER_CLASS)
    }

    fn new_add_for_class(class_name: &str) -> Self {
        let values = SignalerValues::default_for_class("", class_name);
        Self::from_parts(None, values)
    }

    fn new_edit(values: &SignalerValues) -> Self {
        Self::from_parts(Some(values.id.clone()), values.clone())
    }

    fn from_parts(original_id: Option<String>, base: SignalerValues) -> Self {
        let mut state = Self {
            original_id,
            id: base.id.clone(),
            name: base.name.clone().unwrap_or_default(),
            class_name: base.class_name.clone(),
            actuator_id: base.actuator_id.clone().unwrap_or_default(),
            job_state: base.job_state.clone(),
            enable_error_sound: base.enable_error_sound.unwrap_or(false),
            enable_finished_sound: base.enable_finished_sound.unwrap_or(false),
            base,
            error: None,
            baseline: None,
            confirm_discard: false,
        };
        state.baseline = Some(Box::new(state.normalized()));
        state
    }

    fn normalized(&self) -> Self {
        let mut state = self.clone();
        state.error = None;
        state.confirm_discard = false;
        state.baseline = None;
        state
    }

    fn is_modified(&self) -> bool {
        let current = self.normalized();
        self.baseline
            .as_deref()
            .is_some_and(|baseline| baseline != &current)
    }

    fn is_confirming_discard(&self) -> bool {
        self.confirm_discard
    }

    fn set_confirming_discard(&mut self, confirming: bool) {
        self.confirm_discard = confirming;
    }

    fn reset_class(&mut self, class_name: &str) {
        let baseline = self.baseline.take();
        let mut next = Self::new_add_for_class(class_name);
        next.original_id = self.original_id.clone();
        next.id = std::mem::take(&mut self.id);
        next.name = std::mem::take(&mut self.name);
        next.baseline = baseline;
        *self = next;
    }

    fn short_class(&self) -> &str {
        motion_short_class(&self.class_name)
    }
}

fn parse_signaler_dialog(state: &SignalerDialogState) -> Result<SignalerValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Signaler ID must not be empty.".to_owned());
    }
    let base = &state.base;
    let mut values = base.clone();
    values.id = id;
    values.name = motion_optional_string_value(&base.name, &state.name);
    values.class_name = state.class_name.trim().to_owned();
    match state.short_class() {
        "ActuatorSignaler" => {
            values.actuator_id =
                motion_optional_string_value(&base.actuator_id, &state.actuator_id);
            values.job_state = state.job_state.clone();
        }
        "SoundSignaler" | "Neoden4Signaler" => {
            values.enable_error_sound =
                motion_bool_value(base.enable_error_sound, state.enable_error_sound, false);
            values.enable_finished_sound = motion_bool_value(
                base.enable_finished_sound,
                state.enable_finished_sound,
                false,
            );
        }
        _ => {}
    }
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MotionKind {
    Driver,
    Actuator,
    Signaler,
}

impl MotionKind {
    fn label(self) -> &'static str {
        match self {
            Self::Driver => "driver",
            Self::Actuator => "actuator",
            Self::Signaler => "signaler",
        }
    }

    fn window_key(self) -> &'static str {
        match self {
            Self::Driver => "machine_motion_driver_window",
            Self::Actuator => "machine_motion_actuator_window",
            Self::Signaler => "machine_motion_signaler_window",
        }
    }
}

#[derive(Clone, Debug)]
struct MotionDeleteState {
    kind: MotionKind,
    id: String,
    error: Option<String>,
}

impl MotionDeleteState {
    fn new(kind: MotionKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
enum MotionDialog {
    DriverEdit(Box<DriverDialogState>),
    DriverDelete(MotionDeleteState),
    ActuatorEdit(Box<ActuatorDialogState>),
    ActuatorDelete(MotionDeleteState),
    SignalerEdit(Box<SignalerDialogState>),
    SignalerDelete(MotionDeleteState),
}

impl MotionDialog {
    fn title(&self) -> String {
        match self {
            Self::DriverEdit(state) if state.original_id.is_some() => "Edit driver",
            Self::DriverEdit(_) => "Add driver",
            Self::DriverDelete(_) => "Delete driver",
            Self::ActuatorEdit(state) if state.original_id.is_some() => "Edit actuator",
            Self::ActuatorEdit(_) => "Add actuator",
            Self::ActuatorDelete(_) => "Delete actuator",
            Self::SignalerEdit(state) if state.original_id.is_some() => "Edit signaler",
            Self::SignalerEdit(_) => "Add signaler",
            Self::SignalerDelete(_) => "Delete signaler",
        }
        .to_owned()
    }

    fn window_key(&self) -> &'static str {
        match self {
            Self::DriverEdit(_) | Self::DriverDelete(_) => MotionKind::Driver.window_key(),
            Self::ActuatorEdit(_) | Self::ActuatorDelete(_) => MotionKind::Actuator.window_key(),
            Self::SignalerEdit(_) | Self::SignalerDelete(_) => MotionKind::Signaler.window_key(),
        }
    }

    fn is_delete(&self) -> bool {
        matches!(
            self,
            Self::DriverDelete(_) | Self::ActuatorDelete(_) | Self::SignalerDelete(_)
        )
    }

    fn preferred_width(&self) -> f32 {
        match self {
            Self::DriverEdit(_) => 580.0,
            Self::ActuatorEdit(_) | Self::SignalerEdit(_) => 560.0,
            Self::DriverDelete(_) | Self::ActuatorDelete(_) => 520.0,
            Self::SignalerDelete(_) => 480.0,
        }
    }

    fn submit_label(&self) -> &'static str {
        match self {
            Self::DriverEdit(state) if state.original_id.is_some() => "Save",
            Self::DriverEdit(_) => "Add driver",
            Self::DriverDelete(_) => "Delete driver",
            Self::ActuatorEdit(state) if state.original_id.is_some() => "Save",
            Self::ActuatorEdit(_) => "Add actuator",
            Self::ActuatorDelete(_) => "Delete actuator",
            Self::SignalerEdit(state) if state.original_id.is_some() => "Save",
            Self::SignalerEdit(_) => "Add signaler",
            Self::SignalerDelete(_) => "Delete signaler",
        }
    }

    fn is_adding(&self) -> bool {
        matches!(self, Self::DriverEdit(state) if state.original_id.is_none())
            || matches!(self, Self::ActuatorEdit(state) if state.original_id.is_none())
            || matches!(self, Self::SignalerEdit(state) if state.original_id.is_none())
    }

    fn is_modified(&self) -> bool {
        match self {
            Self::DriverEdit(state) => state.is_modified(),
            Self::ActuatorEdit(state) => state.is_modified(),
            Self::SignalerEdit(state) => state.is_modified(),
            Self::DriverDelete(_) | Self::ActuatorDelete(_) | Self::SignalerDelete(_) => false,
        }
    }

    fn is_confirming_discard(&self) -> bool {
        match self {
            Self::DriverEdit(state) => state.is_confirming_discard(),
            Self::ActuatorEdit(state) => state.is_confirming_discard(),
            Self::SignalerEdit(state) => state.is_confirming_discard(),
            Self::DriverDelete(_) | Self::ActuatorDelete(_) | Self::SignalerDelete(_) => false,
        }
    }

    fn set_confirming_discard(&mut self, confirming: bool) {
        match self {
            Self::DriverEdit(state) => state.set_confirming_discard(confirming),
            Self::ActuatorEdit(state) => state.set_confirming_discard(confirming),
            Self::SignalerEdit(state) => state.set_confirming_discard(confirming),
            Self::DriverDelete(_) | Self::ActuatorDelete(_) | Self::SignalerDelete(_) => {}
        }
    }

    /// Handle Cancel, Close, Escape or a backdrop click.
    ///
    /// Returns true when the dialog must close immediately. A modified edit
    /// dialog first opens the discard prompt; another dismiss request only
    /// clears the prompt and keeps the edits.
    fn request_dismiss(&mut self) -> bool {
        if !self.is_modified() {
            return true;
        }
        if self.is_confirming_discard() {
            self.set_confirming_discard(false);
            return false;
        }
        self.set_confirming_discard(true);
        false
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::DriverEdit(state) => state.error.as_deref(),
            Self::DriverDelete(state) => state.error.as_deref(),
            Self::ActuatorEdit(state) => state.error.as_deref(),
            Self::ActuatorDelete(state) => state.error.as_deref(),
            Self::SignalerEdit(state) => state.error.as_deref(),
            Self::SignalerDelete(state) => state.error.as_deref(),
        }
    }

    fn set_error(&mut self, error: String) {
        match self {
            Self::DriverEdit(state) => state.error = Some(error),
            Self::DriverDelete(state) => state.error = Some(error),
            Self::ActuatorEdit(state) => state.error = Some(error),
            Self::ActuatorDelete(state) => state.error = Some(error),
            Self::SignalerEdit(state) => state.error = Some(error),
            Self::SignalerDelete(state) => state.error = Some(error),
        }
    }

    fn clear_error(&mut self) {
        match self {
            Self::DriverEdit(state) => state.error = None,
            Self::DriverDelete(state) => state.error = None,
            Self::ActuatorEdit(state) => state.error = None,
            Self::ActuatorDelete(state) => state.error = None,
            Self::SignalerEdit(state) => state.error = None,
            Self::SignalerDelete(state) => state.error = None,
        }
    }
}

fn machine_dialog_id() -> egui::Id {
    egui::Id::new(MACHINE_DIALOG_KEY)
}

fn set_machine_dialog(ui: &egui::Ui, dialog: MotionDialog) {
    let generation_id = egui::Id::new(MACHINE_DIALOG_GENERATION_KEY);
    ui.data_mut(|data| {
        let next = data
            .get_temp::<u64>(generation_id)
            .unwrap_or(0)
            .wrapping_add(1);
        data.insert_temp(generation_id, next);
        data.insert_temp(machine_dialog_id(), dialog);
    });
}

pub(super) fn close_machine_motion_dialog(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<MotionDialog>(machine_dialog_id());
    });
}

/// Close the motion dialog after switching away from the Machine Setup tab.
pub(super) fn close_machine_motion_dialog_if_machine_setup_hidden(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    let visible = ctx.data(|data| {
        data.get_temp::<u64>(egui::Id::new(MACHINE_SETUP_VISIBLE_FRAME_KEY)) == Some(pass)
    });
    let has_dialog = ctx.data(|data| data.get_temp::<MotionDialog>(machine_dialog_id()).is_some());
    if has_dialog && !visible {
        close_machine_motion_dialog(ctx);
    }
}

fn apply_machine_motion_dialog_to_file(
    machine_path: &Path,
    dialog: &mut MotionDialog,
) -> Result<Option<(&'static str, String)>, String> {
    let save_error = |error: anyhow::Error| format!("Saving machine.xml:\n{error:#}");
    match dialog {
        MotionDialog::DriverEdit(state) => {
            let values = parse_driver_dialog(state)?;
            if state.original_id.is_none() {
                add_driver(machine_path, &values).map_err(save_error)?;
            } else {
                update_driver(machine_path, &values).map_err(save_error)?;
            }
            Ok(Some((MOTION_DRIVER_SELECTION_KEY, values.id)))
        }
        MotionDialog::DriverDelete(state) => {
            let id = state.id.trim().to_owned();
            if id.is_empty() {
                return Err("No driver is selected.".to_owned());
            }
            remove_driver(machine_path, &id).map_err(save_error)?;
            Ok(None)
        }
        MotionDialog::ActuatorEdit(state) => {
            let values = parse_actuator_dialog(state)?;
            if state.original_id.is_none() {
                add_actuator(machine_path, &values).map_err(save_error)?;
            } else {
                update_actuator(machine_path, &values).map_err(save_error)?;
            }
            Ok(Some((MOTION_ACTUATOR_SELECTION_KEY, values.id)))
        }
        MotionDialog::ActuatorDelete(state) => {
            let id = state.id.trim().to_owned();
            if id.is_empty() {
                return Err("No actuator is selected.".to_owned());
            }
            remove_actuator(machine_path, &id).map_err(save_error)?;
            Ok(None)
        }
        MotionDialog::SignalerEdit(state) => {
            let values = parse_signaler_dialog(state)?;
            if state.original_id.is_none() {
                add_signaler(machine_path, &values).map_err(save_error)?;
            } else {
                update_signaler(machine_path, &values).map_err(save_error)?;
            }
            Ok(Some((MOTION_SIGNALER_SELECTION_KEY, values.id)))
        }
        MotionDialog::SignalerDelete(state) => {
            let id = state.id.trim().to_owned();
            if id.is_empty() {
                return Err("No signaler is selected.".to_owned());
            }
            remove_signaler(machine_path, &id).map_err(save_error)?;
            Ok(None)
        }
    }
}

impl Desktop {
    fn apply_machine_motion_dialog(
        &mut self,
        dialog: &mut MotionDialog,
    ) -> Result<Option<(&'static str, String)>, String> {
        let directory = self
            .config_directory
            .clone()
            .ok_or_else(|| "No configuration folder is loaded.".to_owned())?;
        let machine_path = directory.join("machine.xml");
        let adding = dialog.is_adding();
        let selection = apply_machine_motion_dialog_to_file(&machine_path, dialog)?;
        if adding {
            if let Some((key, _)) = &selection {
                self.ui.panels.search_mut(key).clear();
            }
        }
        match self.session.load_configuration(&directory) {
            Ok(()) => Ok(selection),
            Err(error) => {
                self.session.error = Some(format!(
                    "Configuration was saved, but reloading {}\n{error:#}",
                    directory.display()
                ));
                Ok(None)
            }
        }
    }

    fn show_machine_motion_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = ctx.data(|data| data.get_temp::<MotionDialog>(machine_dialog_id()))
        else {
            return;
        };
        let frame_key = egui::Id::new(MACHINE_DIALOG_FRAME_KEY);
        let pass = ctx.cumulative_pass_nr();
        if ctx.data(|data| data.get_temp::<u64>(frame_key)) == Some(pass) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_key, pass));
        let (head_ids, driver_ids, actuator_ids) = self
            .session
            .configuration
            .as_ref()
            .map(|configuration| {
                let machine_path = configuration.machine_xml_path();
                let mut head_ids: Vec<String> = sorted_reference_heads(configuration)
                    .into_iter()
                    .map(|head| head.id.clone())
                    .collect();
                let mut driver_ids: Vec<String> = driver_values_file(&machine_path)
                    .map(|values| values.into_iter().map(|value| value.id).collect())
                    .unwrap_or_default();
                let mut actuator_ids: Vec<String> = actuator_values_file(&machine_path)
                    .map(|values| values.into_iter().map(|value| value.id).collect())
                    .unwrap_or_default();
                head_ids.sort_unstable();
                driver_ids.sort_unstable();
                actuator_ids.sort_unstable();
                (head_ids, driver_ids, actuator_ids)
            })
            .unwrap_or_default();
        if dialog.error().is_some()
            && ctx.input(|input| {
                input.pointer.any_pressed()
                    || input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }
                        )
                    })
            })
        {
            dialog.clear_error();
        }
        let generation = ctx
            .data(|data| data.get_temp::<u64>(egui::Id::new(MACHINE_DIALOG_GENERATION_KEY)))
            .unwrap_or(0);
        let title = dialog.title();
        let submit_label = dialog.submit_label();
        let window_key = dialog.window_key();
        let dialog_width = dialog.preferred_width();
        let screen_height = ctx.screen_rect().height();
        let max_scroll_height = (screen_height - 230.0).clamp(120.0, 580.0);
        let mut submit = false;
        let mut cancel = false;
        let mut close = false;
        let mut discard = false;
        let mut keep_editing = false;
        let modified = dialog.is_modified();
        let confirming = dialog.is_confirming_discard();
        let style = ctx.style();
        // Edit dialogs keep their area and Grid state across openings, so reopening
        // does not replay egui's first-pass sizing (which clips wrapped rows for a frame).
        // The generation still resets scroll offsets below.
        let modal_id = if dialog.is_delete() {
            egui::Id::new((window_key, "delete", generation))
        } else {
            egui::Id::new((window_key, "edit"))
        };
        // egui's default area size (600x400) clips the scroll area during the first
        // sizing pass, which makes the Grid open with a visibly compressed layout.
        let modal_area = egui::Modal::default_area(modal_id)
            .default_size([dialog_width + 64.0, max_scroll_height + 160.0]);
        let modal = egui::Modal::new(modal_id)
            .area(modal_area)
            .frame(egui::Frame::popup(style.as_ref()))
            .show(ctx, |ui| {
                ui.set_width(dialog_width);
                ui.horizontal(|ui| {
                    ui.heading(title);
                    if modified {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("Modified").small().strong().color(AMBER),
                            )
                            .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(
                            "Unsaved changes. Save to keep them, or confirm before discarding.",
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Close")
                            .on_hover_text("Close dialog (Esc)")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.separator();
                ui.add_enabled_ui(!confirming, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("machine_motion_dialog_scroll", generation))
                        .auto_shrink([false, true])
                        .max_height(max_scroll_height)
                        .show(ui, |ui| match &mut dialog {
                            MotionDialog::DriverEdit(state) => driver_dialog_form(ui, state),
                            MotionDialog::DriverDelete(state) => motion_delete_body(
                                ui,
                                state,
                                "Only the driver entry is removed. Comments, other drivers and unrelated machine.xml markup stay unchanged. Drivers referenced by axes or actuators cannot be removed.",
                            ),
                            MotionDialog::ActuatorEdit(state) => {
                                actuator_dialog_form(ui, state, &head_ids, &driver_ids)
                            }
                            MotionDialog::ActuatorDelete(state) => motion_delete_body(
                                ui,
                                state,
                                "Only the actuator entry is removed. Comments, other actuators and unrelated machine.xml markup stay unchanged. Actuators referenced by nozzles, feeders, cameras, signalers, interlocks or profiles cannot be removed.",
                            ),
                            MotionDialog::SignalerEdit(state) => {
                                signaler_dialog_form(ui, state, &actuator_ids)
                            }
                            MotionDialog::SignalerDelete(state) => motion_delete_body(
                                ui,
                                state,
                                "Only the signaler entry is removed. Comments, unknown signaler classes and other machine.xml markup stay unchanged.",
                            ),
                        });
                });
                if let Some(error) = dialog.error() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt(("machine_motion_dialog_error", generation))
                        .auto_shrink([false, true])
                        .max_height(64.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(wrap_value(error)).color(AMBER))
                                    .wrap_mode(egui::TextWrapMode::Wrap),
                            );
                        });
                }
                ui.add_space(8.0);
                if confirming {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Discard unsaved changes?").color(AMBER));
                        if ui
                            .button("Discard changes")
                            .on_hover_text("Close without saving")
                            .clicked()
                        {
                            discard = true;
                        }
                        if ui.button("Keep editing").clicked() {
                            keep_editing = true;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        if ui.button(submit_label).clicked() {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                }
            });
        if discard {
            close_machine_motion_dialog(ctx);
            return;
        }
        if keep_editing {
            dialog.set_confirming_discard(false);
            ctx.data_mut(|data| data.insert_temp(machine_dialog_id(), dialog));
            return;
        }
        if cancel || close || modal.should_close() {
            if dialog.request_dismiss() {
                close_machine_motion_dialog(ctx);
            } else {
                ctx.data_mut(|data| data.insert_temp(machine_dialog_id(), dialog));
            }
            return;
        }
        if submit {
            match self.apply_machine_motion_dialog(&mut dialog) {
                Ok(selection) => {
                    close_machine_motion_dialog(ctx);
                    if let Some((key, id)) = selection {
                        self.ui.panels.select(key, id);
                    }
                }
                Err(error) => {
                    dialog.set_error(error);
                    ctx.data_mut(|data| data.insert_temp(machine_dialog_id(), dialog));
                }
            }
        } else {
            ctx.data_mut(|data| data.insert_temp(machine_dialog_id(), dialog));
        }
    }
}

fn motion_delete_body(ui: &mut egui::Ui, state: &MotionDeleteState, note: &str) {
    ui.add(
        egui::Label::new(wrap_value(&format!(
            "Delete {} {:?} from machine.xml?",
            state.kind.label(),
            state.id
        )))
        .wrap_mode(egui::TextWrapMode::Wrap),
    );
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(RichText::new(note).small().color(MUTED))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
}

/// Width of a 360 px text field plus egui's default 4 px horizontal TextEdit margin on both sides.
const MOTION_FORM_FIELD_COLUMN_WIDTH: f32 = 368.0;

/// Add a wrapped label in the field column of a motion form Grid.
///
/// egui measures the last Grid column with the minimum cell width on its first
/// pass. Without a fixed cell width, long class names and firmware text wrap
/// into many narrow lines during the modal's hidden sizing pass and change row
/// heights again on the first visible frame. Reserving the final field column
/// width keeps the measured row heights stable from the first pass on.
fn motion_wrapped_cell(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(MOTION_FORM_FIELD_COLUMN_WIDTH, ui.spacing().interact_size.y),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(MOTION_FORM_FIELD_COLUMN_WIDTH);
            ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Wrap))
        },
    )
    .inner
}

fn motion_text_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(360.0)
            .hint_text(hint),
    );
    ui.end_row();
}

fn motion_check_row(ui: &mut egui::Ui, label: &str, value: &mut bool, hint: &str) {
    ui.label(label);
    ui.checkbox(value, hint);
    ui.end_row();
}

fn motion_choice_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<String>,
    choices: &[&str],
    id: &str,
) {
    ui.label(label);
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_deref().unwrap_or("(unset)"))
        .width(260.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "(unset)");
            for choice in choices {
                ui.selectable_value(value, Some((*choice).to_owned()), *choice);
            }
        });
    ui.end_row();
}

fn motion_units_combo(ui: &mut egui::Ui, units_index: &mut usize, id: &str) {
    let selected = MOTION_UNITS
        .get(*units_index)
        .copied()
        .unwrap_or(LengthUnit::Millimeters);
    egui::ComboBox::from_id_salt(id)
        .selected_text(motion_units_label(selected))
        .width(170.0)
        .show_ui(ui, |ui| {
            for (index, unit) in MOTION_UNITS.iter().enumerate() {
                ui.selectable_value(units_index, index, motion_units_label(*unit));
            }
        });
}

fn motion_optional_units_combo(ui: &mut egui::Ui, value: &mut Option<LengthUnit>, id: &str) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.map(motion_units_label).unwrap_or("(unset)"))
        .width(170.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "(unset)");
            for unit in MOTION_UNITS {
                ui.selectable_value(value, Some(unit), motion_units_label(unit));
            }
        });
}

fn motion_length_row(ui: &mut egui::Ui, label: &str, value: &mut MotionLengthForm, units_id: &str) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.checkbox(&mut value.present, "Set");
        if value.present {
            ui.add(egui::TextEdit::singleline(&mut value.value).desired_width(110.0));
            motion_units_combo(ui, &mut value.units, units_id);
        }
    });
    ui.end_row();
}

fn motion_location_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut MotionLocationForm,
    units_id: &str,
) {
    ui.label(label);
    ui.checkbox(&mut value.present, "Set");
    ui.end_row();
    if value.present {
        ui.label("");
        ui.horizontal(|ui| {
            // Keep X/Y/Z/R on one line inside the 360 px field column.
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label("X");
            ui.add(egui::TextEdit::singleline(&mut value.x).desired_width(64.0));
            ui.label("Y");
            ui.add(egui::TextEdit::singleline(&mut value.y).desired_width(64.0));
            ui.label("Z");
            ui.add(egui::TextEdit::singleline(&mut value.z).desired_width(64.0));
            ui.label("R");
            ui.add(egui::TextEdit::singleline(&mut value.rotation).desired_width(64.0));
        });
        ui.end_row();
        ui.label("Units");
        motion_units_combo(ui, &mut value.units, units_id);
        ui.end_row();
    }
}

fn motion_grid_heading(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).strong());
    ui.label("");
    ui.end_row();
}

fn driver_dialog_form(ui: &mut egui::Ui, state: &mut DriverDialogState) {
    egui::Grid::new("machine_driver_grid")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("ID");
            if let Some(id) = &state.original_id {
                motion_wrapped_cell(ui, RichText::new(wrap_value(id)).strong());
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.id)
                        .desired_width(360.0)
                        .hint_text("Required unique driver ID"),
                );
            }
            ui.end_row();
            motion_text_row(ui, "Name", &mut state.name, "Optional display name");
            ui.label("Class");
            if state.original_id.is_some() {
                motion_wrapped_cell(ui, wrap_value(motion_short_class(&state.class_name)));
            } else {
                let mut chosen: Option<&'static str> = None;
                egui::ComboBox::from_id_salt("machine_driver_class_pick")
                    .selected_text(motion_short_class(&state.class_name))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        for (label, class) in MOTION_DRIVER_CLASSES {
                            if ui
                                .selectable_label(state.class_name == class, label)
                                .clicked()
                            {
                                chosen = Some(class);
                            }
                        }
                    });
                if let Some(class) = chosen {
                    if class != state.class_name {
                        state.reset_class(class);
                    }
                }
            }
            ui.end_row();
            ui.label("Class name");
            if state.original_id.is_some() {
                motion_wrapped_cell(ui, RichText::new(wrap_value(&state.class_name)).monospace());
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.class_name)
                        .desired_width(360.0)
                        .hint_text("Fully-qualified driver class"),
                );
            }
            ui.end_row();
            motion_choice_row(
                ui,
                "Motion control type",
                &mut state.motion_control_type,
                &MOTION_CONTROL_TYPES,
                "machine_driver_motion_control",
            );
            motion_choice_row(
                ui,
                "Communications",
                &mut state.communications,
                &MOTION_DRIVER_COMMUNICATIONS,
                "machine_driver_communications",
            );
            ui.label("Units");
            motion_optional_units_combo(ui, &mut state.units, "machine_driver_units");
            ui.end_row();
            motion_text_row(
                ui,
                "Max feed rate",
                &mut state.max_feed_rate,
                "0 = unlimited",
            );
            motion_text_row(ui, "Timeout (ms)", &mut state.timeout_ms, "");
            motion_text_row(ui, "Connect wait (ms)", &mut state.connect_wait_ms, "");
            motion_text_row(ui, "Dollar wait (ms)", &mut state.dollar_wait_ms, "");
            motion_text_row(
                ui,
                "Infinity timeout (ms)",
                &mut state.infinity_timeout_ms,
                "",
            );
            motion_check_row(
                ui,
                "Connection keep-alive",
                &mut state.connection_keep_alive,
                "Keep connection open",
            );
            motion_check_row(
                ui,
                "Sync initial location",
                &mut state.sync_initial_location,
                "",
            );
            motion_check_row(
                ui,
                "Allow unhomed motion",
                &mut state.allow_unhomed_motion,
                "",
            );
            motion_check_row(ui, "Visual homing", &mut state.visual_homing_enabled, "");
            motion_location_row(
                ui,
                "Homing fiducial",
                &mut state.homing_fiducial_location,
                "machine_driver_homing_fiducial_units",
            );
            motion_check_row(
                ui,
                "Backslash escapes",
                &mut state.backslash_escaped_characters_enabled,
                "",
            );
            motion_check_row(ui, "Remove comments", &mut state.remove_comments, "");
            motion_check_row(ui, "Compress G-code", &mut state.compress_gcode, "");
            motion_check_row(ui, "Log G-code", &mut state.logging_gcode, "");
            motion_check_row(
                ui,
                "Supporting pre-move",
                &mut state.supporting_pre_move,
                "",
            );
            motion_check_row(
                ui,
                "Using letter variables",
                &mut state.using_letter_variables,
                "",
            );
            motion_text_row(
                ui,
                "Compression excludes",
                &mut state.compression_excludes,
                "Optional prefixes or words",
            );
            motion_text_row(
                ui,
                "NullDriver feed rate",
                &mut state.feed_rate_mm_per_minute,
                "mm/min; 0 = no delay",
            );
            motion_grid_heading(ui, "Backlash and geometry");
            motion_text_row(ui, "Backlash offset X", &mut state.backlash_offset_x, "");
            motion_text_row(ui, "Backlash offset Y", &mut state.backlash_offset_y, "");
            motion_text_row(ui, "Backlash offset Z", &mut state.backlash_offset_z, "");
            motion_text_row(ui, "Backlash offset R", &mut state.backlash_offset_r, "");
            motion_text_row(
                ui,
                "Non-squareness factor",
                &mut state.non_squareness_factor,
                "",
            );
            motion_text_row(
                ui,
                "Backlash feed rate factor",
                &mut state.backlash_feed_rate_factor,
                "",
            );
            motion_grid_heading(ui, "Serial communications");
            motion_text_row(ui, "Port name", &mut state.serial_port_name, "COM port");
            motion_text_row(ui, "Baud", &mut state.serial_baud, "");
            motion_choice_row(
                ui,
                "Flow control",
                &mut state.serial_flow_control,
                &MOTION_FLOW_CONTROL,
                "machine_driver_flow_control",
            );
            motion_choice_row(
                ui,
                "Data bits",
                &mut state.serial_data_bits,
                &MOTION_DATA_BITS,
                "machine_driver_data_bits",
            );
            motion_choice_row(
                ui,
                "Stop bits",
                &mut state.serial_stop_bits,
                &MOTION_STOP_BITS,
                "machine_driver_stop_bits",
            );
            motion_choice_row(
                ui,
                "Parity",
                &mut state.serial_parity,
                &MOTION_PARITIES,
                "machine_driver_parity",
            );
            motion_check_row(ui, "Set DTR", &mut state.serial_set_dtr, "");
            motion_check_row(ui, "Set RTS", &mut state.serial_set_rts, "");
            motion_choice_row(
                ui,
                "Serial line ending",
                &mut state.serial_line_ending,
                &MOTION_LINE_ENDINGS,
                "machine_driver_serial_line_ending",
            );
            motion_grid_heading(ui, "TCP communications");
            motion_text_row(
                ui,
                "IP address",
                &mut state.tcp_ip_address,
                "Host name or address",
            );
            motion_text_row(ui, "TCP port", &mut state.tcp_port, "");
            motion_choice_row(
                ui,
                "TCP line ending",
                &mut state.tcp_line_ending,
                &MOTION_LINE_ENDINGS,
                "machine_driver_tcp_line_ending",
            );
            motion_choice_row(
                ui,
                "Simulated line ending",
                &mut state.simulated_line_ending,
                &MOTION_LINE_ENDINGS,
                "machine_driver_simulated_line_ending",
            );
            motion_grid_heading(ui, "Async and interpolation");
            motion_text_row(
                ui,
                "Writer polling interval",
                &mut state.writer_polling_interval,
                "",
            );
            motion_text_row(
                ui,
                "Writer queue timeout",
                &mut state.writer_queue_timeout,
                "",
            );
            motion_text_row(
                ui,
                "Max commands queued",
                &mut state.max_commands_queued,
                "",
            );
            motion_check_row(
                ui,
                "Confirmation flow control",
                &mut state.confirmation_flow_control,
                "",
            );
            motion_check_row(
                ui,
                "Reported location confirmation",
                &mut state.reported_location_confirmation,
                "",
            );
            motion_text_row(
                ui,
                "Interpolation max steps",
                &mut state.interpolation_max_steps,
                "",
            );
            motion_text_row(
                ui,
                "Interpolation jerk steps",
                &mut state.interpolation_jerk_steps,
                "",
            );
            motion_text_row(
                ui,
                "Interpolation time step",
                &mut state.interpolation_time_step,
                "",
            );
            motion_text_row(
                ui,
                "Interpolation min step",
                &mut state.interpolation_min_step,
                "",
            );
            motion_length_row(
                ui,
                "Junction deviation",
                &mut state.junction_deviation,
                "machine_driver_junction_units",
            );
            motion_grid_heading(ui, "Firmware and send on change");
            motion_check_row(
                ui,
                "Send feed rate on change",
                &mut state.send_on_change_feed_rate,
                "Send FeedRate only when it changes",
            );
            motion_check_row(
                ui,
                "Send acceleration on change",
                &mut state.send_on_change_acceleration,
                "Send Acceleration only when it changes",
            );
            motion_check_row(
                ui,
                "Send jerk on change",
                &mut state.send_on_change_jerk,
                "Send Jerk only when it changes",
            );
            ui.label("Firmware configuration");
            let firmware = state
                .base
                .firmware_configuration
                .as_deref()
                .unwrap_or("Not available");
            motion_wrapped_cell(ui, RichText::new(wrap_value(firmware)).monospace())
                .on_hover_text(firmware);
            ui.end_row();
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("G-code commands").strong());
        if ui.button("Add command").clicked() {
            state.commands.push(DriverCommandForm {
                command_type: "MOVE_TO_COMMAND".to_owned(),
                mount_id: String::new(),
                lines: String::new(),
                original_lines: None,
            });
        }
    });
    let mut remove_index = None;
    for (index, command) in state.commands.iter_mut().enumerate() {
        ui.push_id(("machine_driver_command", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Type");
                    ui.add(
                        egui::TextEdit::singleline(&mut command.command_type).desired_width(220.0),
                    );
                    ui.label("Mount ID");
                    ui.add(egui::TextEdit::singleline(&mut command.mount_id).desired_width(120.0));
                    if ui.button("Remove").clicked() {
                        remove_index = Some(index);
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut command.lines)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("One command line per row"),
                );
            });
        });
    }
    if let Some(index) = remove_index {
        state.commands.remove(index);
    }
}

fn actuator_dialog_form(
    ui: &mut egui::Ui,
    state: &mut ActuatorDialogState,
    head_ids: &[String],
    driver_ids: &[String],
) {
    let short_class = state.short_class().to_owned();
    let show_http = short_class == "HttpActuator";
    let show_script = short_class == "ScriptActuator";
    let show_thermistor = short_class == "ThermistorToLinearSensorActuator";
    egui::Grid::new("machine_actuator_grid")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("ID");
            if let Some(id) = &state.original_id {
                motion_wrapped_cell(ui, RichText::new(wrap_value(id)).strong());
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.id)
                        .desired_width(360.0)
                        .hint_text("Required unique actuator ID"),
                );
            }
            ui.end_row();
            motion_text_row(ui, "Name", &mut state.name, "Optional display name");
            ui.label("Scope");
            if state.original_id.is_some() {
                let scope = state
                    .original_head_id
                    .as_deref()
                    .unwrap_or("Machine (no head)");
                motion_wrapped_cell(ui, wrap_value(scope));
            } else {
                let mut chosen: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("machine_actuator_scope")
                    .selected_text(state.head_id.as_deref().unwrap_or("Machine (no head)"))
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(state.head_id.is_none(), "Machine (no head)")
                            .clicked()
                        {
                            chosen = Some(None);
                        }
                        for head in head_ids {
                            if ui
                                .selectable_label(
                                    state.head_id.as_deref() == Some(head.as_str()),
                                    head,
                                )
                                .clicked()
                            {
                                chosen = Some(Some(head.clone()));
                            }
                        }
                    });
                if let Some(next) = chosen {
                    state.head_id = next;
                }
            }
            ui.end_row();
            ui.label("Class");
            if state.original_id.is_some() {
                motion_wrapped_cell(ui, wrap_value(motion_short_class(&state.class_name)));
            } else {
                let mut chosen_class: Option<&'static str> = None;
                egui::ComboBox::from_id_salt("machine_actuator_class_pick")
                    .selected_text(motion_short_class(&state.class_name))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        for (label, class) in MOTION_ACTUATOR_CLASSES {
                            if ui.selectable_label(state.class_name == class, label).clicked() {
                                chosen_class = Some(class);
                            }
                        }
                    });
                if let Some(class) = chosen_class {
                    if class != state.class_name {
                        state.reset_class(class);
                    }
                }
            }
            ui.end_row();
            ui.label("Class name");
            if state.original_id.is_some() {
                motion_wrapped_cell(
                    ui,
                    RichText::new(wrap_value(&state.class_name)).monospace(),
                );
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.class_name)
                        .desired_width(360.0)
                        .hint_text("Fully-qualified actuator class"),
                );
            }
            ui.end_row();
            motion_choice_row(
                ui,
                "Value type",
                &mut state.value_type,
                &MOTION_VALUE_TYPES,
                "machine_actuator_value_type",
            );
            motion_check_row(
                ui,
                "Value type confirmed",
                &mut state.value_type_confirmed,
                "",
            );
            ui.label("Driver ID");
            let mut picked_driver: Option<String> = None;
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.driver_id).desired_width(220.0),
                );
                egui::ComboBox::from_id_salt("machine_actuator_driver_pick")
                    .selected_text("Choose…")
                    .show_ui(ui, |ui| {
                        for id in driver_ids {
                            if ui
                                .selectable_label(state.driver_id == *id, id)
                                .clicked()
                            {
                                picked_driver = Some(id.clone());
                            }
                        }
                    });
            });
            if let Some(id) = picked_driver {
                state.driver_id = id;
            }
            ui.end_row();
            motion_text_row(ui, "Index", &mut state.index, "");
            motion_text_row(
                ui,
                "Default on double",
                &mut state.default_on_double,
                "",
            );
            motion_text_row(
                ui,
                "Default off double",
                &mut state.default_off_double,
                "",
            );
            motion_text_row(
                ui,
                "Default on string",
                &mut state.default_on_string,
                "",
            );
            motion_text_row(
                ui,
                "Default off string",
                &mut state.default_off_string,
                "",
            );
            motion_check_row(
                ui,
                "Interlock actuator",
                &mut state.interlock_actuator,
                "",
            );
            motion_choice_row(
                ui,
                "Before actuate",
                &mut state.coordinated_before_actuate_enum,
                &MOTION_COORDINATIONS,
                "machine_actuator_before_actuate",
            );
            motion_choice_row(
                ui,
                "After actuate",
                &mut state.coordinated_after_actuate_enum,
                &MOTION_COORDINATIONS,
                "machine_actuator_after_actuate",
            );
            motion_choice_row(
                ui,
                "Before read",
                &mut state.coordinated_before_read_enum,
                &MOTION_COORDINATIONS,
                "machine_actuator_before_read",
            );
            motion_choice_row(
                ui,
                "Enabled state",
                &mut state.enabled_actuation,
                &MOTION_MACHINE_STATES,
                "machine_actuator_enabled_state",
            );
            motion_choice_row(
                ui,
                "Homed state",
                &mut state.homed_actuation,
                &MOTION_MACHINE_STATES,
                "machine_actuator_homed_state",
            );
            motion_choice_row(
                ui,
                "Disabled state",
                &mut state.disabled_actuation,
                &MOTION_MACHINE_STATES,
                "machine_actuator_disabled_state",
            );
            motion_text_row(ui, "Axis X ID", &mut state.axis_x_id, "");
            motion_text_row(ui, "Axis Y ID", &mut state.axis_y_id, "");
            motion_text_row(ui, "Axis Z ID", &mut state.axis_z_id, "");
            motion_text_row(ui, "Axis rotation ID", &mut state.axis_rotation_id, "");
            motion_location_row(
                ui,
                "Head offsets",
                &mut state.head_offsets,
                "machine_actuator_head_offsets_units",
            );
            motion_length_row(
                ui,
                "Safe Z",
                &mut state.safe_z,
                "machine_actuator_safe_z_units",
            );
            if show_http {
                motion_grid_heading(ui, "HTTP actuator");
                motion_text_row(ui, "On URL", &mut state.http_on_url, "");
                motion_text_row(ui, "Off URL", &mut state.http_off_url, "");
                motion_text_row(ui, "Parameter URL", &mut state.http_param_url, "");
                motion_text_row(ui, "Read URL", &mut state.http_read_url, "");
                motion_text_row(ui, "Read regex", &mut state.http_regex, "Named group Value");
            }
            if show_script {
                motion_grid_heading(ui, "Script actuator");
                motion_text_row(ui, "Script name", &mut state.script_name, "");
                ui.label("");
                ui.label(
                    RichText::new(
                        "The Java scripting engine is not ported to Rust. Script actuators stay readable and are rejected at run time.",
                    )
                    .small()
                    .color(MUTED),
                );
                ui.end_row();
            }
            if show_thermistor {
                motion_grid_heading(ui, "Thermistor linearization");
                motion_text_row(ui, "A", &mut state.thermistor_a, "");
                motion_text_row(ui, "B", &mut state.thermistor_b, "");
                motion_text_row(ui, "C", &mut state.thermistor_c, "");
                motion_text_row(ui, "ADC max", &mut state.thermistor_adc_max, "");
                motion_text_row(ui, "V ref", &mut state.thermistor_v_ref, "");
                motion_text_row(ui, "R1", &mut state.thermistor_r1, "");
                motion_text_row(ui, "R2", &mut state.thermistor_r2, "");
                motion_text_row(ui, "Scale", &mut state.thermistor_scale, "");
                motion_text_row(ui, "Offset", &mut state.thermistor_offset, "");
            }
            ui.label(RichText::new("Interlock monitor").strong());
            ui.checkbox(&mut state.interlock.present, "Configure interlock monitor");
            ui.end_row();
            if state.interlock.present {
                motion_choice_row(
                    ui,
                    "Interlock type",
                    &mut state.interlock.interlock_type,
                    &MOTION_INTERLOCK_TYPES,
                    "machine_actuator_interlock_type",
                );
                motion_text_row(ui, "Interlock axis 1", &mut state.interlock.axis1, "");
                motion_text_row(ui, "Interlock axis 2", &mut state.interlock.axis2, "");
                motion_text_row(ui, "Interlock axis 3", &mut state.interlock.axis3, "");
                motion_text_row(ui, "Interlock axis 4", &mut state.interlock.axis4, "");
                motion_text_row(
                    ui,
                    "Confirmation min",
                    &mut state.interlock.good_min,
                    "",
                );
                motion_text_row(
                    ui,
                    "Confirmation max",
                    &mut state.interlock.good_max,
                    "",
                );
                motion_text_row(ui, "Pattern", &mut state.interlock.pattern, "");
                motion_check_row(
                    ui,
                    "Pattern is regex",
                    &mut state.interlock.by_regex,
                    "",
                );
                motion_text_row(
                    ui,
                    "Conditional actuator",
                    &mut state.interlock.conditional_actuator_id,
                    "",
                );
                motion_choice_row(
                    ui,
                    "Conditional state",
                    &mut state.interlock.conditional_actuator_state,
                    &MOTION_CONDITIONAL_STATES,
                    "machine_actuator_conditional_state",
                );
                motion_text_row(
                    ui,
                    "Conditional speed min (0..1)",
                    &mut state.interlock.speed_min,
                    "Fraction 0..1 (1 = 100%)",
                );
                motion_text_row(
                    ui,
                    "Conditional speed max (0..1)",
                    &mut state.interlock.speed_max,
                    "Fraction 0..1 (1 = 100%)",
                );
            }
        });
    ui.add_space(8.0);
    ui.checkbox(&mut state.profiles_present, "Configure actuator profiles");
    if state.profiles_present {
        ui.label(RichText::new("Profile values").strong());
        egui::Grid::new("machine_actuator_profile_links")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                for (index, linked) in state.profiles.linked.iter_mut().enumerate() {
                    ui.label(format!("Linked actuator {}", index + 1));
                    ui.add(
                        egui::TextEdit::singleline(linked)
                            .desired_width(240.0)
                            .hint_text("Optional actuator ID"),
                    );
                    ui.end_row();
                }
            });
        actuator_profiles_editor(ui, &mut state.profiles);
    }
}

fn actuator_profiles_editor(ui: &mut egui::Ui, profiles: &mut MotionProfilesForm) {
    let mut remove_profile = None;
    for (index, profile) in profiles.profiles.iter_mut().enumerate() {
        ui.push_id(("machine_actuator_profile", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut profile.name).desired_width(180.0));
                    ui.checkbox(&mut profile.default_on, "Default on");
                    ui.checkbox(&mut profile.default_off, "Default off");
                    if ui.button("Remove").clicked() {
                        remove_profile = Some(index);
                    }
                });
                egui::Grid::new("machine_actuator_profile_values")
                    .num_columns(4)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        for (slot, value) in profile.values.iter_mut().enumerate() {
                            ui.label(format!("Actuator {}", slot + 1));
                            ui.checkbox(&mut value.present, "Set");
                            ui.add_enabled(
                                value.present,
                                egui::TextEdit::singleline(&mut value.class_name)
                                    .desired_width(140.0)
                                    .hint_text("Java class"),
                            );
                            ui.add_enabled(
                                value.present,
                                egui::TextEdit::singleline(&mut value.value)
                                    .desired_width(140.0)
                                    .hint_text("Value"),
                            );
                            ui.end_row();
                        }
                    });
            });
        });
    }
    if let Some(index) = remove_profile {
        profiles.profiles.remove(index);
    }
    if ui.button("Add profile").clicked() {
        profiles.profiles.push(MotionProfileForm::new());
    }
}

fn signaler_dialog_form(
    ui: &mut egui::Ui,
    state: &mut SignalerDialogState,
    actuator_ids: &[String],
) {
    let short_class = state.short_class().to_owned();
    egui::Grid::new("machine_signaler_grid")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("ID");
            if let Some(id) = &state.original_id {
                motion_wrapped_cell(ui, RichText::new(wrap_value(id)).strong());
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.id)
                        .desired_width(360.0)
                        .hint_text("Required unique signaler ID"),
                );
            }
            ui.end_row();
            motion_text_row(ui, "Name", &mut state.name, "Optional display name");
            ui.label("Class");
            if state.original_id.is_some() {
                motion_wrapped_cell(ui, wrap_value(motion_short_class(&state.class_name)));
            } else {
                let mut chosen_class: Option<&'static str> = None;
                egui::ComboBox::from_id_salt("machine_signaler_class_pick")
                    .selected_text(motion_short_class(&state.class_name))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        for (label, class) in MOTION_SIGNALER_CLASSES {
                            if ui
                                .selectable_label(state.class_name == class, label)
                                .clicked()
                            {
                                chosen_class = Some(class);
                            }
                        }
                    });
                if let Some(class) = chosen_class {
                    if class != state.class_name {
                        state.reset_class(class);
                    }
                }
            }
            ui.end_row();
            ui.label("Class name");
            if state.original_id.is_some() {
                motion_wrapped_cell(ui, RichText::new(wrap_value(&state.class_name)).monospace());
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut state.class_name)
                        .desired_width(360.0)
                        .hint_text("Fully-qualified signaler class"),
                );
            }
            ui.end_row();
            match short_class.as_str() {
                "ActuatorSignaler" => {
                    ui.label("Actuator ID");
                    let mut picked: Option<String> = None;
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.actuator_id).desired_width(220.0),
                        );
                        egui::ComboBox::from_id_salt("machine_signaler_actuator_pick")
                            .selected_text("Choose…")
                            .show_ui(ui, |ui| {
                                for id in actuator_ids {
                                    if ui.selectable_label(state.actuator_id == *id, id).clicked() {
                                        picked = Some(id.clone());
                                    }
                                }
                            });
                    });
                    if let Some(id) = picked {
                        state.actuator_id = id;
                    }
                    ui.end_row();
                    motion_choice_row(
                        ui,
                        "Job state",
                        &mut state.job_state,
                        &MOTION_JOB_STATES,
                        "machine_signaler_job_state",
                    );
                }
                "SoundSignaler" | "Neoden4Signaler" => {
                    motion_check_row(ui, "Error sound", &mut state.enable_error_sound, "");
                    motion_check_row(ui, "Finished sound", &mut state.enable_finished_sound, "");
                }
                _ => {
                    ui.label("Class fields");
                    ui.label(
                        RichText::new(
                            "Saved fields of this signaler class are preserved unchanged.",
                        )
                        .small()
                        .color(MUTED),
                    );
                    ui.end_row();
                }
            }
        });
}

fn show_signalers(
    ui: &mut egui::Ui,
    configuration: &Configuration,
    query: &str,
    panels: &mut PanelState,
    table_height: f32,
) {
    let saved = signaler_values_file(configuration.machine_xml_path());
    let mut values = saved.as_ref().ok().cloned().unwrap_or_default();
    values.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    let rows: Vec<ComponentRow> = values
        .iter()
        .map(|value| {
            let name = value.name.as_deref().unwrap_or("-");
            let summary = match motion_short_class(&value.class_name) {
                "ActuatorSignaler" => format!(
                    "actuator {}; job state {}",
                    value.actuator_id.as_deref().unwrap_or("-"),
                    value.job_state.as_deref().unwrap_or("-")
                ),
                "SoundSignaler" | "Neoden4Signaler" => format!(
                    "error sound {}; finished sound {}",
                    if value.enable_error_sound.unwrap_or(false) {
                        "on"
                    } else {
                        "off"
                    },
                    if value.enable_finished_sound.unwrap_or(false) {
                        "on"
                    } else {
                        "off"
                    }
                ),
                _ => "preserved read-only".to_owned(),
            };
            ComponentRow::new(
                value.id.clone(),
                reference_cells(&value.id, name, &summary),
                vec![
                    ("ID", value.id.clone()),
                    ("Name", name.to_owned()),
                    ("Class", value.class_name.clone()),
                    ("Settings", summary),
                ],
            )
        })
        .collect();
    let selected = selected_visible_key(&rows, query, panels, MOTION_SIGNALER_SELECTION_KEY)
        .map(str::to_owned);
    let selected_values = selected
        .as_deref()
        .and_then(|id| values.iter().find(|value| value.id == id));
    let is_supported = |value: &SignalerValues| {
        matches!(
            motion_short_class(&value.class_name),
            "ActuatorSignaler" | "SoundSignaler" | "Neoden4Signaler"
        )
    };
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add signaler…").clicked() {
            set_machine_dialog(
                ui,
                MotionDialog::SignalerEdit(Box::new(SignalerDialogState::new_add())),
            );
        }
        let supported = selected_values.is_some_and(is_supported);
        let edit = ui.add_enabled(supported, egui::Button::new("Edit signaler…"));
        if edit.clicked() {
            if let Some(value) = selected_values.filter(|value| is_supported(value)) {
                set_machine_dialog(
                    ui,
                    MotionDialog::SignalerEdit(Box::new(SignalerDialogState::new_edit(value))),
                );
            }
        }
        let delete = ui.add_enabled(supported, egui::Button::new("Delete signaler…"));
        if delete.clicked() {
            if let Some(id) = &selected {
                set_machine_dialog(
                    ui,
                    MotionDialog::SignalerDelete(MotionDeleteState::new(
                        MotionKind::Signaler,
                        id.clone(),
                    )),
                );
            }
        }
    });
    if let Some(value) = selected_values {
        if !is_supported(value) {
            ui.small(
                "Unsupported signaler classes are preserved unchanged and cannot be edited here.",
            );
        }
    }
    if let Err(error) = &saved {
        validation_warning(ui, &format!("Reading saved signalers failed: {error:#}"));
    }
    show_component_section(
        ui,
        "Signalers",
        "No signalers are configured.",
        "signaler",
        &reference_columns(),
        rows,
        query,
        "structure_signalers",
        MOTION_SIGNALER_SELECTION_KEY,
        panels,
        table_height,
        |_, _, _| {},
    );
}

fn show_motion_planner(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.add_space(8.0);
    ui.label(RichText::new("Motion planner").strong());
    match MotionPlannerConfig::load(configuration.machine_xml_path()) {
        Ok(config) => {
            detail_form(
                ui,
                "machine_motion_planner",
                &format_motion_planner_fields(&config),
            );
            for warning in motion_planner_warnings(&config) {
                validation_warning(ui, &warning);
            }
            ui.label(
                RichText::new(
                    "The saved motion planner is shown read-only until a planner edit backend exists. Its legacy XML class name is preserved.",
                )
                .small()
                .color(MUTED),
            );
        }
        Err(error) => {
            validation_warning(ui, &format!("Reading motion planner failed: {error:#}"));
        }
    }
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
    fn filtered_selection_skips_hidden_rows() {
        let rows = vec![
            ComponentRow::new("D1", vec!["Main".to_owned()], vec![]),
            ComponentRow::new("D2", vec!["Spare".to_owned()], vec![]),
        ];
        let mut panels = PanelState::default();
        panels.select("selection", "D1");
        assert_eq!(
            selected_visible_key(&rows, "spare", &panels, "selection"),
            Some("D2")
        );
        assert_eq!(
            selected_visible_key(&rows, "main", &panels, "selection"),
            Some("D1")
        );
        assert_eq!(
            selected_visible_key(&rows, "missing", &panels, "selection"),
            None
        );
        let empty = PanelState::default();
        assert_eq!(
            selected_visible_key(&rows, "spare", &empty, "selection"),
            Some("D2")
        );
    }

    #[test]
    fn motion_dialog_widths_and_error_state_are_bounded() {
        let mut driver = MotionDialog::DriverEdit(Box::new(DriverDialogState::new_add()));
        assert_eq!(driver.preferred_width(), 580.0);
        assert!(!driver.is_delete());
        driver.set_error("bad value".to_owned());
        assert_eq!(driver.error(), Some("bad value"));
        driver.clear_error();
        assert_eq!(driver.error(), None);
        let delete = MotionDialog::DriverDelete(MotionDeleteState::new(MotionKind::Driver, "D1"));
        assert!(delete.is_delete());
        assert_eq!(delete.preferred_width(), 520.0);
    }

    #[test]
    fn motion_dialog_closes_when_machine_setup_is_not_visible() {
        let ctx = egui::Context::default();
        let new_dialog = || MotionDialog::DriverEdit(Box::new(DriverDialogState::new_add()));

        let _ = ctx.run(Default::default(), |ctx| {
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::new(MACHINE_SETUP_VISIBLE_FRAME_KEY), pass);
                data.insert_temp(machine_dialog_id(), new_dialog());
            });
            close_machine_motion_dialog_if_machine_setup_hidden(ctx);
            assert!(
                ctx.data(|data| data.get_temp::<MotionDialog>(machine_dialog_id()).is_some()),
                "visible Machine Setup must keep its open dialog"
            );
        });

        let _ = ctx.run(Default::default(), |ctx| {
            close_machine_motion_dialog_if_machine_setup_hidden(ctx);
            assert!(
                ctx.data(|data| data.get_temp::<MotionDialog>(machine_dialog_id()).is_none()),
                "switching away must close the dialog"
            );
        });

        let _ = ctx.run(Default::default(), |ctx| {
            ctx.data_mut(|data| {
                data.insert_temp(machine_dialog_id(), new_dialog());
            });
            close_machine_motion_dialog(ctx);
            assert!(
                ctx.data(|data| data.get_temp::<MotionDialog>(machine_dialog_id()).is_none()),
                "explicit close must remove the dialog"
            );
        });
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

    const MOTION_FIXTURE: &str = r#"<openpnp-machine>
  <machine speed="1.0">
    <!-- keep machine comment -->
    <heads>
      <head id="H1">
        <nozzles>
          <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1" name="N1">
            <vacuum-actuator-name>VAC</vacuum-actuator-name>
          </nozzle>
        </nozzles>
        <actuators>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="VAC" name="Vacuum" value-type="Boolean" driver-id="D1" index="0">
            <head-offsets units="Millimeters" x="0" y="0" z="0" rotation="0"/>
          </actuator>
        </actuators>
      </head>
    </heads>
    <actuators>
      <actuator class="org.openpnp.machine.reference.HttpActuator" id="HTTP" name="Light" value-type="Boolean">
        <on-url>http://localhost/on</on-url>
        <off-url>http://localhost/off</off-url>
        <read-url>http://localhost/read</read-url>
        <regex>read:(?&lt;Value&gt;-?\d+)</regex>
      </actuator>
      <actuator class="org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator" id="TEMP" name="Temp" value-type="Double" driver-id="D1" a="0.0007" b="0.0002" c="9.2e-08" adc-max="4096" v-ref="3.3" r2="4700" scale="2" offset="0.5"/>
    </actuators>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1" name="Main" units="Millimeters" communications="tcp" custom-flag="keep">
        <tcp ip-address="127.0.0.1" port="23" line-ending-type="LF"/>
        <command type="MOVE_TO_COMMAND"><text>G1 X{X:X%.4f}</text></command>
      </driver>
    </drivers>
    <signalers>
      <signaler class="org.openpnp.machine.reference.signaler.ActuatorSignaler" id="SIG1" actuator-id="VAC" job-state="RUNNING"/>
      <signaler class="org.example.CustomSignaler" id="CUSTOM"/>
    </signalers>
    <motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" maximum-plan-history="60.0" allow-continuous-motion="true" minimum-speed="0.05"/>
  </machine>
</openpnp-machine>"#;

    fn motion_fixture_dir() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("machine.xml"), MOTION_FIXTURE).unwrap();
        directory
    }

    #[test]
    fn driver_dialog_edits_and_adds_driver_on_copied_config() {
        let directory = motion_fixture_dir();
        let machine = directory.path().join("machine.xml");
        let source_before = std::fs::read_to_string(&machine).unwrap();
        let saved = driver_values_file(&machine).unwrap();
        let values = saved.iter().find(|value| value.id == "D1").unwrap();
        let mut state = DriverDialogState::new_edit(values);
        assert_eq!(state.short_class(), "GcodeDriver");
        assert_eq!(state.communications.as_deref(), Some("tcp"));
        assert_eq!(state.tcp_port, "23");
        assert_eq!(state.commands.len(), 1);
        assert!(state.confirmation_flow_control);
        assert!(state.reported_location_confirmation);
        assert!(!state.send_on_change_feed_rate);
        assert_eq!(
            state.commands[0].original_lines.as_deref(),
            Some(&["G1 X{X:X%.4f}".to_owned()][..])
        );
        let mut dialog = MotionDialog::DriverEdit(Box::new(state.clone()));
        assert_eq!(dialog.title(), "Edit driver");
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(std::fs::read_to_string(&machine).unwrap(), source_before);

        state.max_feed_rate = "1200".to_owned();
        state.confirmation_flow_control = false;
        state.send_on_change_feed_rate = true;
        state.commands.push(DriverCommandForm {
            command_type: "HOME_COMMAND".to_owned(),
            mount_id: String::new(),
            lines: "G28\nG90".to_owned(),
            original_lines: None,
        });
        let mut dialog = MotionDialog::DriverEdit(Box::new(state));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let text = std::fs::read_to_string(&machine).unwrap();
        assert!(text.contains("custom-flag=\"keep\""));
        assert!(text.contains("<!-- keep machine comment -->"));
        let values = driver_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "D1")
            .unwrap();
        assert_eq!(values.max_feed_rate, Some(1200.0));
        assert_eq!(values.confirmation_flow_control, Some(false));
        assert_eq!(values.send_on_change_feed_rate, Some(true));
        assert_eq!(values.send_on_change_acceleration, None);
        assert_eq!(values.commands.len(), 2);
        assert_eq!(values.commands[1].command_type, "HOME_COMMAND");
        assert_eq!(
            values.commands[1].lines,
            vec!["G28".to_owned(), "G90".to_owned()]
        );

        let mut add = DriverDialogState::new_add_for_class("NullDriver");
        add.id = "UI-NULL".to_owned();
        add.name = " Null ".to_owned();
        add.feed_rate_mm_per_minute = "8000".to_owned();
        let mut dialog = MotionDialog::DriverEdit(Box::new(add));
        assert_eq!(dialog.title(), "Add driver");
        let selection = apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(
            selection,
            Some((MOTION_DRIVER_SELECTION_KEY, "UI-NULL".to_owned()))
        );
        let saved = driver_values_file(&machine).unwrap();
        let added = saved.iter().find(|value| value.id == "UI-NULL").unwrap();
        assert_eq!(added.class_short_name(), "NullDriver");
        assert_eq!(added.name.as_deref(), Some("Null"));
        assert_eq!(added.feed_rate_mm_per_minute, Some(8000.0));
        let mut delete =
            MotionDialog::DriverDelete(MotionDeleteState::new(MotionKind::Driver, "UI-NULL"));
        apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap();
        assert!(
            !driver_values_file(&machine)
                .unwrap()
                .iter()
                .any(|value| value.id == "UI-NULL")
        );

        let mut delete =
            MotionDialog::DriverDelete(MotionDeleteState::new(MotionKind::Driver, "D1"));
        let error = apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap_err();
        assert!(error.contains("cannot remove driver"), "{error}");

        let mut invalid = DriverDialogState::new_add();
        invalid.id.clear();
        assert!(parse_driver_dialog(&invalid).unwrap_err().contains("ID"));
        let mut invalid = DriverDialogState::new_add();
        invalid.id = "BAD".to_owned();
        invalid.max_feed_rate = "NaN".to_owned();
        assert!(
            parse_driver_dialog(&invalid)
                .unwrap_err()
                .contains("finite")
        );
        let mut invalid = DriverDialogState::new_add();
        invalid.id = "BAD".to_owned();
        invalid.commands = vec![
            DriverCommandForm {
                command_type: "MOVE_TO_COMMAND".to_owned(),
                mount_id: String::new(),
                lines: "G1".to_owned(),
                original_lines: None,
            },
            DriverCommandForm {
                command_type: "MOVE_TO_COMMAND".to_owned(),
                mount_id: String::new(),
                lines: "G2".to_owned(),
                original_lines: None,
            },
        ];
        assert!(
            parse_driver_dialog(&invalid)
                .unwrap_err()
                .contains("duplicate")
        );
    }

    #[test]
    fn driver_dialog_edits_preserved_geometry_timeout_and_homing_fields() {
        let directory = tempfile::tempdir().unwrap();
        let machine = directory.path().join("machine.xml");
        let source = MOTION_FIXTURE.replace(
            r#"custom-flag="keep">"#,
            r#"custom-flag="keep" backlash-offset-x="-0.5" backlash-offset-y="-1.25" backlash-offset-z="0.1" backlash-offset-r="2.5" non-squareness-factor="0.015" backlash-feed-rate-factor="0.25" infinity-timeout-milliseconds="45000">
        <homing-fiducial-location units="Millimeters" x="1.5" y="2.5" z="0.25" rotation="45"/>"#,
        );
        std::fs::write(&machine, &source).unwrap();
        let saved = driver_values_file(&machine).unwrap();
        let values = saved.iter().find(|value| value.id == "D1").unwrap();
        let mut state = DriverDialogState::new_edit(values);
        assert_eq!(state.backlash_offset_x, "-0.5");
        assert_eq!(state.backlash_offset_y, "-1.25");
        assert_eq!(state.backlash_offset_z, "0.1");
        assert_eq!(state.backlash_offset_r, "2.5");
        assert_eq!(state.non_squareness_factor, "0.015");
        assert_eq!(state.backlash_feed_rate_factor, "0.25");
        assert_eq!(state.infinity_timeout_ms, "45000");
        assert!(state.homing_fiducial_location.present);
        assert_eq!(
            state.homing_fiducial_location.units,
            MOTION_MILLIMETERS_INDEX
        );
        assert_eq!(state.homing_fiducial_location.x, "1.5");
        assert_eq!(state.homing_fiducial_location.y, "2.5");
        assert_eq!(state.homing_fiducial_location.z, "0.25");
        assert_eq!(state.homing_fiducial_location.rotation, "45");

        let mut dialog = MotionDialog::DriverEdit(Box::new(state.clone()));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(std::fs::read_to_string(&machine).unwrap(), source);

        state.backlash_offset_x = "0.75".to_owned();
        state.backlash_offset_y = "-2.5".to_owned();
        state.backlash_offset_z = "0.125".to_owned();
        state.backlash_offset_r = "3".to_owned();
        state.non_squareness_factor = "0.02".to_owned();
        state.backlash_feed_rate_factor = "0.3".to_owned();
        state.infinity_timeout_ms = "30000".to_owned();
        state.homing_fiducial_location.units = 4;
        state.homing_fiducial_location.x = "1.75".to_owned();
        state.homing_fiducial_location.y = "2.25".to_owned();
        state.homing_fiducial_location.z = "0.5".to_owned();
        state.homing_fiducial_location.rotation = "90".to_owned();
        let mut changed = MotionDialog::DriverEdit(Box::new(state.clone()));
        apply_machine_motion_dialog_to_file(&machine, &mut changed).unwrap();
        let text = std::fs::read_to_string(&machine).unwrap();
        assert!(text.contains(r#"custom-flag="keep""#));
        assert!(text.contains("<!-- keep machine comment -->"));
        assert!(text.contains(r#"backlash-offset-x="0.75""#));
        assert!(text.contains(r#"backlash-offset-y="-2.5""#));
        assert!(text.contains(r#"backlash-offset-z="0.125""#));
        assert!(text.contains(r#"backlash-offset-r="3""#));
        assert!(text.contains(r#"non-squareness-factor="0.02""#));
        assert!(text.contains(r#"backlash-feed-rate-factor="0.3""#));
        assert!(text.contains(r#"infinity-timeout-milliseconds="30000""#));
        assert!(text.contains(
            r#"<homing-fiducial-location units="Inches" x="1.75" y="2.25" z="0.5" rotation="90"/>"#
        ));
        let updated = driver_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "D1")
            .unwrap();
        assert_eq!(updated.backlash_offset_x, Some(0.75));
        assert_eq!(updated.backlash_offset_y, Some(-2.5));
        assert_eq!(updated.backlash_offset_z, Some(0.125));
        assert_eq!(updated.backlash_offset_r, Some(3.0));
        assert_eq!(updated.non_squareness_factor, Some(0.02));
        assert_eq!(updated.backlash_feed_rate_factor, Some(0.3));
        assert_eq!(updated.infinity_timeout_milliseconds, Some(30_000));
        assert_eq!(
            updated.homing_fiducial_location,
            Some(MotionLocation {
                units: LengthUnit::Inches,
                x: 1.75,
                y: 2.25,
                z: 0.5,
                rotation: 90.0,
            })
        );

        let mut zero_timeout = state.clone();
        zero_timeout.infinity_timeout_ms = "0".to_owned();
        assert!(
            parse_driver_dialog(&zero_timeout)
                .unwrap_err()
                .contains("infinity-timeout-milliseconds must be positive")
        );
        let mut negative_factor = state.clone();
        negative_factor.backlash_feed_rate_factor = "-0.1".to_owned();
        assert!(
            parse_driver_dialog(&negative_factor)
                .unwrap_err()
                .contains("backlash-feed-rate-factor must not be negative")
        );
        let mut non_finite = state.clone();
        non_finite.non_squareness_factor = "NaN".to_owned();
        assert!(
            parse_driver_dialog(&non_finite)
                .unwrap_err()
                .contains("finite")
        );

        let mut blank = DriverDialogState::new_add();
        blank.id = "UI-BLANK".to_owned();
        blank.backlash_offset_x = " ".to_owned();
        blank.backlash_offset_y = "".to_owned();
        blank.backlash_offset_z = "".to_owned();
        blank.backlash_offset_r = "".to_owned();
        blank.non_squareness_factor = "".to_owned();
        blank.backlash_feed_rate_factor = "".to_owned();
        blank.infinity_timeout_ms = "".to_owned();
        let parsed = parse_driver_dialog(&blank).unwrap();
        assert_eq!(parsed.backlash_offset_x, None);
        assert_eq!(parsed.backlash_offset_y, None);
        assert_eq!(parsed.backlash_offset_z, None);
        assert_eq!(parsed.backlash_offset_r, None);
        assert_eq!(parsed.non_squareness_factor, None);
        assert_eq!(parsed.backlash_feed_rate_factor, None);
        assert_eq!(parsed.infinity_timeout_milliseconds, None);
        assert_eq!(parsed.homing_fiducial_location, None);
    }

    #[test]
    fn motion_dialog_class_reset_preserves_edit_identity() {
        let directory = motion_fixture_dir();
        let machine = directory.path().join("machine.xml");

        let saved = driver_values_file(&machine).unwrap();
        let mut driver = DriverDialogState::new_edit(saved.iter().find(|v| v.id == "D1").unwrap());
        driver.base.firmware_configuration = Some("firmware".to_owned());
        driver.reset_class("org.openpnp.machine.reference.driver.GcodeAsyncDriver");
        assert_eq!(driver.original_id.as_deref(), Some("D1"));
        assert_eq!(driver.id, "D1");
        assert_eq!(
            driver.base.firmware_configuration.as_deref(),
            Some("firmware")
        );
        let values = parse_driver_dialog(&driver).unwrap();
        assert_eq!(values.id, "D1");
        assert_eq!(values.class_short_name(), "GcodeAsyncDriver");

        let saved = signaler_values_file(&machine).unwrap();
        let mut signaler =
            SignalerDialogState::new_edit(saved.iter().find(|v| v.id == "SIG1").unwrap());
        signaler.reset_class("org.openpnp.machine.neoden4.Neoden4Signaler");
        assert_eq!(signaler.original_id.as_deref(), Some("SIG1"));
        assert_eq!(signaler.id, "SIG1");
        assert_eq!(parse_signaler_dialog(&signaler).unwrap().id, "SIG1");

        let saved = actuator_values_file(&machine).unwrap();
        let mut actuator =
            ActuatorDialogState::new_edit(saved.iter().find(|v| v.id == "VAC").unwrap());
        actuator.reset_class("org.openpnp.machine.reference.HttpActuator");
        assert_eq!(actuator.original_id.as_deref(), Some("VAC"));
        assert_eq!(actuator.original_head_id.as_deref(), Some("H1"));
    }

    #[test]
    fn interlock_form_defaults_conditional_state_and_preserves_omission() {
        let original = InterlockMonitorValues::default();
        let mut form = MotionInterlockForm::from_option(Some(&original));
        assert_eq!(
            form.conditional_actuator_state.as_deref(),
            Some("SwitchedOn")
        );
        let preserved = form.to_value(Some(&original)).unwrap().unwrap();
        assert_eq!(preserved.conditional_actuator_state, None);
        form.conditional_actuator_state = Some("SwitchedOff".to_owned());
        let changed = form.to_value(Some(&original)).unwrap().unwrap();
        assert_eq!(
            changed.conditional_actuator_state.as_deref(),
            Some("SwitchedOff")
        );
        let explicit = InterlockMonitorValues {
            conditional_actuator_state: Some("SwitchedOn".to_owned()),
            ..Default::default()
        };
        let explicit_form = MotionInterlockForm::from_option(Some(&explicit));
        assert_eq!(
            explicit_form
                .to_value(Some(&explicit))
                .unwrap()
                .unwrap()
                .conditional_actuator_state
                .as_deref(),
            Some("SwitchedOn")
        );
        let driver_form = MotionInterlockForm::from_option(None);
        assert_eq!(
            driver_form.conditional_actuator_state.as_deref(),
            Some("SwitchedOn")
        );
        assert!(driver_form.to_value(None).unwrap().is_none());
        let mut enabled = MotionInterlockForm::from_option(None);
        enabled.present = true;
        assert_eq!(
            enabled
                .to_value(None)
                .unwrap()
                .unwrap()
                .conditional_actuator_state,
            None
        );
    }

    #[test]
    fn actuator_dialog_edits_adds_and_removes_actuators_on_copied_config() {
        let directory = motion_fixture_dir();
        let machine = directory.path().join("machine.xml");
        let source_before = std::fs::read_to_string(&machine).unwrap();
        let saved = actuator_values_file(&machine).unwrap();
        let http = saved.iter().find(|value| value.id == "HTTP").unwrap();
        let mut state = ActuatorDialogState::new_edit(http);
        assert_eq!(state.short_class(), "HttpActuator");
        assert_eq!(state.http_on_url, "http://localhost/on");
        let mut dialog = MotionDialog::ActuatorEdit(Box::new(state.clone()));
        assert_eq!(dialog.title(), "Edit actuator");
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(std::fs::read_to_string(&machine).unwrap(), source_before);

        state.http_regex = "value=(?P<Value>\\d+)".to_owned();
        state.http_param_url = "http://localhost/set?val={Val}".to_owned();
        let mut dialog = MotionDialog::ActuatorEdit(Box::new(state));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let updated = actuator_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "HTTP")
            .unwrap();
        assert_eq!(
            updated.settings.http_regex.as_deref(),
            Some("value=(?P<Value>\\d+)")
        );
        assert_eq!(
            updated.settings.http_param_url.as_deref(),
            Some("http://localhost/set?val={Val}")
        );

        let mut temp = ActuatorDialogState::new_add_for_class("ThermistorToLinearSensorActuator");
        temp.id = "UI-TEMP".to_owned();
        temp.name = " UI Temp ".to_owned();
        temp.driver_id = "D1".to_owned();
        let values = parse_actuator_dialog(&temp).unwrap();
        assert_eq!(values.settings.thermistor_adc_max, Some(4095.0));
        let mut dialog = MotionDialog::ActuatorEdit(Box::new(temp));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = actuator_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "UI-TEMP")
            .unwrap();
        assert_eq!(saved.class_short_name(), "ThermistorToLinearSensorActuator");
        assert_eq!(saved.settings.thermistor_scale, Some(1.0));
        let mut edit = ActuatorDialogState::new_edit(&saved);
        edit.thermistor_scale = "2.5".to_owned();
        edit.safe_z.present = true;
        edit.safe_z.value = "5".to_owned();
        edit.safe_z.units = MOTION_MILLIMETERS_INDEX;
        let mut dialog = MotionDialog::ActuatorEdit(Box::new(edit));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = actuator_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "UI-TEMP")
            .unwrap();
        assert_eq!(saved.settings.thermistor_scale, Some(2.5));
        assert_eq!(
            saved.safe_z.unwrap(),
            Length::new(5.0, LengthUnit::Millimeters)
        );

        let mut head = ActuatorDialogState::new_add_for_class("ReferenceActuator");
        head.id = "UI-HEAD".to_owned();
        head.head_id = Some("H1".to_owned());
        head.driver_id = "D1".to_owned();
        head.value_type = Some("Profile".to_owned());
        head.profiles_present = true;
        head.profiles.linked[0] = "HTTP".to_owned();
        let mut profile = MotionProfileForm::new();
        profile.name = "On".to_owned();
        profile.default_on = true;
        profile.values[0].present = true;
        profile.values[0].class_name = "java.lang.Boolean".to_owned();
        profile.values[0].value = "true".to_owned();
        head.profiles.profiles.push(profile);
        let mut dialog = MotionDialog::ActuatorEdit(Box::new(head));
        assert_eq!(dialog.title(), "Add actuator");
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = actuator_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "UI-HEAD")
            .unwrap();
        assert_eq!(saved.head_id.as_deref(), Some("H1"));
        let profiles = saved.settings.actuator_profiles.unwrap();
        assert_eq!(profiles.actuator_ids[0].as_deref(), Some("HTTP"));
        assert_eq!(profiles.profiles.len(), 1);
        assert_eq!(profiles.profiles[0].name, "On");
        assert_eq!(
            profiles.profiles[0]
                .value(1)
                .and_then(|value| value.class_name.as_deref()),
            Some("java.lang.Boolean")
        );

        let mut delete =
            MotionDialog::ActuatorDelete(MotionDeleteState::new(MotionKind::Actuator, "UI-HEAD"));
        apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap();
        assert!(
            !actuator_values_file(&machine)
                .unwrap()
                .iter()
                .any(|value| value.id == "UI-HEAD")
        );
        let mut delete =
            MotionDialog::ActuatorDelete(MotionDeleteState::new(MotionKind::Actuator, "VAC"));
        let error = apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap_err();
        assert!(error.contains("cannot remove actuator"), "{error}");

        let mut invalid = ActuatorDialogState::new_add();
        invalid.id.clear();
        assert!(parse_actuator_dialog(&invalid).unwrap_err().contains("ID"));
        let mut invalid = ActuatorDialogState::new_add();
        invalid.id = "BAD".to_owned();
        invalid.thermistor_adc_max = "0".to_owned();
        invalid.class_name =
            "org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator".to_owned();
        assert!(
            parse_actuator_dialog(&invalid)
                .unwrap_err()
                .contains("adc-max")
        );
    }

    #[test]
    fn signaler_dialog_edits_adds_and_removes_signalers_on_copied_config() {
        let directory = motion_fixture_dir();
        let machine = directory.path().join("machine.xml");
        let saved = signaler_values_file(&machine).unwrap();
        let signaler = saved.iter().find(|value| value.id == "SIG1").unwrap();
        let mut state = SignalerDialogState::new_edit(signaler);
        assert_eq!(state.short_class(), "ActuatorSignaler");
        assert_eq!(state.actuator_id, "VAC");
        assert_eq!(state.job_state.as_deref(), Some("RUNNING"));
        state.job_state = Some("FINISHED".to_owned());
        let mut dialog = MotionDialog::SignalerEdit(Box::new(state));
        assert_eq!(dialog.title(), "Edit signaler");
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let source = std::fs::read_to_string(&machine).unwrap();
        assert!(source.contains("job-state=\"FINISHED\""));
        assert!(
            source.contains("org.example.CustomSignaler"),
            "unknown signaler class must stay"
        );
        let saved = signaler_values_file(&machine).unwrap();
        assert_eq!(
            saved
                .iter()
                .find(|value| value.id == "SIG1")
                .unwrap()
                .job_state
                .as_deref(),
            Some("FINISHED")
        );

        let mut sound = SignalerDialogState::new_add_for_class("SoundSignaler");
        sound.id = "UI-SOUND".to_owned();
        sound.name = "Sound".to_owned();
        sound.enable_error_sound = true;
        sound.enable_finished_sound = true;
        let values = parse_signaler_dialog(&sound).unwrap();
        assert_eq!(values.enable_error_sound, Some(true));
        let mut dialog = MotionDialog::SignalerEdit(Box::new(sound));
        assert_eq!(dialog.title(), "Add signaler");
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = signaler_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "UI-SOUND")
            .unwrap();
        assert_eq!(saved.class_short_name(), "SoundSignaler");
        assert_eq!(saved.enable_error_sound, Some(true));
        assert_eq!(saved.enable_finished_sound, Some(true));

        let mut neoden = SignalerDialogState::new_add_for_class("Neoden4Signaler");
        neoden.id = "UI-NEODEN".to_owned();
        neoden.enable_error_sound = true;
        let values = parse_signaler_dialog(&neoden).unwrap();
        assert_eq!(values.class_short_name(), "Neoden4Signaler");
        assert_eq!(values.enable_error_sound, Some(true));
        assert_eq!(values.enable_finished_sound, None);
        let mut dialog = MotionDialog::SignalerEdit(Box::new(neoden));
        apply_machine_motion_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = signaler_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|value| value.id == "UI-NEODEN")
            .unwrap();
        assert_eq!(saved.class_short_name(), "Neoden4Signaler");
        assert_eq!(saved.enable_error_sound, Some(true));
        assert_eq!(saved.enable_finished_sound, None);
        let mut delete =
            MotionDialog::SignalerDelete(MotionDeleteState::new(MotionKind::Signaler, "UI-NEODEN"));
        apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap();
        let mut delete =
            MotionDialog::SignalerDelete(MotionDeleteState::new(MotionKind::Signaler, "UI-SOUND"));
        apply_machine_motion_dialog_to_file(&machine, &mut delete).unwrap();
        assert!(
            !signaler_values_file(&machine)
                .unwrap()
                .iter()
                .any(|value| value.id == "UI-SOUND")
        );
        let mut invalid = SignalerDialogState::new_add();
        invalid.id.clear();
        assert!(parse_signaler_dialog(&invalid).unwrap_err().contains("ID"));
    }

    #[test]
    fn motion_dialog_tracks_modified_fields_and_reverts() {
        let mut driver = DriverDialogState::new_add();
        assert!(!driver.is_modified());
        driver.name = "Changed".to_owned();
        assert!(driver.is_modified());
        driver.name.clear();
        assert!(!driver.is_modified());

        let mut driver_dialog = MotionDialog::DriverEdit(Box::new(driver));
        driver_dialog.set_error("Invalid timeout".to_owned());
        assert!(!driver_dialog.is_modified());
        driver_dialog.clear_error();
        assert!(!driver_dialog.is_modified());

        let MotionDialog::DriverEdit(driver) = &mut driver_dialog else {
            unreachable!();
        };
        driver.commands.push(DriverCommandForm {
            command_type: "HOME_COMMAND".to_owned(),
            mount_id: String::new(),
            lines: String::new(),
            original_lines: None,
        });
        assert!(driver.is_modified());
        driver.commands[0].lines = "G28".to_owned();
        assert!(driver.is_modified());
        driver.commands.clear();
        assert!(!driver.is_modified());

        driver.reset_class("org.openpnp.machine.reference.driver.NullDriver");
        assert!(driver.is_modified());
        driver.reset_class(DEFAULT_MOTION_DRIVER_CLASS);
        assert!(!driver.is_modified());

        let values = DriverValues::default_for_class("D1", DEFAULT_MOTION_DRIVER_CLASS);
        let mut driver_edit = DriverDialogState::new_edit(&values);
        assert!(!driver_edit.is_modified());
        let original_backlash = driver_edit.backlash_offset_x.clone();
        driver_edit.backlash_offset_x = "-0.5".to_owned();
        assert!(driver_edit.is_modified());
        driver_edit.backlash_offset_x = original_backlash;
        assert!(!driver_edit.is_modified());
        driver_edit.error = Some("bad".to_owned());
        assert!(!driver_edit.is_modified());
        driver_edit.error = None;
        assert!(!driver_edit.is_modified());

        let mut actuator = ActuatorDialogState::new_add();
        assert!(!actuator.is_modified());
        let original_head_offsets = actuator.head_offsets.clone();
        actuator.head_offsets.x = "1.5".to_owned();
        assert!(actuator.is_modified());
        actuator.head_offsets = original_head_offsets;
        assert!(!actuator.is_modified());
        let original_safe_z = actuator.safe_z.clone();
        actuator.safe_z.present = !original_safe_z.present;
        assert!(actuator.is_modified());
        actuator.safe_z = original_safe_z;
        assert!(!actuator.is_modified());
        let original_interlock = actuator.interlock.clone();
        actuator.interlock.pattern = "OK".to_owned();
        assert!(actuator.is_modified());
        actuator.interlock = original_interlock;
        assert!(!actuator.is_modified());
        let original_profiles_present = actuator.profiles_present;
        let original_profiles = actuator.profiles.clone();
        actuator.profiles_present = !original_profiles_present;
        assert!(actuator.is_modified());
        actuator.profiles_present = original_profiles_present;
        actuator.profiles.linked[0] = "ACT2".to_owned();
        assert!(actuator.is_modified());
        actuator.profiles = original_profiles.clone();
        assert!(!actuator.is_modified());
        actuator.profiles.profiles.push(MotionProfileForm::new());
        assert!(actuator.is_modified());
        actuator.profiles.profiles[0].values[0].present = true;
        assert!(actuator.is_modified());
        actuator.profiles = original_profiles;
        assert!(!actuator.is_modified());
        actuator.error = Some("bad".to_owned());
        assert!(!actuator.is_modified());
        actuator.error = None;

        let values = ActuatorValues::default_for_class("A1", DEFAULT_MOTION_ACTUATOR_CLASS);
        let mut actuator_edit = ActuatorDialogState::new_edit(&values);
        assert!(!actuator_edit.is_modified());
        let original_driver = actuator_edit.driver_id.clone();
        actuator_edit.driver_id = "D2".to_owned();
        assert!(actuator_edit.is_modified());
        actuator_edit.driver_id = original_driver;
        assert!(!actuator_edit.is_modified());

        let mut signaler = SignalerDialogState::new_add();
        assert!(!signaler.is_modified());
        let original_state = signaler.job_state.clone();
        signaler.job_state = Some("__changed__".to_owned());
        assert!(signaler.is_modified());
        signaler.job_state = original_state;
        assert!(!signaler.is_modified());
        signaler.reset_class("org.openpnp.machine.reference.signaler.SoundSignaler");
        assert!(signaler.is_modified());
        signaler.reset_class(DEFAULT_MOTION_SIGNALER_CLASS);
        assert!(!signaler.is_modified());
        signaler.error = Some("bad".to_owned());
        assert!(!signaler.is_modified());
        signaler.error = None;

        let values = SignalerValues::default_for_class("S1", DEFAULT_MOTION_SIGNALER_CLASS);
        let mut signaler_edit = SignalerDialogState::new_edit(&values);
        assert!(!signaler_edit.is_modified());
        signaler_edit.enable_error_sound = !signaler_edit.enable_error_sound;
        assert!(signaler_edit.is_modified());
        signaler_edit.enable_error_sound = !signaler_edit.enable_error_sound;
        assert!(!signaler_edit.is_modified());
    }

    #[test]
    fn motion_dialog_dismiss_requires_confirmation_for_modified_edits() {
        let mut unmodified = MotionDialog::DriverEdit(Box::new(DriverDialogState::new_add()));
        assert!(!unmodified.is_modified());
        assert!(unmodified.request_dismiss());
        assert!(!unmodified.is_confirming_discard());

        let mut edits = SignalerDialogState::new_add();
        edits.name = "Alarm".to_owned();
        let mut dialog = MotionDialog::SignalerEdit(Box::new(edits));
        assert!(dialog.is_modified());
        dialog.set_error("Invalid timeout".to_owned());
        assert!(dialog.is_modified());
        assert!(!dialog.request_dismiss());
        assert!(dialog.is_confirming_discard());
        assert!(dialog.is_modified());
        assert_eq!(dialog.error(), Some("Invalid timeout"));

        // A second dismiss request clears only the prompt and keeps the edits.
        assert!(!dialog.request_dismiss());
        assert!(!dialog.is_confirming_discard());
        assert!(dialog.is_modified());
        let MotionDialog::SignalerEdit(state) = &dialog else {
            unreachable!();
        };
        assert_eq!(state.name, "Alarm");

        // Explicit "Keep editing" has the same effect as clearing the prompt.
        assert!(!dialog.request_dismiss());
        assert!(dialog.is_confirming_discard());
        dialog.set_confirming_discard(false);
        assert!(!dialog.is_confirming_discard());
        assert!(dialog.is_modified());

        // Repeated dismiss requests never discard modified fields on their own.
        for _ in 0..3 {
            assert!(!dialog.request_dismiss());
        }
        assert!(dialog.is_modified());
        dialog.clear_error();

        // Reverting every field closes immediately again.
        let MotionDialog::SignalerEdit(state) = &mut dialog else {
            unreachable!();
        };
        state.name.clear();
        assert!(!dialog.is_modified());
        assert!(dialog.request_dismiss());

        for mut delete in [
            MotionDialog::DriverDelete(MotionDeleteState::new(MotionKind::Driver, "D1")),
            MotionDialog::ActuatorDelete(MotionDeleteState::new(MotionKind::Actuator, "A1")),
            MotionDialog::SignalerDelete(MotionDeleteState::new(MotionKind::Signaler, "S1")),
        ] {
            assert!(!delete.is_modified());
            assert!(!delete.is_confirming_discard());
            delete.set_confirming_discard(true);
            assert!(!delete.is_confirming_discard());
            assert!(delete.request_dismiss());
        }
    }

    fn collect_dialog_text(shape: &egui::Shape, out: &mut Vec<(String, [i32; 4])>) {
        match shape {
            egui::Shape::Text(text) => {
                let size = text.galley.size();
                out.push((
                    text.galley.text().to_owned(),
                    [
                        (text.pos.x * 10.0).round() as i32,
                        (text.pos.y * 10.0).round() as i32,
                        ((text.pos.x + size.x) * 10.0).round() as i32,
                        ((text.pos.y + size.y) * 10.0).round() as i32,
                    ],
                ));
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_dialog_text(shape, out);
                }
            }
            _ => {}
        }
    }

    fn rounded_rect(rect: egui::Rect) -> [i32; 4] {
        [
            (rect.min.x * 10.0).round() as i32,
            (rect.min.y * 10.0).round() as i32,
            (rect.max.x * 10.0).round() as i32,
            (rect.max.y * 10.0).round() as i32,
        ]
    }

    #[test]
    fn motion_edit_dialogs_keep_stable_first_frame_geometry() {
        let directory = motion_fixture_dir();
        let machine = directory.path().join("machine.xml");
        let drivers = driver_values_file(&machine).unwrap();
        let mut driver =
            DriverDialogState::new_edit(drivers.iter().find(|v| v.id == "D1").unwrap());
        driver.base.firmware_configuration = Some(
            "FIRMWARE_NAME:LongFirmwareName FIRMWARE_VERSION:1.2.3 MACHINE_TYPE:OpenPnP".to_owned(),
        );
        let actuators = actuator_values_file(&machine).unwrap();
        let actuator =
            ActuatorDialogState::new_edit(actuators.iter().find(|v| v.id == "VAC").unwrap());
        let signalers = signaler_values_file(&machine).unwrap();
        let signaler =
            SignalerDialogState::new_edit(signalers.iter().find(|v| v.id == "SIG1").unwrap());
        let cases = vec![
            (
                "Edit driver",
                "machine_motion_driver_window",
                MotionDialog::DriverEdit(Box::new(driver)),
            ),
            (
                "Add driver",
                "machine_motion_driver_window",
                MotionDialog::DriverEdit(Box::new(DriverDialogState::new_add())),
            ),
            (
                "Edit actuator",
                "machine_motion_actuator_window",
                MotionDialog::ActuatorEdit(Box::new(actuator)),
            ),
            (
                "Add actuator",
                "machine_motion_actuator_window",
                MotionDialog::ActuatorEdit(Box::new(ActuatorDialogState::new_add())),
            ),
            (
                "Edit signaler",
                "machine_motion_signaler_window",
                MotionDialog::SignalerEdit(Box::new(signaler)),
            ),
            (
                "Add signaler",
                "machine_motion_signaler_window",
                MotionDialog::SignalerEdit(Box::new(SignalerDialogState::new_add())),
            ),
        ];
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 900.0));
        for (title, window_key, dialog) in cases {
            let ctx = egui::Context::default();
            let mut desktop = Desktop::default();
            let modal_id = egui::Id::new((window_key, "edit"));
            let mut frames = Vec::new();
            for frame in 0..4 {
                let state = dialog.clone();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        if frame == 0 {
                            ctx.data_mut(|data| {
                                data.insert_temp(machine_dialog_id(), state.clone());
                                data.insert_temp(
                                    egui::Id::new(MACHINE_DIALOG_GENERATION_KEY),
                                    1u64,
                                );
                            });
                        }
                        desktop.show_machine_motion_dialog(ctx);
                    },
                );
                let mut texts = Vec::new();
                let mut shapes = Vec::new();
                for clipped in &output.shapes {
                    collect_dialog_text(&clipped.shape, &mut texts);
                    let rect = clipped.shape.visual_bounding_rect();
                    if rect.is_finite() {
                        shapes.push(rounded_rect(rect));
                    }
                }
                frames.push((
                    ctx.memory(|mem| mem.area_rect(modal_id)).map(rounded_rect),
                    texts,
                    shapes,
                ));
            }
            // Frame 0 is the hidden sizing pass; it must stay unpainted.
            assert!(
                frames[0].1.is_empty() && frames[0].2.is_empty(),
                "{title}: sizing pass painted dialog content"
            );
            let settled = &frames[3];
            let settled_area = settled.0.expect("settled modal area");
            let center_x = (settled_area[0] + settled_area[2]) as f32 / 20.0;
            let center_y = (settled_area[1] + settled_area[3]) as f32 / 20.0;
            assert!(
                (center_x - screen.center().x).abs() <= 1.0,
                "{title}: centered x {center_x}"
            );
            assert!(
                (center_y - screen.center().y).abs() <= 1.0,
                "{title}: centered y {center_y}"
            );
            assert!(
                settled.1.iter().any(|(text, _)| text.as_str() == title),
                "{title}: heading missing"
            );
            for (index, frame) in frames.iter().enumerate().skip(1) {
                assert_eq!(
                    frame.0,
                    Some(settled_area),
                    "{title}: frame {index} modal area differs from the settled dialog"
                );
                assert_eq!(
                    frame.1, settled.1,
                    "{title}: frame {index} text geometry differs from the settled dialog"
                );
                assert_eq!(
                    frame.2, settled.2,
                    "{title}: frame {index} widget geometry differs from the settled dialog"
                );
            }
        }
    }

    #[test]
    fn motion_planner_summary_formats_saved_planner() {
        let config = MotionPlannerConfig::from_source(MOTION_FIXTURE).unwrap();
        assert!(config.is_advanced());
        let fields = format_motion_planner_fields(&config);
        assert_eq!(fields[0].0, "Class");
        assert!(
            fields
                .iter()
                .any(|(label, value)| *label == "Plan history" && value == "60 s")
        );
        assert!(fields.iter().any(|(label, value)| {
            *label == "Summary" && value.contains("ReferenceAdvancedMotionPlanner")
        }));
        let joined = fields
            .iter()
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(joined.contains("continuous motion on"));
        assert!(motion_planner_warnings(&config).is_empty());

        let null = MotionPlannerConfig::from_source(
            r#"<openpnp-machine><machine><motion-planner class="org.openpnp.machine.reference.driver.NullMotionPlanner"/></machine></openpnp-machine>"#,
        )
        .unwrap();
        assert!(null.is_null());
        assert_eq!(
            format_motion_planner_fields(&null)[0].1,
            "org.openpnp.machine.reference.driver.NullMotionPlanner"
        );
        let unknown = MotionPlannerConfig::from_source(
            r#"<openpnp-machine><machine><motion-planner class="org.example.CustomMotionPlanner"/></machine></openpnp-machine>"#,
        )
        .unwrap();
        assert!(
            motion_planner_warnings(&unknown)
                .iter()
                .any(|warning| warning.contains("preserved read-only"))
        );
        assert!(
            MotionPlannerConfig::from_source(
                r#"<openpnp-machine><machine><motion-planner class="org.openpnp.machine.reference.driver.ReferenceAdvancedMotionPlanner" maximum-plan-history="0"/></machine></openpnp-machine>"#,
            )
            .is_err()
        );
    }
}
