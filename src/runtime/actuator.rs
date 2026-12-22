//! Shared strict actuator resolution for offline previews.
#[cfg(feature = "controller")]
use std::path::Path;

use crate::{
    gcode::GcodeConfiguration,
    model::{ActuatorValueType, ReferenceActuator, ReferenceCamera, ReferenceMachine},
    routes::{BooleanActuation, FeederActuation, NumericActuation, StringActuation},
    xml::{self, Element},
};
use anyhow::{Context, Result, bail, ensure};

pub(super) fn unique<'a, 'b>(
    parent: Element<'a, 'b>,
    group: &str,
    key: &str,
    value: &str,
) -> Result<Element<'a, 'b>> {
    let mut matches =
        xml::elements(parent, group).filter(|node| node.attribute(key) == Some(value));
    let node = matches
        .next()
        .with_context(|| format!("missing {group} entry with {key} {value:?}"))?;
    ensure!(
        matches.next().is_none(),
        "ambiguous {group} entry with {key} {value:?}"
    );
    Ok(node)
}

pub(super) fn boolean_actuator(
    owner: Element<'_, '_>,
    name: &str,
    gcode: &GcodeConfiguration,
) -> Result<[BooleanActuation; 2]> {
    let actuator = unique(owner, "actuators", "name", name)?;
    boolean_actuator_node(owner, actuator, gcode)
}

pub(super) fn boolean_actuator_node(
    owner: Element<'_, '_>,
    actuator: Element<'_, '_>,
    gcode: &GcodeConfiguration,
) -> Result<[BooleanActuation; 2]> {
    let model = checked_actuator(owner, actuator)?;
    boolean_actuation(&model, gcode)
}

/// Parse one actuator and reject duplicate IDs across the machine and heads.
pub(super) fn checked_actuator(
    owner: Element<'_, '_>,
    actuator: Element<'_, '_>,
) -> Result<ReferenceActuator> {
    let model = ReferenceActuator::parse_with_head(actuator, None)?;
    ensure_unique_actuator(owner, &model)?;
    Ok(model)
}

/// Validate a parsed actuator model as one Boolean ReferenceActuator and
/// render its configured G-code commands.
fn driverless_boolean(model: &ReferenceActuator, on: bool) -> BooleanActuation {
    BooleanActuation {
        driver_id: String::new(),
        actuator_id: model.id.clone(),
        on,
        commands: Vec::new(),
        dwell_ms: 0,
    }
}

pub(super) fn boolean_actuation(
    model: &ReferenceActuator,
    gcode: &GcodeConfiguration,
) -> Result<[BooleanActuation; 2]> {
    validate_actuator(model, "Boolean")?;
    if model.value_type == ActuatorValueType::Profile || model.is_http_actuator() {
        return Ok([
            driverless_boolean(model, false),
            driverless_boolean(model, true),
        ]);
    }
    let name = model.name.as_deref().context("<actuator> requires name")?;
    let driver_id = model
        .driver_id
        .as_deref()
        .context("<actuator> requires driver-id")?;
    let [off, on] = gcode.boolean_commands(driver_id, &model.id, name, model.index)?;
    let action = |on, commands| BooleanActuation {
        driver_id: driver_id.into(),
        actuator_id: model.id.clone(),
        on,
        commands,
        dwell_ms: 0,
    };
    Ok([action(false, off), action(true, on)])
}

/// Validate a parsed actuator model as one Double ReferenceActuator and render
/// its configured G-code commands.
pub(super) fn numeric_actuation(
    model: &ReferenceActuator,
    value: f64,
    gcode: &GcodeConfiguration,
) -> Result<NumericActuation> {
    validate_actuator(model, "Double")?;
    if model.is_http_actuator() {
        return Ok(NumericActuation {
            driver_id: String::new(),
            actuator_id: model.id.clone(),
            value,
            commands: Vec::new(),
        });
    }
    let name = model.name.as_deref().context("<actuator> requires name")?;
    let driver_id = model
        .driver_id
        .as_deref()
        .context("<actuator> requires driver-id")?;
    Ok(NumericActuation {
        driver_id: driver_id.into(),
        actuator_id: model.id.clone(),
        value,
        commands: gcode.numeric_actuator_commands(
            driver_id,
            &model.id,
            name,
            model.index,
            value,
        )?,
    })
}

