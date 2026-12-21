//! Machine Setup panel and read-only machine structure display.

use super::*;

impl Desktop {
    pub(super) fn show_machine_setup_panel(
        &mut self,
        ui: &mut egui::Ui,
        commands: &mut CommandQueue,
    ) {
        let mut select_config = false;
        {
            ui.heading("Machine Setup");
            ui.add_space(8.0);
            #[cfg(feature = "controller")]
            {
                if let Some(directory) = self.config_directory.clone() {
                    ui.label(format!("Configuration: {}", directory.display()));
                    if ui.button("Open machine setup…").clicked() {
                        commands.push(AppCommand::OpenMachineSetup);
                    }
                    ui.small(
                        "Safe-Z jog, visual homing, fiducial measurement and passive tip change are available in the setup window.",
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
                ui.label(
                    "Machine setup actions are not available in this build because the controller feature is disabled.",
                );
            }
            ui.add_space(12.0);
            let Some(configuration) = self.configuration.as_ref() else {
                show_no_configuration(ui, self.config_directory.as_deref(), &mut select_config);
                return;
            };
            let machine = ConfigMachine::from_configuration(configuration);
            egui::ScrollArea::both().show(ui, |ui| {
                show_configured_machine(ui, &machine, configuration);
            });
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "Component wizards and editing are not ported to Rust yet. This view is read-only.",
                )
                .color(MUTED),
            );
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
    }
}

fn show_configured_machine(
    ui: &mut egui::Ui,
    machine: &ConfigMachine,
    configuration: &Configuration,
) {
    ui.heading("Machine structure");
    ui.small(format!(
        "Machine: {} ({}){}",
        machine.configured_name(),
        machine.configured_id(),
        machine
            .configured_class_name()
            .map(|class_name| format!(" · {class_name}"))
            .unwrap_or_default()
    ));
    ui.add_space(8.0);

    ui.label(RichText::new("Drivers").strong());
    if machine.configured_drivers().is_empty() {
        ui.label(RichText::new("No drivers are configured.").color(MUTED));
    } else {
        egui::Grid::new("structure_drivers")
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                ui.label(RichText::new("ID").strong());
                ui.label(RichText::new("Name").strong());
                ui.label(RichText::new("Class").strong());
                ui.label(RichText::new("Communications").strong());
                ui.end_row();
                for driver in machine.configured_drivers() {
                    ui.label(driver.configured_id());
                    ui.label(driver.configured_name());
                    ui.label(or_dash(driver.configured_class_name()));
                    ui.label(or_dash(driver.communications()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(10.0);

    ui.label(RichText::new("Axes").strong());
    if machine.configured_axes().is_empty() {
        ui.label(RichText::new("No axes are configured.").color(MUTED));
    } else {
        egui::Grid::new("structure_axes")
            .striped(true)
            .num_columns(7)
            .show(ui, |ui| {
                for header in [
                    "ID",
                    "Name",
                    "Type",
                    "Letter",
                    "Driver",
                    "Input axis",
                    "Class",
                ] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for axis in machine.configured_axes() {
                    ui.label(axis.configured_id());
                    ui.label(axis.configured_name());
                    ui.label(axis_type_label(axis.configured_axis_type()));
                    ui.label(or_dash(axis.configured_letter()));
                    ui.label(or_dash(axis.driver_id()));
                    ui.label(or_dash(axis.configured_input_axis_id()));
                    ui.label(or_dash(axis.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(10.0);

    ui.label(RichText::new("Heads").strong());
    if machine.configured_heads().is_empty() {
        ui.label(RichText::new("No heads are configured.").color(MUTED));
    } else {
        for (index, head) in machine.configured_heads().iter().enumerate() {
            ui.push_id(("machine_head", index), |ui| {
                let title = format!(
                    "Head {} ({}){}",
                    head.configured_name(),
                    head.configured_id(),
                    head.configured_class_name()
                        .map(|class_name| format!(" - {class_name}"))
                        .unwrap_or_default()
                );
                egui::CollapsingHeader::new(title)
                    .default_open(true)
                    .show(ui, |ui| {
                        show_head_nozzles(ui, index, head);
                        show_cameras(
                            ui,
                            &format!("head_cameras_{index}"),
                            head.configured_cameras(),
                        );
                        show_actuators(
                            ui,
                            &format!("head_actuators_{index}"),
                            head.configured_actuators(),
                        );
                    });
            });
        }
    }
    ui.add_space(10.0);

    show_cameras(ui, "machine_cameras", machine.configured_cameras());
    ui.add_space(10.0);
    show_actuators(ui, "machine_actuators", machine.configured_actuators());
    ui.add_space(10.0);
    show_feeder_summary(ui, machine, configuration);
    ui.add_space(10.0);
    show_nozzle_tips(ui, configuration);
    ui.add_space(10.0);
    show_reference_nozzles(ui, configuration);
    ui.add_space(10.0);
    show_reference_cameras(ui, configuration);
    ui.add_space(10.0);
    show_reference_heads(ui, configuration);
    ui.add_space(10.0);
    show_reference_actuators(ui, configuration);
    ui.add_space(10.0);
    show_reference_drivers(ui, configuration);
    ui.add_space(10.0);
    show_reference_axes(ui, configuration);
}

fn show_head_nozzles(ui: &mut egui::Ui, index: usize, head: &ConfigHead) {
    ui.label(RichText::new("Nozzles").strong());
    if head.configured_nozzles().is_empty() {
        ui.label(RichText::new("No nozzles are configured on this head.").color(MUTED));
    } else {
        egui::Grid::new(format!("head_nozzles_{index}"))
            .striped(true)
            .num_columns(6)
            .show(ui, |ui| {
                for header in [
                    "ID",
                    "Name",
                    "Class",
                    "Loaded tip",
                    "Changer",
                    "Compatible tips",
                ] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for nozzle in head.configured_nozzles() {
                    ui.label(nozzle.configured_id());
                    ui.label(nozzle.configured_name());
                    ui.label(or_dash(nozzle.configured_class_name()));
                    ui.label(or_dash(nozzle.configured_loaded_tip()));
                    ui.label(if nozzle.changer_enabled() {
                        "yes"
                    } else {
                        "no"
                    });
                    ui.label(if nozzle.compatible_tip_ids().is_empty() {
                        "-".to_owned()
                    } else {
                        nozzle.compatible_tip_ids().join(", ")
                    });
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_cameras(ui: &mut egui::Ui, id: &str, cameras: &[ConfigCamera]) {
    ui.label(RichText::new("Cameras").strong());
    if cameras.is_empty() {
        ui.label(RichText::new("No cameras are configured here.").color(MUTED));
    } else {
        egui::Grid::new(id)
            .striped(true)
            .num_columns(6)
            .show(ui, |ui| {
                for header in ["ID", "Name", "Looking", "Width", "Height", "Class"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for camera in cameras {
                    ui.label(camera.configured_id());
                    ui.label(camera.configured_name());
                    ui.label(looking_label(camera.configured_looking()));
                    ui.label(camera.configured_width().to_string());
                    ui.label(camera.configured_height().to_string());
                    ui.label(or_dash(camera.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_actuators(ui: &mut egui::Ui, id: &str, actuators: &[ConfigActuator]) {
    ui.label(RichText::new("Actuators").strong());
    if actuators.is_empty() {
        ui.label(RichText::new("No actuators are configured here.").color(MUTED));
    } else {
        egui::Grid::new(id)
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                for header in ["ID", "Name", "Driver", "Class"] {
                    ui.label(RichText::new(header).strong());
                }
                ui.end_row();
                for actuator in actuators {
                    ui.label(actuator.configured_id());
                    ui.label(actuator.configured_name());
                    ui.label(or_dash(actuator.configured_driver_id()));
                    ui.label(or_dash(actuator.configured_class_name()));
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
}

fn show_feeder_summary(ui: &mut egui::Ui, machine: &ConfigMachine, configuration: &Configuration) {
    ui.label(RichText::new("Feeders").strong());
    let feeders = sorted_configured_feeders(machine);
    let details = feeder_display_details(configuration);
    if feeders.is_empty() {
        ui.label(RichText::new("No enabled feeders are configured.").color(MUTED));
        return;
    }
    egui::Grid::new("structure_feeders")
        .striped(true)
        .num_columns(8)
        .show(ui, |ui| {
            for header in [
                "ID",
                "Name",
                "Part",
                "Class/type",
                "Feed options",
                "Enabled",
                "Feed retries",
                "Pick retries",
            ] {
                ui.label(RichText::new(header).strong());
            }
            ui.end_row();
            for feeder in &feeders {
                let detail = details.get(feeder.configured_id());
                ui.label(feeder.configured_id());
                ui.label(feeder.configured_name());
                ui.label(or_dash(feeder.configured_part_id()));
                ui.label(or_dash(
                    detail.and_then(|detail| detail.class_name.as_deref()),
                ));
                ui.label(or_dash(
                    detail.and_then(|detail| detail.feed_options.as_deref()),
                ));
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
    for (index, feeder) in feeders.iter().enumerate() {
        let Some(detail) = details.get(feeder.configured_id()) else {
            continue;
        };
        let mut parts = Vec::new();
        if let Some(location) = &detail.location {
            parts.push(format!("pick location {location}"));
        }
        parts.extend(detail.saved_state.iter().cloned());
        if parts.is_empty() {
            continue;
        }
        ui.push_id(("feeder_saved_state", index), |ui| {
            egui::CollapsingHeader::new(format!(
                "Saved feeder state: {} ({})",
                feeder.configured_id(),
                feeder.configured_name()
            ))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(parts.join("; "));
            });
        });
    }
}

fn show_nozzle_tips(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Nozzle tips").strong());
    let tips = sorted_nozzle_tips(configuration);
    if tips.is_empty() {
        ui.label(RichText::new("No nozzle tips are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} nozzle tip(s) in machine.xml", tips.len()));
    for (index, tip) in tips.iter().enumerate() {
        ui.push_id(("nozzle_tip", index), |ui| {
            let name = tip.name.as_deref().unwrap_or("-");
            let title = format!("{} ({}) — {}", name, tip.id, format_nozzle_tip_summary(tip));
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(tip.class_name.as_deref())));
                    ui.label(format!("Changer: {}", format_nozzle_tip_changer(tip)));
                    ui.label(format!(
                        "Part detection: {}",
                        format_nozzle_tip_part_detection(tip)
                    ));
                    ui.label(format!(
                        "Calibration: {}",
                        format_nozzle_tip_calibration(tip)
                    ));
                    match tip.vision_calibration_location() {
                        Some(location) => ui.label(format!(
                            "Vision calibration location: {}",
                            format_model_location(location)
                        )),
                        None => ui
                            .label(RichText::new("Vision calibration location: none").color(MUTED)),
                    };
                });
        });
    }
}

fn show_reference_nozzles(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference nozzles").strong());
    let nozzles = sorted_reference_nozzles(configuration);
    if nozzles.is_empty() {
        ui.label(RichText::new("No reference nozzles are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference nozzle(s) in machine.xml",
        nozzles.len()
    ));
    for (index, nozzle) in nozzles.iter().enumerate() {
        ui.push_id(("reference_nozzle", index), |ui| {
            let name = nozzle.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                nozzle.id,
                format_reference_nozzle_summary(nozzle)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(nozzle.class_name.as_deref()),
                        or_dash(nozzle.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Axes and offsets: {}",
                        format_reference_nozzle_axes(nozzle)
                    ));
                    ui.label(format!(
                        "Actuators and changer: {}",
                        format_reference_nozzle_actuators(nozzle)
                    ));
                    let compatible = if nozzle.compatible_nozzle_tip_ids.is_empty() {
                        "-".to_owned()
                    } else {
                        nozzle.compatible_nozzle_tip_ids.join(", ")
                    };
                    ui.label(format!("Compatible tips: {compatible}"));
                    if nozzle.bottom_camera_offsets.is_empty() {
                        ui.label(RichText::new("Bottom camera offsets: none").color(MUTED));
                    } else {
                        let mut offsets: Vec<_> = nozzle.bottom_camera_offsets.iter().collect();
                        offsets.sort_unstable_by(|left, right| left.0.cmp(right.0));
                        for (camera_id, offset) in offsets {
                            ui.label(format!(
                                "Bottom camera offset {camera_id}: {}",
                                format_model_location(*offset)
                            ));
                        }
                    }
                });
        });
    }
}

fn show_reference_cameras(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference cameras").strong());
    let cameras = sorted_reference_cameras(configuration);
    if cameras.is_empty() {
        ui.label(RichText::new("No reference cameras are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference camera(s) in machine.xml",
        cameras.len()
    ));
    for (index, camera) in cameras.iter().enumerate() {
        ui.push_id(("reference_camera", index), |ui| {
            let name = camera.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                camera.id,
                format_reference_camera_summary(camera)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(camera.class_name.as_deref()),
                        or_dash(camera.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Mounting: {}",
                        format_reference_camera_mounting(camera)
                    ));
                    ui.label(format!(
                        "Optics: {}",
                        format_reference_camera_optics(camera)
                    ));
                    ui.label(format!(
                        "Transform and light: {}",
                        format_reference_camera_transform(camera)
                    ));
                    ui.label(format!(
                        "Capture: {}",
                        format_reference_camera_capture(camera)
                    ));
                    ui.label(format!(
                        "Settling: {}",
                        format_reference_camera_settling(camera)
                    ));
                    ui.label(format!(
                        "Calibration: {}",
                        format_reference_camera_calibration(camera)
                    ));
                });
        });
    }
}

fn show_reference_heads(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference heads").strong());
    let heads = sorted_reference_heads(configuration);
    if heads.is_empty() {
        ui.label(RichText::new("No reference heads are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} reference head(s) in machine.xml", heads.len()));
    for (index, head) in heads.iter().enumerate() {
        ui.push_id(("reference_head", index), |ui| {
            let name = head.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                head.id,
                format_reference_head_summary(head)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(head.class_name.as_deref())));
                    ui.label(format!(
                        "Homing and pump: {}",
                        format_reference_head_homing(head)
                    ));
                    ui.label(format!(
                        "Park and limits: {}",
                        format_reference_head_limits(head)
                    ));
                    ui.label(format!(
                        "Fiducials: {}",
                        format_reference_head_fiducials(head)
                    ));
                    ui.label(format!(
                        "Nozzle solution and children: {}",
                        format_reference_head_children(head)
                    ));
                });
        });
    }
}

fn show_reference_actuators(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference actuators").strong());
    let actuators = sorted_reference_actuators(configuration);
    if actuators.is_empty() {
        ui.label(RichText::new("No reference actuators are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference actuator(s) in machine.xml",
        actuators.len()
    ));
    for (index, actuator) in actuators.iter().enumerate() {
        ui.push_id(("reference_actuator", index), |ui| {
            let name = actuator.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                actuator.id,
                format_reference_actuator_summary(actuator)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; head: {}",
                        or_dash(actuator.class_name.as_deref()),
                        or_dash(actuator.head_id.as_deref())
                    ));
                    ui.label(format!(
                        "Driver and values: {}",
                        format_reference_actuator_values(actuator)
                    ));
                    ui.label(format!(
                        "Coordination: {}",
                        format_reference_actuator_coordination(actuator)
                    ));
                    ui.label(format!(
                        "Interlock: {}",
                        format_reference_actuator_interlock(actuator)
                    ));
                    ui.label(format!(
                        "Machine states: {}",
                        format_reference_actuator_states(actuator)
                    ));
                    ui.label(format!(
                        "Axes and offsets: {}",
                        format_reference_actuator_axes(actuator)
                    ));
                    ui.label(format!(
                        "Profiles: {}",
                        format_reference_actuator_profiles(actuator)
                    ));
                });
        });
    }
}

fn show_reference_drivers(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference drivers").strong());
    let drivers = sorted_reference_drivers(configuration);
    if drivers.is_empty() {
        ui.label(RichText::new("No reference drivers are configured.").color(MUTED));
        return;
    }
    ui.small(format!(
        "{} reference driver(s) in machine.xml",
        drivers.len()
    ));
    for (index, driver) in drivers.iter().enumerate() {
        ui.push_id(("reference_driver", index), |ui| {
            let name = driver.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                driver.id,
                format_reference_driver_summary(driver)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!("Class: {}", or_dash(driver.class_name.as_deref())));
                    ui.label(format!(
                        "Communications: {}",
                        format_reference_driver_communications(driver)
                    ));
                    ui.label(format!(
                        "Motion and rates: {}",
                        format_reference_driver_motion_rates(driver)
                    ));
                    ui.label(format!(
                        "Async settings: {}",
                        format_reference_driver_async(driver)
                    ));
                    ui.label(format!(
                        "Commands: {}",
                        format_reference_driver_commands(driver)
                    ));
                    ui.label(format!(
                        "Axis bindings: {}",
                        format_reference_driver_axes(driver)
                    ));
                });
        });
    }
}

fn show_reference_axes(ui: &mut egui::Ui, configuration: &Configuration) {
    ui.label(RichText::new("Reference axes").strong());
    let axes = sorted_reference_axes(configuration);
    if axes.is_empty() {
        ui.label(RichText::new("No reference axes are configured.").color(MUTED));
        return;
    }
    ui.small(format!("{} reference axis/axes in machine.xml", axes.len()));
    for (index, axis) in axes.iter().enumerate() {
        ui.push_id(("reference_axis", index), |ui| {
            let name = axis.name.as_deref().unwrap_or("-");
            let title = format!(
                "{} ({}) — {}",
                name,
                axis.id,
                format_reference_axis_summary(axis)
            );
            egui::CollapsingHeader::new(title)
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(format!(
                        "Class: {}; kind: {}",
                        or_dash(axis.class_name.as_deref()),
                        axis_kind_label(axis.kind)
                    ));
                    ui.label(format!(
                        "Motion and rates: {}",
                        format_reference_axis_motion(axis)
                    ));
                    ui.label(format!(
                        "Limits and safe zone: {}",
                        format_reference_axis_limits(axis)
                    ));
                    ui.label(format!(
                        "Backlash and homing: {}",
                        format_reference_axis_backlash(axis)
                    ));
                    ui.label(format!(
                        "Linear transform: {}",
                        format_reference_axis_transform(axis)
                    ));
                    ui.label(format!(
                        "Mapped and cam: {}",
                        format_reference_axis_mapped_cam(axis)
                    ));
                });
        });
    }
}
