//! Vision panel and vision settings/pipeline summaries.

use openpnp::model::PipelineValue;

use super::*;

impl Desktop {
    pub(super) fn show_vision_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        let mut open_camera = false;
        {
            ui.heading("Vision");
            ui.add_space(8.0);
            if ui.button("Open camera tab…").clicked() {
                open_camera = true;
            }
            ui.small("The camera tab contains the existing camera preview and fiducial measurement tools.");
            ui.add_space(12.0);
            let query = search_field(ui, &mut self.ui.panels, "vision", "Filter vision settings…");
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                if open_camera {
                    commands.push(AppCommand::OpenCamera);
                }
                return;
            };
            let total = configuration.vision_settings().len();
            ui.label(format!("{total} vision setting(s) in vision-settings.xml"));
            ui.small(format!("Stage catalog: {}", vision_catalog_summary()));
            if total == 0 {
                ui.label(
                    RichText::new("No vision settings are defined in vision-settings.xml.")
                        .color(MUTED),
                );
            } else {
                let mut rows: Vec<&VisionSettings> = configuration
                    .vision_settings()
                    .iter()
                    .filter(|settings| vision_matches(settings, &query))
                    .collect();
                rows.sort_by(|left, right| {
                    left.id
                        .to_lowercase()
                        .cmp(&right.id.to_lowercase())
                        .then_with(|| left.id.cmp(&right.id))
                });
                if !query.is_empty() {
                    ui.small(format!("{} of {total} setting(s) match", rows.len()));
                }
                if rows.is_empty() {
                    no_matches_note(ui);
                } else {
                    let mut selected = self.ui.panels.selected("vision").map(str::to_owned);
                    if !selected
                        .as_deref()
                        .is_some_and(|key| rows.iter().any(|settings| settings.id == key))
                    {
                        selected = rows.first().map(|settings| settings.id.clone());
                    }
                    let columns = [
                        TableColumn::remainder("ID"),
                        TableColumn::initial("Name", 62.0),
                        TableColumn::initial("On", 32.0),
                        TableColumn::initial("Kind", 44.0),
                        TableColumn::initial("Stages", 44.0),
                    ];
                    if let Some(clicked) = text_table(
                        ui,
                        "vision_settings_table",
                        &columns,
                        &rows,
                        selected.as_deref(),
                        |settings: &&VisionSettings| settings.id.clone(),
                        |settings: &&VisionSettings| {
                            vec![
                                settings.id.clone(),
                                settings.name.clone().unwrap_or_else(|| "-".to_owned()),
                                if settings.enabled { "yes" } else { "no" }.to_owned(),
                                vision_settings_kind_label(&settings.kind).to_owned(),
                                vision_stage_count(settings).to_string(),
                            ]
                        },
                        table_max_height(ui),
                    ) {
                        self.ui.panels.select("vision", clicked.clone());
                        selected = Some(clicked);
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    detail_area(ui, "vision", |ui| {
                        let Some(settings) = rows
                            .iter()
                            .copied()
                            .find(|settings| Some(settings.id.as_str()) == selected.as_deref())
                        else {
                            ui.label(
                                RichText::new("Select a vision setting to see details.")
                                    .color(MUTED),
                            );
                            return;
                        };
                        show_vision_settings_details(ui, settings);
                    });
                }
            }
            show_warnings(ui, configuration);
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Saved vision pipelines are shown read-only. Pipeline editing, OpenCV execution and bottom-vision calibration are not ported to Rust yet.",
                )
                .color(MUTED),
            );
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        if open_camera {
            commands.push(AppCommand::OpenCamera);
        }
    }
}