/// Validate a parsed actuator model as one String ReferenceActuator and render
/// its configured G-code commands.
pub(super) fn string_actuation(
    model: &ReferenceActuator,
    value: &str,
    gcode: &GcodeConfiguration,
) -> Result<StringActuation> {
    validate_actuator(model, "String")?;
    if model.value_type == ActuatorValueType::Profile {
        let profiles = model.actuator_profiles.as_ref().with_context(|| {
            format!("Profile actuator {:?} requires actuator-profiles", model.id)
        })?;
        crate::routes::actuator_runtime::select_actuator_profile(profiles, Some(value), None)?;
        return Ok(StringActuation {
            driver_id: String::new(),
            actuator_id: model.id.clone(),
            value: value.to_owned(),
            commands: Vec::new(),
        });
    }
    if model.is_http_actuator() {
        return Ok(StringActuation {
            driver_id: String::new(),
            actuator_id: model.id.clone(),
            value: value.to_owned(),
            commands: Vec::new(),
        });
    }
    let name = model.name.as_deref().context("<actuator> requires name")?;
    let driver_id = model
        .driver_id
        .as_deref()
        .context("<actuator> requires driver-id")?;
    Ok(StringActuation {
        driver_id: driver_id.into(),
        actuator_id: model.id.clone(),
        value: value.to_owned(),
        commands: gcode.string_actuator_commands(driver_id, &model.id, name, model.index, value)?,
    })
}

fn validate_actuator(model: &ReferenceActuator, value_type: &str) -> Result<()> {
    if model.is_script_actuator() {
        crate::routes::actuator_runtime::require_script_support(model)?;
    }
    if model.is_thermistor_actuator() {
        bail!(
            "ThermistorToLinearSensorActuator {:?} can only read, not actuate",
            model.id
        );
    }
    if model.value_type == ActuatorValueType::Profile {
        ensure!(
            model.actuator_profiles.is_some(),
            "Profile actuator {:?} requires actuator-profiles",
            model.id
        );
        ensure!(
            matches!(
                model.short_class_name(),
                Some("ReferenceActuator" | "HttpActuator")
            ) && !model.interlock_actuator,
            "expected a Profile ReferenceActuator without interlocks"
        );
        ensure!(
            value_type != "Double",
            "Profile actuator {:?} cannot be actuated with a Double value",
            model.id
        );
        return Ok(());
    }
    if model.is_http_actuator() {
        ensure!(
            model.value_type.as_str() == value_type && !model.interlock_actuator,
            "expected a {value_type} HttpActuator without interlocks"
        );
        return Ok(());
    }
    ensure!(
        model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
            && model.value_type.as_str() == value_type
            && !model.interlock_actuator,
        "expected a {value_type} ReferenceActuator without interlocks"
    );
    Ok(())
}

/// Build the Boolean output pair for an interlock actuator. Unlike normal
/// role outputs, interlock actuators are explicitly marked `interlock-actuator`.
pub(super) fn interlock_boolean_actuation(
    model: &ReferenceActuator,
    gcode: &GcodeConfiguration,
) -> Result<[BooleanActuation; 2]> {
    if model.is_script_actuator() {
        crate::routes::actuator_runtime::require_script_support(model)?;
    }
    if model.is_thermistor_actuator() {
        bail!(
            "ThermistorToLinearSensorActuator {:?} can only read, not actuate",
            model.id
        );
    }
    if model.value_type == ActuatorValueType::Profile {
        ensure!(
            model.actuator_profiles.is_some(),
            "Profile actuator {:?} requires actuator-profiles",
            model.id
        );
        return Ok([
            driverless_boolean(model, false),
            driverless_boolean(model, true),
        ]);
    }
    if model.is_http_actuator() {
        ensure!(
            model.value_type == ActuatorValueType::Boolean,
            "expected a Boolean HttpActuator for interlock actuator {:?}",
            model.id
        );
        return Ok([
            driverless_boolean(model, false),
            driverless_boolean(model, true),
        ]);
    }
    ensure!(
        model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
            && model.value_type == ActuatorValueType::Boolean,
        "expected a Boolean ReferenceActuator for interlock actuator {:?}",
        model.id
    );
    let name = model.name.as_deref().context("<actuator> requires name")?;
    let driver_id = model
        .driver_id
        .as_deref()
        .context("<actuator> requires driver-id")?;
    let [off, on] = gcode.boolean_commands(driver_id, &model.id, name, model.index)?;
    Ok([
        BooleanActuation {
            driver_id: driver_id.into(),
            actuator_id: model.id.clone(),
            on: false,
            commands: off,
            dwell_ms: 0,
        },
        BooleanActuation {
            driver_id: driver_id.into(),
            actuator_id: model.id.clone(),
            on: true,
            commands: on,
            dwell_ms: 0,
        },
    ])
}

