//! Saved `<machine>` settings that are not part of a component model.
//!
//! The Java `ReferenceMachine` stores the speed factor as a machine attribute.
//! Feed previews read it through this model instead of reaching into raw XML.

use std::path::Path;

use anyhow::{Result, ensure};

use super::{ReferenceActuator, ReferenceAxis, ReferenceHead};
use crate::xml::{self, Element};

/// Common saved fields of `org.openpnp.machine.reference.ReferenceMachine`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceMachine {
    pub class_name: Option<String>,
    /// Machine speed factor applied to configured feeder feed rates.
    pub speed: f64,
}

impl ReferenceMachine {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("machine.xml"), source, "machine", Self::parse)
    }

    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let class_name = entry
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let speed = xml::number_attr(entry, "speed", 1.0)?;
        ensure!(
            speed.is_finite() && speed > 0.0,
            "machine speed must be finite and positive"
        );
        Ok(Self { class_name, speed })
    }

    /// Parse all saved machine and head actuators in machine.xml order.
    pub(crate) fn saved_actuators(machine: Element<'_, '_>) -> Result<Vec<ReferenceActuator>> {
        let mut models = Vec::new();
        for actuator in xml::elements(machine, "actuators") {
            models.push(ReferenceActuator::parse_with_head(actuator, None)?);
        }
        for head in xml::elements(machine, "heads") {
            let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
            for actuator in xml::elements(head, "actuators") {
                models.push(ReferenceActuator::parse_with_head(
                    actuator,
                    Some(head_model.id.clone()),
                )?);
            }
        }
        Ok(models)
    }

    /// Parse all saved machine axes in machine.xml order.
    pub(crate) fn saved_axes(machine: Element<'_, '_>) -> Result<Vec<ReferenceAxis>> {
        xml::elements(machine, "axes")
            .map(ReferenceAxis::parse)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_saved_machine_speed_and_class() {
        let machine = ReferenceMachine::from_xml(
            r#"<machine class="org.openpnp.machine.reference.ReferenceMachine" speed="0.5"/>"#,
        )
        .unwrap();
        assert_eq!(machine.speed, 0.5);
        assert_eq!(
            machine.class_name.as_deref(),
            Some("org.openpnp.machine.reference.ReferenceMachine")
        );

        let default_speed = ReferenceMachine::from_xml("<machine/>").unwrap();
        assert_eq!(default_speed.speed, 1.0);
        assert_eq!(default_speed.class_name, None);
    }

    #[test]
    fn rejects_non_positive_or_invalid_machine_speed() {
        for source in [
            r#"<machine speed="0"/>"#,
            r#"<machine speed="-1"/>"#,
            r#"<machine speed="fast"/>"#,
            r#"<machine speed="NaN"/>"#,
        ] {
            assert!(ReferenceMachine::from_xml(source).is_err(), "{source}");
        }
    }
}
