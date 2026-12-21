//! Vision panel and vision settings/pipeline summaries.

use super::*;

impl Desktop {
    pub(super) fn show_vision_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        let mut open_camera = false;
        {
            ui.heading("Vision");
            ui.add_space(8.0);
            if ui.button("Open camera window…").clicked() {
                open_camera = true;
            }
            ui.small("The camera window contains the existing camera preview and fiducial measurement tools.");
            ui.add_space(12.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            ui.label(format!(
                "{} vision setting(s) in vision-settings.xml",
                configuration.vision_settings().len()
            ));
            ui.small(format!("Stage catalog: {}", vision_catalog_summary()));
            if configuration.vision_settings().is_empty() {
                ui.label(
                    RichText::new("No vision settings are defined in vision-settings.xml.")
                        .color(MUTED),
                );
            } else {
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("vision_settings_table")
                        .striped(true)
                        .num_columns(6)
                        .show(ui, |ui| {
                            for header in
                                ["ID", "Name", "Enabled", "Kind", "Class", "Pipeline stages"]
                            {
                                ui.label(RichText::new(header).strong());
                            }
                            ui.end_row();
                            for settings in configuration.vision_settings() {
                                ui.label(&settings.id);
                                ui.label(settings.name.as_deref().unwrap_or("-"));
                                ui.label(if settings.enabled { "yes" } else { "no" });
                                ui.label(vision_settings_kind_label(&settings.kind));
                                ui.label(settings.class_name.as_deref().unwrap_or("-"));
                                ui.label(vision_stage_count(settings).to_string());
                                ui.end_row();
                            }
                        });
                });
                ui.add_space(8.0);
                for (index, settings) in configuration.vision_settings().iter().enumerate() {
                    ui.push_id(("vision_settings_details", index), |ui| {
                        let title = format!(
                            "{} — {} stage(s), {} parameter assignment(s)",
                            settings.id,
                            vision_stage_count(settings),
                            settings.pipeline_parameter_assignments.len()
                        );
                        egui::CollapsingHeader::new(title)
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.label(format_vision_pipeline_summary(settings));
                                if let Some(pipeline) = &settings.pipeline {
                                    ui.label(format_vision_pipeline_validation(pipeline));
                                }
                                match &settings.pipeline {
                                    None => {
                                        ui.label(
                                            RichText::new("No pipeline is saved for this setting.")
                                                .color(MUTED),
                                        );
                                    }
                                    Some(pipeline) if pipeline.stages.is_empty() => {
                                        ui.label(
                                            RichText::new("The saved pipeline has no stages.")
                                                .color(MUTED),
                                        );
                                    }
                                    Some(pipeline) => {
                                        egui::Grid::new(format!("vision_pipeline_stages_{index}"))
                                            .striped(true)
                                            .num_columns(7)
                                            .show(ui, |ui| {
                                                for header in [
                                                    "#",
                                                    "Stage name",
                                                    "Enabled",
                                                    "Class",
                                                    "Catalog",
                                                    "Execution",
                                                    "Properties",
                                                ] {
                                                    ui.label(RichText::new(header).strong());
                                                }
                                                ui.end_row();
                                                for (stage_index, stage) in
                                                    pipeline.stages.iter().enumerate()
                                                {
                                                    let (known, execution) =
                                                        vision_stage_catalog_status(stage);
                                                    ui.label(stage_index.to_string());
                                                    ui.label(&stage.name);
                                                    ui.label(if stage.enabled {
                                                        "yes"
                                                    } else {
                                                        "no"
                                                    });
                                                    ui.label(&stage.class_name);
                                                    ui.label(known);
                                                    ui.label(execution);
                                                    ui.label(stage.properties.len().to_string());
                                                    ui.end_row();
                                                }
                                            });
                                    }
                                }
                            });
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
