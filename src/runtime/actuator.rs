//! Shared strict actuator resolution for offline previews.
use crate::{
    gcode::GcodeConfiguration,
    routes::BooleanActuation,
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
    let id = xml::required(actuator, "id")?;
    unique(owner, "actuators", "id", id)?;
    ensure!(
        actuator.attribute("class") == Some("org.openpnp.machine.reference.ReferenceActuator")
            && actuator.attribute("value-type") == Some("Boolean")
            && !xml::bool_attr(actuator, "interlock-actuator", false)?,
        "expected a Boolean ReferenceActuator without interlocks"
    );
    let driver_id = xml::required(actuator, "driver-id")?;
    let index = actuator
        .attribute("index")
        .unwrap_or("0")
        .parse()
        .context("invalid actuator index")?;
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
