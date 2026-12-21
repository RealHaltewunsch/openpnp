//! Shared strict actuator resolution for offline previews.
use crate::{
    gcode::GcodeConfiguration,
    model::{ReferenceActuator, ReferenceCamera},
    routes::{BooleanActuation, FeederActuation, NumericActuation, StringActuation},
    xml::{self, Element},
};
use anyhow::{Context, Result, ensure};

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
pub(super) fn boolean_actuation(
    model: &ReferenceActuator,
    gcode: &GcodeConfiguration,
) -> Result<[BooleanActuation; 2]> {
    validate_actuator(model, "Boolean")?;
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
    ensure!(
        model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
            && model.value_type.as_str() == value_type
            && !model.interlock_actuator,
        "expected a {value_type} ReferenceActuator without interlocks"
    );
    Ok(())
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