fn show_vision_settings_details(ui: &mut egui::Ui, settings: &VisionSettings) {
    ui.label(RichText::new(format!("Vision setting: {}", settings.id)).strong());
    let fields = vec![
        ("ID", settings.id.clone()),
        (
            "Name",
            settings.name.clone().unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "Enabled",
            if settings.enabled { "yes" } else { "no" }.to_owned(),
        ),
        (
            "Kind",
            vision_settings_kind_label(&settings.kind).to_owned(),
        ),
        (
            "Class",
            settings
                .class_name
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
        ),
        (
            "ONNX",
            if settings.is_onnx() { "yes" } else { "no" }.to_owned(),
        ),
        ("Pipeline stages", vision_stage_count(settings).to_string()),
        (
            "Parameter assignments",
            format_parameter_assignments(&settings.pipeline_parameter_assignments),
        ),
        ("Summary", format_vision_pipeline_summary(settings)),
    ];
    detail_form(ui, ("vision_details", &settings.id), &fields);

    if let Some(pipeline) = &settings.pipeline {
        ui.add_space(4.0);
        ui.label(RichText::new("Pipeline validation").strong());
        ui.add(
            egui::Label::new(wrap_value(&format_vision_pipeline_validation(pipeline)))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
        let unknown = vision_unknown_stage_count(settings);
        if unknown > 0 {
            validation_warning(
                ui,
                &format!(
                    "{unknown} pipeline stage(s) use unknown classes; a custom Rust executor is required."
                ),
            );
        }
    }

    ui.add_space(8.0);
    ui.label(RichText::new("Pipeline stages").strong());
    match &settings.pipeline {
        None => {
            ui.label(RichText::new("No pipeline is saved for this setting.").color(MUTED));
        }
        Some(pipeline) if pipeline.stages.is_empty() => {
            ui.label(RichText::new("The saved pipeline has no stages.").color(MUTED));
        }
        Some(pipeline) => {
            for (stage_index, stage) in pipeline.stages.iter().enumerate() {
                ui.push_id(("vision_stage", &settings.id, stage_index), |ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "#{stage_index}  {}  ({})",
                            stage.name,
                            if stage.enabled { "enabled" } else { "disabled" }
                        ))
                        .strong(),
                    );
                    let (known, execution) = vision_stage_catalog_status(stage);
                    let fields = vec![
                        ("Class", stage.class_name.clone()),
                        ("Catalog", known),
                        ("Execution", execution),
                        (
                            "Properties",
                            format_stage_properties(stage.properties.as_slice()),
                        ),
                    ];
                    detail_form(
                        ui,
                        ("vision_stage_form", &settings.id, stage_index),
                        &fields,
                    );
                });
            }
        }
    }
}

pub(super) fn vision_settings_kind_label(kind: &VisionSettingsKind) -> &'static str {
    match kind {
        VisionSettingsKind::Bottom(_) => "Bottom",
        VisionSettingsKind::Fiducial(_) => "Fiducial",
        VisionSettingsKind::Unknown => "Unknown",
    }
}

pub(super) fn vision_catalog_summary() -> String {
    let catalog = pipeline::stage_catalog();
    let executable = catalog
        .iter()
        .filter(|descriptor| descriptor.is_executable())
        .count();
    let known = catalog.len();
    format!(
        "{known} descriptor(s); {executable} executable; {} not executable in Rust",
        known.saturating_sub(executable)
    )
}

pub(super) fn vision_stage_support_label(support: StageExecutionSupport) -> &'static str {
    match support {
        StageExecutionSupport::Ported => "ported",
        StageExecutionSupport::NotPorted => "not ported",
        StageExecutionSupport::RequiresOpenCv => "requires OpenCV",
        StageExecutionSupport::RequiresScripting => "requires scripting",
        StageExecutionSupport::RequiresMachine => "requires machine",
    }
}

pub(super) fn vision_stage_catalog_status(stage: &openpnp::model::CvStage) -> (String, String) {
    match pipeline::stage_descriptor(&stage.class_name) {
        Some(descriptor) => (
            format!("known ({})", descriptor.short_name()),
            format!(
                "{}: {}",
                vision_stage_support_label(descriptor.execution),
                descriptor.execution.reason()
            ),
        ),
        None => (
            "unknown".to_owned(),
            "not ported: unknown stage class; a custom Rust executor is required".to_owned(),
        ),
    }
}

pub(super) fn format_vision_pipeline_validation(pipeline: &openpnp::model::CvPipeline) -> String {
    match pipeline::validate_pipeline(pipeline) {
        Ok(report) => {
            let unknown = if report.unknown_stages.is_empty() {
                "none".to_owned()
            } else {
                report.unknown_stages.join(", ")
            };
            let warnings = if report.warnings.is_empty() {
                "no warnings".to_owned()
            } else {
                report.warnings.join("; ")
            };
            format!(
                "Catalog validation: {} known stage(s); unknown stages: {unknown}; warnings: {warnings}",
                report.known_stages
            )
        }
        Err(error) => format!("Catalog validation failed: {error:#}"),
    }
}

pub(super) fn vision_stage_count(settings: &VisionSettings) -> usize {
    settings
        .pipeline
        .as_ref()
        .map_or(0, |pipeline| pipeline.stages.len())
}