#[cfg(feature = "controller")]
pub(super) struct InterlockBinding {
    pub(super) actuator_id: String,
    pub(super) actuator_name: String,
    pub(super) monitor: crate::model::ActuatorInterlockMonitor,
    pub(super) axis_ids: Vec<String>,
    pub(super) conditional_actuator_id: Option<String>,
    pub(super) confirm_query: Option<crate::controller::ActuatorQuery>,
    pub(super) signal_actions: Option<[BooleanActuation; 2]>,
}

/// Load all configured axis interlock monitors and preflight their
/// confirmation reads or signal actuations.
#[cfg(feature = "controller")]
pub(super) fn load_interlocks(
    machine_xml: &Path,
    driver_id: &str,
) -> Result<Vec<InterlockBinding>> {
    use crate::model::ActuatorInterlockType;
    use std::collections::HashSet;

    let gcode = GcodeConfiguration::load(machine_xml)?;
    let (models, axes) = xml::read(machine_xml, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        Ok((
            ReferenceMachine::saved_actuators(machine)?,
            ReferenceMachine::saved_axes(machine)?,
        ))
    })?;
    let known_ids: HashSet<String> = models.iter().map(|model| model.id.clone()).collect();
    let known_axes: HashSet<String> = axes.iter().map(|axis| axis.id.clone()).collect();
    let mut bindings = Vec::new();
    for model in &models {
        let Some(monitor) = model.interlock_monitor.clone() else {
            continue;
        };
        let Some(kind) = monitor.interlock_type else {
            continue;
        };
        if kind == ActuatorInterlockType::None {
            continue;
        }
        let axis_ids: Vec<String> = [
            monitor.interlock_axis1_id.as_deref(),
            monitor.interlock_axis2_id.as_deref(),
            monitor.interlock_axis3_id.as_deref(),
            monitor.interlock_axis4_id.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
        for id in &axis_ids {
            ensure!(
                known_axes.contains(id),
                "interlock actuator {:?} references unknown axis {id:?}",
                model.id
            );
        }
        let conditional_actuator_id = monitor
            .conditional_actuator_id
            .clone()
            .filter(|id| !id.trim().is_empty());
        if let Some(id) = &conditional_actuator_id {
            ensure!(
                known_ids.contains(id),
                "interlock actuator {:?} references unknown conditional actuator {id:?}",
                model.id
            );
        }
        let (confirm_query, signal_actions) = match kind {
            ActuatorInterlockType::ConfirmInRangeBeforeAxesMove
            | ActuatorInterlockType::ConfirmInRangeAfterAxesMove
            | ActuatorInterlockType::ConfirmMatchBeforeAxesMove
            | ActuatorInterlockType::ConfirmMatchAfterAxesMove => {
                if monitor.confirmation_by_regex && kind.is_reading_string() {
                    let pattern = monitor.confirmation_pattern.as_deref().unwrap_or("");
                    regex::Regex::new(&format!("^(?:{pattern})$")).with_context(|| {
                        format!("invalid interlock confirmation pattern {pattern:?}")
                    })?;
                }
                let query = crate::controller::ActuatorQuery::load(machine_xml, &model.id)?;
                query.validate_live(driver_id)?;
                (Some(query), None)
            }
            ActuatorInterlockType::SignalAxesMoving
            | ActuatorInterlockType::SignalAxesStandingStill => {
                (None, Some(interlock_boolean_actuation(model, &gcode)?))
            }
            _ => (None, None),
        };
        bindings.push(InterlockBinding {
            actuator_id: model.id.clone(),
            actuator_name: model.name.clone().unwrap_or_else(|| model.id.clone()),
            monitor,
            axis_ids,
            conditional_actuator_id,
            confirm_query,
            signal_actions,
        });
    }
    Ok(bindings)
}

fn actuator_models(owner: Element<'_, '_>) -> Result<Vec<ReferenceActuator>> {
    // G-code templates address actuators by ID without a head qualifier.
    let machine =
        xml::child(owner.document().root_element(), "machine").context("missing machine")?;
    let mut models = Vec::new();
    for actuator in xml::elements(machine, "actuators") {
        models.push(ReferenceActuator::parse_with_head(actuator, None)?);
    }
    for head in xml::elements(machine, "heads") {
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        for actuator in xml::elements(head, "actuators") {
            models.push(ReferenceActuator::parse_with_head(
                actuator,
                head_id.clone(),
            )?);
        }
    }
    Ok(models)
}

fn ensure_unique_actuator(owner: Element<'_, '_>, model: &ReferenceActuator) -> Result<()> {
    let count = actuator_models(owner)?
        .iter()
        .filter(|other| other.id == model.id)
        .count();
    ensure!(
        count == 1,
        "ambiguous actuator ID {:?} across machine and heads",
        model.id
    );
    Ok(())
}

