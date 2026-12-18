//! Shared strict actuator resolution for offline previews.
use crate::{
    gcode::GcodeConfiguration,
    routes::{BooleanActuation, FeederActuation, NumericActuation},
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
    let (id, name, driver_id, index) = actuator_parameters(owner, actuator, "Boolean")?;
    let [off, on] = gcode.boolean_commands(driver_id, id, name, index)?;
    let action = |on, commands| BooleanActuation {
        driver_id: driver_id.into(),
        actuator_id: id.into(),
        on,
        commands,
        dwell_ms: 0,
    };
    Ok([action(false, off), action(true, on)])
}

fn actuator_parameters<'a>(
    owner: Element<'a, '_>,
    actuator: Element<'a, '_>,
    value_type: &str,
) -> Result<(&'a str, &'a str, &'a str, i32)> {
    let name = xml::required(actuator, "name")?;
    let id = xml::required(actuator, "id")?;
    // G-code templates address actuators by ID without a head qualifier.
    let machine =
        xml::child(owner.document().root_element(), "machine").context("missing machine")?;
    let count = std::iter::once(machine)
        .chain(xml::elements(machine, "heads"))
        .flat_map(|owner| xml::elements(owner, "actuators"))
        .filter(|node| node.attribute("id") == Some(id))
        .count();
    ensure!(
        count == 1,
        "ambiguous actuator ID {id:?} across machine and heads"
    );
    ensure!(
        actuator.attribute("class") == Some("org.openpnp.machine.reference.ReferenceActuator")
            && actuator.attribute("value-type") == Some(value_type)
            && !xml::bool_attr(actuator, "interlock-actuator", false)?,
        "expected a {value_type} ReferenceActuator without interlocks"
    );
    let driver_id = xml::required(actuator, "driver-id")?;
    let index = actuator
        .attribute("index")
        .unwrap_or("0")
        .parse()
        .context("invalid actuator index")?;
    Ok((id, name, driver_id, index))
}

pub(super) fn numeric_actuator_node(
    owner: Element<'_, '_>,
    actuator: Element<'_, '_>,
    value: f64,
    gcode: &GcodeConfiguration,
) -> Result<NumericActuation> {
    let (id, name, driver_id, index) = actuator_parameters(owner, actuator, "Double")?;
    Ok(NumericActuation {
        driver_id: driver_id.into(),
        actuator_id: id.into(),
        value,
        commands: gcode.numeric_actuator_commands(driver_id, id, name, index, value)?,
    })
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
        use crate::controller::validate_camera_light;
        let before = xml::bool_attr(camera, "before-capture-light-on", true)?;
        let after = xml::bool_attr(camera, "after-capture-light-off", false)?;
        let mut light_on = None;
        let mut light_off = None;
        if let Some(id) = camera
            .attribute("light-actuator-id")
            .filter(|id| !id.is_empty() && (before || after))
        {
            let (owner, actuator) = std::iter::once(machine)
                .chain(xml::elements(machine, "heads"))
                .find_map(|owner| {
                    xml::elements(owner, "actuators")
                        .find(|actuator| actuator.attribute("id") == Some(id))
                        .map(|actuator| (owner, actuator))
                })
                .with_context(|| format!("missing camera light actuator {id}"))?;
            let [off, on] = boolean_actuator_node(owner, actuator, gcode)?;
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