pub(super) fn format_vision_pipeline_summary(settings: &VisionSettings) -> String {
    let mut parts = vec![format!(
        "kind {}",
        vision_settings_kind_label(&settings.kind)
    )];
    if let Some(class_name) = &settings.class_name {
        parts.push(format!("class {class_name}"));
    }
    if settings.is_onnx() {
        parts.push("ONNX settings ignore the OpenCV pipeline".to_owned());
    }
    parts.push(format!(
        "{} stage(s), {} parameter assignment(s)",
        vision_stage_count(settings),
        settings.pipeline_parameter_assignments.len()
    ));
    parts.join("; ")
}

fn vision_matches(settings: &VisionSettings, query: &str) -> bool {
    if matches_filter(
        query,
        &[
            settings.id.as_str(),
            settings.name.as_deref().unwrap_or(""),
            settings.class_name.as_deref().unwrap_or(""),
            vision_settings_kind_label(&settings.kind),
        ],
    ) {
        return true;
    }
    settings.pipeline.as_ref().is_some_and(|pipeline| {
        pipeline
            .stages
            .iter()
            .any(|stage| matches_filter(query, &[stage.name.as_str(), stage.class_name.as_str()]))
    })
}

fn vision_unknown_stage_count(settings: &VisionSettings) -> usize {
    settings.pipeline.as_ref().map_or(0, |pipeline| {
        pipeline
            .stages
            .iter()
            .filter(|stage| pipeline::stage_descriptor(&stage.class_name).is_none())
            .count()
    })
}

fn format_parameter_assignments(
    assignments: &[openpnp::model::PipelineParameterAssignment],
) -> String {
    if assignments.is_empty() {
        return "none".to_owned();
    }
    assignments
        .iter()
        .map(|assignment| {
            let mut text = assignment.name.clone();
            if let Some(value) = &assignment.value {
                text.push_str(" = ");
                text.push_str(value);
            }
            if let Some(class_name) = &assignment.class_name {
                text.push_str(" (");
                text.push_str(class_name);
                text.push(')');
            }
            text
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_stage_properties(properties: &[openpnp::model::PipelineProperty]) -> String {
    if properties.is_empty() {
        return "none".to_owned();
    }
    properties
        .iter()
        .map(|property| {
            format!(
                "{} = {}",
                property.name,
                format_pipeline_value(&property.value)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_pipeline_value(value: &PipelineValue) -> String {
    match value {
        PipelineValue::String(value) => format!("{value:?}"),
        PipelineValue::Integer(value) => value.to_string(),
        PipelineValue::Number(value) => value.to_string(),
        PipelineValue::Boolean(value) => value.to_string(),
        PipelineValue::Color(color) => {
            format!("rgba({}, {}, {}, {})", color.r, color.g, color.b, color.a)
        }
        PipelineValue::Location(location) => format!(
            "x {} y {} z {} rotation {} ({})",
            location
                .x
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            location
                .y
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            location
                .z
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            location
                .rotation
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            location.units.as_deref().unwrap_or("?")
        ),
        PipelineValue::Object(object) => {
            format!("object {}", object.class_name().unwrap_or("(untyped)"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_settings() -> VisionSettings {
        VisionSettings::from_xml(
            r#"<openpnp-vision-settings>
                <visionSettings class="org.openpnp.model.BottomVisionSettings" id="B"
                    name="Bottom" enabled="true">
                    <cv-pipeline><stages>
                        <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold"
                            name="binary" threshold="120"/>
                    </stages></cv-pipeline>
                </visionSettings>
            </openpnp-vision-settings>"#,
        )
        .unwrap()
        .remove(0)
    }

    #[test]
    fn vision_filter_matches_id_name_kind_class_and_stage_names() {
        let settings = sample_settings();
        assert!(vision_matches(&settings, ""));
        assert!(vision_matches(&settings, "bottom"));
        assert!(vision_matches(&settings, "threshold"));
        assert!(vision_matches(&settings, "binary"));
        assert!(!vision_matches(&settings, "missing"));
    }

    #[test]
    fn formats_stage_properties_and_assignments_for_details() {
        let settings = sample_settings();
        let stage = &settings.pipeline.as_ref().unwrap().stages[0];
        let properties = format_stage_properties(&stage.properties);
        assert!(properties.contains("threshold = 120"));
        assert_eq!(format_parameter_assignments(&[]), "none");
        assert_eq!(vision_unknown_stage_count(&settings), 0);
    }
}