/// Catch both direct actuator reuse and different IDs resolving to identical
/// command sequences on one driver. Feed and post-pick may share a channel.
pub(super) fn check_roles(run: &super::JobRun) -> Result<()> {
    use super::PreviewEvent::*;
    use std::collections::HashMap;
    let mut ids = HashMap::new();
    let mut commands = HashMap::new();
    let mut nozzle_valves = HashMap::new();
    for index in 0..run.total_operations() {
        let step = run.step_preview(index).context("missing preview step")?;
        for event in step.events() {
            let (id, driver, output, role) = match event {
                Pump(a) => (&a.actuator_id, &a.driver_id, &a.commands, "pump"),
                Vacuum(a) => {
                    let nozzle = &step.route.context("vacuum without route")?.nozzle_id;
                    let previous = nozzle_valves.entry(&a.actuator_id).or_insert(nozzle);
                    ensure!(
                        *previous == nozzle,
                        "vacuum actuator {} shared by active nozzles {previous} and {nozzle}",
                        a.actuator_id
                    );
                    (&a.actuator_id, &a.driver_id, &a.commands, "vacuum valve")
                }
                Feed(FeederActuation::Boolean(a)) | PostPick(FeederActuation::Boolean(a)) => {
                    (&a.actuator_id, &a.driver_id, &a.commands, "feeder")
                }
                Feed(FeederActuation::Numeric(a)) | PostPick(FeederActuation::Numeric(a)) => {
                    (&a.actuator_id, &a.driver_id, &a.commands, "feeder")
                }
                Feed(FeederActuation::String(a)) | PostPick(FeederActuation::String(a)) => {
                    (&a.actuator_id, &a.driver_id, &a.commands, "feeder")
                }
                _ => continue,
            };
            let id = id.as_str();
            let previous = ids.entry(id).or_insert(role);
            ensure!(
                *previous == role,
                "actuator {id} assigned to both {previous} and {role}"
            );
            ensure!(
                driver.is_empty() == output.is_empty(),
                "actuator {id} has an incomplete driverless output"
            );
            if driver.is_empty() {
                continue;
            }
            let key = (driver.as_str(), output.as_slice());
            let (previous, previous_id) = commands.entry(key).or_insert((role, id));
            ensure!(
                *previous == role,
                "identical commands for {previous} and {role} on driver {}",
                driver
            );
            if matches!(event, Vacuum(_)) {
                ensure!(
                    *previous_id == id,
                    "identical vacuum commands for actuators {previous_id} and {id} on driver {}",
                    driver
                );
            }
        }
    }
    Ok(())
}

#[cfg(feature = "controller")]
pub(super) struct CameraLight {
    pub(super) on: Option<BooleanActuation>,
    pub(super) off: Option<BooleanActuation>,
}

#[cfg(feature = "controller")]
impl CameraLight {
    pub(super) fn load(
        machine: Element<'_, '_>,
        camera: Element<'_, '_>,
        driver_id: &str,
        gcode: &GcodeConfiguration,
    ) -> Result<Self> {
        let model = ReferenceCamera::parse(camera, None)?;
        Self::from_model(machine, &model, driver_id, gcode)
    }

    pub(super) fn from_model(
        machine: Element<'_, '_>,
        model: &ReferenceCamera,
        driver_id: &str,
        gcode: &GcodeConfiguration,
    ) -> Result<Self> {
        use crate::controller::validate_camera_light;
        let before = model.before_capture_light_on;
        let after = model.after_capture_light_off;
        let mut light_on = None;
        let mut light_off = None;
        if let Some(id) = model
            .light_actuator_id
            .as_deref()
            .filter(|id| !id.is_empty() && (before || after))
        {
            let models = actuator_models(machine)?;
            let mut matching = models.iter().filter(|actuator| actuator.id == id);
            let actuator = matching
                .next()
                .with_context(|| format!("missing camera light actuator {id}"))?;
            ensure!(
                matching.next().is_none(),
                "ambiguous actuator ID {id:?} across machine and heads"
            );
            let [off, on] = boolean_actuation(actuator, gcode)?;
            if before {
                validate_camera_light(&on, driver_id)?;
                light_on = Some(on);
            }
            if after {
                validate_camera_light(&off, driver_id)?;
                light_off = Some(off);
            }
        }

        Ok(Self {
            on: light_on,
            off: light_off,
        })
    }

    pub(super) fn capture<T>(
        &self,
        controller: &mut crate::controller::ConnectedController,
        capture: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if let Some(on) = &self.on {
            controller
                .execute_camera_light(on)
                .context("switching on the camera light")?;
        }
        let result = capture();
        if let Some(off) = &self.off {
            controller
                .execute_camera_light(off)
                .context("switching off the camera light")?;
        }
        result
    }
}
