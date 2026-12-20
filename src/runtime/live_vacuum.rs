//! Vacuum confirmation for a productive run with a preloaded reference nozzle tip.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    controller::{
        ActuatorQuery, ConnectedController, shares_live_boolean_output, validate_live_boolean,
    },
    gcode::GcodeConfiguration,
    model::{
        NozzleTip, ReferenceActuator, ReferenceHead, ReferenceNozzle, VacuumMeasurementMethod,
    },
    routes::BooleanActuation,
    xml::{self, Element},
};

use super::{
    actuator::{boolean_actuator, unique},
    vacuum::shared_pump_model,
};

pub(super) struct LiveVacuum {
    nozzle_id: String,
    sensor: ActuatorQuery,
    valve: [BooleanActuation; 2],
    pump: Option<[BooleanActuation; 2]>,
    part_on: VacuumRange,
    check_before_place: bool,
    establish_part_on: bool,
    part_off: Option<PartOff>,
}

struct PartOff {
    range: VacuumRange,
    probe: Duration,
    decay: Duration,
}

impl LiveVacuum {
    #[cfg(test)]
    pub(super) fn load_all(
        machine_xml: &Path,
        nozzle_ids: &[String],
        driver_id: &str,
    ) -> Result<HashMap<String, Self>> {
        let gcode = GcodeConfiguration::load(machine_xml)?;
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let head_node = xml::elements(machine, "heads")
                .next()
                .context("machine has no default head")?;
            let head_id = head_node
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
            let head_model = ReferenceHead::parse_with_fallback_id(head_node, Some("head-0"))?;
            let pump = shared_pump_model(&head_model, |name| {
                boolean_actuator(head_node, name, &gcode)
            })?;
            for action in pump.iter().flatten() {
                validate_live_boolean(action, driver_id)?;
            }
            let mut sensor_ids = HashSet::new();
            let mut valve_ids = HashSet::new();
            let mut nozzles: HashMap<String, Self> = HashMap::new();
            for nozzle_id in nozzle_ids {
                let nozzle_node = unique(head_node, "nozzles", "id", nozzle_id)?;
                let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, head_id.clone())?;
                ensure!(
                    nozzle.class_name.as_deref()
                        == Some("org.openpnp.machine.reference.ReferenceNozzle"),
                    "live vacuum confirmation requires a ReferenceNozzle"
                );
                ensure_no_duplicate_children(nozzle_node, "vacuum-sense-actuator-name")?;
                ensure_no_duplicate_children(nozzle_node, "vacuum-actuator-name")?;
                let tip_id = nozzle
                    .current_nozzle_tip_id
                    .as_deref()
                    .context("<nozzle> requires current-nozzle-tip-id")?;
                let tip_node = unique(machine, "nozzle-tips", "id", tip_id)?;
                let tip = NozzleTip::parse(tip_node)?;
                let sensor_name = nozzle
                    .vacuum_sense_actuator_name
                    .as_deref()
                    .context("nozzle has no vacuum sensing actuator")?;
                let sensor_node = unique(head_node, "actuators", "name", sensor_name)?;
                let sensor_model =
                    ReferenceActuator::parse_with_head(sensor_node, head_id.clone())?;
                let sensor_id = sensor_model.id.clone();
                ensure!(
                    sensor_ids.insert(sensor_id.clone()),
                    "live nozzles share vacuum sensor {sensor_id}"
                );
                let valve_name = nozzle
                    .vacuum_actuator_name
                    .as_deref()
                    .context("nozzle has no vacuum actuator")?;
                let valve = boolean_actuator(head_node, valve_name, &gcode)?;
                ensure!(
                    valve_ids.insert(valve[0].actuator_id.clone()),
                    "live nozzles share vacuum valve {}",
                    valve[0].actuator_id
                );
                let sensor = ActuatorQuery::load(machine_xml, &sensor_id)?;
                sensor.validate_live(driver_id)?;
                for existing in nozzles.values() {
                    ensure!(
                        !sensor.shares_live_input(&existing.sensor)?,
                        "nozzles {nozzle_id} and {} query the same vacuum sensor input",
                        existing.nozzle_id
                    );
                }
                for action in &valve {
                    validate_live_boolean(action, driver_id)?;
                }
                for existing in nozzles.values() {
                    ensure!(
                        !shares_live_boolean_output(&valve, &existing.valve)?,
                        "nozzles {nozzle_id} and {} use the same vacuum valve output",
                        existing.nozzle_id
                    );
                }
                if let Some(pump) = &pump {
                    ensure!(
                        !shares_live_boolean_output(&valve, pump)?,
                        "nozzle {nozzle_id} shares a vacuum valve output with the pump"
                    );
                }
                let vacuum =
                    Self::load_nozzle(tip_node, &tip, nozzle_id, sensor, valve, pump.clone())
                        .with_context(|| format!("vacuum configuration for nozzle {nozzle_id}"))?;
                nozzles.insert(nozzle_id.clone(), vacuum);
            }
            Ok(nozzles)
        })
    }

    /// Load one vacuum configuration for each nozzle tip used by the job.
    pub(super) fn load_required(
        machine_xml: &Path,
        required: &BTreeMap<String, BTreeSet<String>>,
        driver_id: &str,
    ) -> Result<HashMap<(String, String), Self>> {
        let gcode = GcodeConfiguration::load(machine_xml)?;
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let head_node = xml::elements(machine, "heads")
                .next()
                .context("machine has no default head")?;
            let head_id = head_node
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
            let head_model = ReferenceHead::parse_with_fallback_id(head_node, Some("head-0"))?;
            let pump = shared_pump_model(&head_model, |name| {
                boolean_actuator(head_node, name, &gcode)
            })?;
            for action in pump.iter().flatten() {
                validate_live_boolean(action, driver_id)?;
            }
            let mut sensor_ids = HashSet::new();
            let mut valve_ids = HashSet::new();
            let mut configured = Vec::new();
            let mut result = HashMap::new();
            for (nozzle_id, tip_ids) in required {
                if tip_ids.is_empty() {
                    continue;
                }
                let nozzle_node = unique(head_node, "nozzles", "id", nozzle_id)?;
                let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, head_id.clone())?;
                ensure!(
                    nozzle.class_name.as_deref()
                        == Some("org.openpnp.machine.reference.ReferenceNozzle"),
                    "live vacuum confirmation requires a ReferenceNozzle"
                );
                ensure_no_duplicate_children(nozzle_node, "vacuum-sense-actuator-name")?;
                ensure_no_duplicate_children(nozzle_node, "vacuum-actuator-name")?;
                let sensor_name = nozzle
                    .vacuum_sense_actuator_name
                    .as_deref()
                    .context("nozzle has no vacuum sensing actuator")?;
                let sensor_node = unique(head_node, "actuators", "name", sensor_name)?;
                let sensor_model =
                    ReferenceActuator::parse_with_head(sensor_node, head_id.clone())?;
                let sensor_id = sensor_model.id.clone();
                ensure!(
                    sensor_ids.insert(sensor_id.clone()),
                    "live nozzles share vacuum sensor {sensor_id}"
                );
                let valve_name = nozzle
                    .vacuum_actuator_name
                    .as_deref()
                    .context("nozzle has no vacuum actuator")?;
                let valve = boolean_actuator(head_node, valve_name, &gcode)?;
                ensure!(
                    valve_ids.insert(valve[0].actuator_id.clone()),
                    "live nozzles share vacuum valve {}",
                    valve[0].actuator_id
                );
                let sensor = ActuatorQuery::load(machine_xml, &sensor_id)?;
                sensor.validate_live(driver_id)?;
                for (existing_nozzle, existing_sensor, _) in &configured {
                    ensure!(
                        !sensor.shares_live_input(existing_sensor)?,
                        "nozzles {nozzle_id} and {existing_nozzle} query the same vacuum sensor input"
                    );
                }
                for action in &valve {
                    validate_live_boolean(action, driver_id)?;
                }
                for (existing_nozzle, _, existing_valve) in &configured {
                    ensure!(
                        !shares_live_boolean_output(&valve, existing_valve)?,
                        "nozzles {nozzle_id} and {existing_nozzle} use the same vacuum valve output"
                    );
                }
                if let Some(pump) = &pump {
                    ensure!(
                        !shares_live_boolean_output(&valve, pump)?,
                        "nozzle {nozzle_id} shares a vacuum valve output with the pump"
                    );
                }
                for tip_id in tip_ids {
                    let tip_node = unique(machine, "nozzle-tips", "id", tip_id)?;
                    let tip = NozzleTip::parse(tip_node)?;
                    let tip_sensor = ActuatorQuery::load(machine_xml, &sensor_id)?;
                    let vacuum = Self::load_nozzle(
                        tip_node,
                        &tip,
                        nozzle_id,
                        tip_sensor,
                        valve.clone(),
                        pump.clone(),
                    )
                    .with_context(|| {
                        format!("vacuum configuration for nozzle {nozzle_id} tip {tip_id}")
                    })?;
                    result.insert((nozzle_id.clone(), tip_id.clone()), vacuum);
                }
                configured.push((nozzle_id.clone(), sensor, valve));
            }
            Ok(result)
        })
    }

    fn load_nozzle(
        tip_node: Element<'_, '_>,
        tip: &NozzleTip,
        nozzle_id: &str,
        sensor: ActuatorQuery,
        valve: [BooleanActuation; 2],
        pump: Option<[BooleanActuation; 2]>,
    ) -> Result<Self> {
        let tip_id = tip.id.as_str();
        ensure!(
            tip.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceNozzleTip"),
            "live vacuum confirmation requires a ReferenceNozzleTip"
        );
        ensure!(
            tip.method_part_on == VacuumMeasurementMethod::Absolute,
            "tip {tip_id} requires method-part-on=Absolute for live vacuum confirmation"
        );
        let check_off = match tip.method_part_off {
            VacuumMeasurementMethod::Absolute => true,
            VacuumMeasurementMethod::None => false,
            VacuumMeasurementMethod::Difference => anyhow::bail!(
                "tip {tip_id} requires method-part-off=Absolute or None for live vacuum confirmation"
            ),
        };
        let require_check = |name: &str, enabled: bool| -> Result<()> {
            ensure!(
                enabled,
                "tip {tip_id} must enable {name} for live vacuum confirmation"
            );
            Ok(())
        };
        require_check("part-on-check-after-pick", tip.part_on_check_after_pick)?;
        let check_before_place = tip.part_on_check_before_place;
        let establish_part_on = tip.establish_part_on_level;
        let part_on = VacuumRange::load(
            tip_node,
            "vacuum-level-part-on-low",
            "vacuum-level-part-on-high",
            tip.vacuum_level_part_on_low,
            tip.vacuum_level_part_on_high,
        )?;
        let part_off = if check_off {
            require_check("part-off-check-before-pick", tip.part_off_check_before_pick)?;
            require_check("part-off-check-after-place", tip.part_off_check_after_place)?;
            ensure!(
                !tip.establish_part_off_level,
                "tip {tip_id} uses unsupported establish-part-off-level"
            );
            let range = VacuumRange::load(
                tip_node,
                "vacuum-level-part-off-low",
                "vacuum-level-part-off-high",
                tip.vacuum_level_part_off_low,
                tip.vacuum_level_part_off_high,
            )?;
            ensure!(
                part_on.high < range.low || range.high < part_on.low,
                "tip {tip_id} has overlapping PartOn and PartOff vacuum ranges"
            );
            Some(PartOff {
                range,
                probe: tip_duration(
                    tip.part_off_probing_milliseconds,
                    "part-off-probing-milliseconds",
                )?,
                decay: tip_duration(
                    tip.part_off_dwell_milliseconds,
                    "part-off-dwell-milliseconds",
                )?,
            })
        } else {
            None
        };

        Ok(Self {
            nozzle_id: nozzle_id.to_owned(),
            sensor,
            valve,
            pump,
            part_on,
            check_before_place,
            establish_part_on,
            part_off,
        })
    }

    pub(super) fn open_pick_vacuum(
        &self,
        controller: &mut ConnectedController,
        action: &BooleanActuation,
    ) -> Result<()> {
        if !self.establish_part_on {
            return controller.execute_boolean(action);
        }
        let mut valve = action.clone();
        valve.dwell_ms = 0;
        controller.execute_boolean(&valve)?;
        let started = Instant::now();
        let dwell = Duration::from_millis(u64::from(action.dwell_ms));
        loop {
            let reading = self
                .read(controller)
                .context("establishing PartOn vacuum at pick height")?;
            if self.part_on.contains(reading) {
                return Ok(());
            }
            let remaining = dwell.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                // The normal after-pick measurement confirms the held part after retraction.
                return Ok(());
            }
            thread::sleep(remaining.min(Duration::from_millis(10)));
            if started.elapsed() >= dwell {
                return Ok(());
            }
        }
    }

    pub(super) fn check_part_on(&self, controller: &mut ConnectedController) -> Result<()> {
        let reading = self.read(controller).context("reading PartOn vacuum")?;
        self.part_on.confirm(reading, &self.nozzle_id, "PartOn")
    }

    pub(super) fn check_part_on_before_place(
        &self,
        controller: &mut ConnectedController,
    ) -> Result<()> {
        if self.check_before_place {
            self.check_part_on(controller)?;
        }
        Ok(())
    }

    /// Probe a retracted nozzle with the valve initially closed.
    pub(super) fn check_part_off(&self, controller: &mut ConnectedController) -> Result<()> {
        let Some(part_off) = &self.part_off else {
            return Ok(());
        };
        let probe = (|| {
            if let Some([_, on]) = &self.pump {
                controller.execute_boolean(on)?;
            }
            controller.execute_boolean(&self.valve[1])?;
            thread::sleep(part_off.probe);
            if part_off.decay.is_zero() {
                self.read(controller).map(Some)
            } else {
                Ok(None)
            }
        })();
        // Even when the open-state reading fails, try the configured closure once.
        // An invalidated controller session will refuse dispatch and the caller must
        // treat the machine as being in an unknown state.
        let close = (|| {
            controller.execute_boolean(&self.valve[0])?;
            if let Some([off, _]) = &self.pump {
                controller.execute_boolean(off)?;
            }
            Ok::<_, anyhow::Error>(())
        })();
        if let Err(close) = close {
            if let Err(probe) = probe {
                return Err(close).context(format!(
                    "PartOff probe failed ({probe:#}); vacuum state is unknown"
                ));
            }
            return Err(close).context("closing PartOff probe; vacuum state is unknown");
        }
        let reading = match probe.context("reading PartOff vacuum")? {
            Some(reading) => reading,
            None => {
                thread::sleep(part_off.decay);
                self.read(controller)
                    .context("reading PartOff vacuum after decay")?
            }
        };
        part_off.range.confirm(reading, &self.nozzle_id, "PartOff")
    }

    fn read(&self, controller: &mut ConnectedController) -> Result<f64> {
        let reading = controller.read_actuator(&self.sensor)?;
        let value: f64 = reading
            .value
            .trim()
            .parse()
            .context("invalid vacuum sensor reading")?;
        ensure!(value.is_finite(), "non-finite vacuum sensor reading");
        Ok(value)
    }
}

struct VacuumRange {
    low: f64,
    high: f64,
}

impl VacuumRange {
    fn load(
        tip: Element<'_, '_>,
        low_field: &str,
        high_field: &str,
        low: f64,
        high: f64,
    ) -> Result<Self> {
        for field in [low_field, high_field] {
            ensure_no_duplicate_children(tip, field)?;
            ensure!(
                tip.children().any(|child| child.has_tag_name(field)),
                "tip requires {field}"
            );
        }
        ensure!(low.is_finite(), "non-finite {low_field}");
        ensure!(high.is_finite(), "non-finite {high_field}");
        let range = Self { low, high };
        ensure!(range.low <= range.high, "{low_field} exceeds {high_field}");
        Ok(range)
    }

    fn contains(&self, reading: f64) -> bool {
        (self.low..=self.high).contains(&reading)
    }

    fn confirm(&self, reading: f64, nozzle: &str, stage: &str) -> Result<()> {
        ensure!(
            self.contains(reading),
            "nozzle {nozzle}: {stage} vacuum {reading} outside calibrated range {}..={}",
            self.low,
            self.high
        );
        Ok(())
    }
}

fn ensure_no_duplicate_children(node: Element<'_, '_>, field: &str) -> Result<()> {
    ensure!(
        node.children()
            .filter(|child| child.has_tag_name(field))
            .count()
            <= 1,
        "duplicate {field}"
    );
    Ok(())
}

fn tip_duration(milliseconds: i32, field: &str) -> Result<Duration> {
    let milliseconds = u64::try_from(milliseconds).with_context(|| format!("negative {field}"))?;
    Ok(Duration::from_millis(milliseconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
<openpnp-machine>
  <machine>
    <heads>
      <head id="H1">
        <nozzles>
          <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N1" current-nozzle-tip-id="T1">
            <vacuum-actuator-name>Valve</vacuum-actuator-name>
            <vacuum-sense-actuator-name>Sensor</vacuum-sense-actuator-name>
          </nozzle>
        </nozzles>
        <actuators>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1" name="Valve" driver-id="D1" value-type="Boolean"/>
          <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A2" name="Sensor" driver-id="D1"/>
        </actuators>
      </head>
    </heads>
    <nozzle-tips>
      <tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T1" part-off-probing-milliseconds="30" part-off-dwell-milliseconds="20">
        <method-part-on>Absolute</method-part-on>
        <method-part-off>Absolute</method-part-off>
        <vacuum-level-part-on-low>45</vacuum-level-part-on-low>
        <vacuum-level-part-on-high>60</vacuum-level-part-on-high>
        <vacuum-level-part-off-low>5</vacuum-level-part-off-low>
        <vacuum-level-part-off-high>30</vacuum-level-part-off-high>
      </tip>
    </nozzle-tips>
    <drivers>
      <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D1">
        <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A1"><text>M42 P0 {True:S255}{False:S0}</text></command>
        <command type="ACTUATOR_READ_COMMAND" head-mountable-id="A2"><text>M105 P0</text></command>
        <command type="ACTUATOR_READ_REGEX" head-mountable-id="A2"><text>vacuum: (?&lt;Value&gt;[\d.]+)</text></command>
      </driver>
    </drivers>
  </machine>
</openpnp-machine>"#;

    fn load(fixture: &str, driver_id: &str) -> Result<LiveVacuum> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("machine.xml");
        std::fs::write(&path, fixture)?;
        LiveVacuum::load_all(&path, &["N1".into()], driver_id)
            .map(|mut nozzles| nozzles.remove("N1").unwrap())
    }

    #[test]
    fn absolute_confirmation_resolves_the_valve_and_uses_inclusive_disjoint_ranges() {
        let vacuum = load(FIXTURE, "D1").unwrap();
        assert_eq!(vacuum.valve[0].commands, ["M42 P0 S0"]);
        assert_eq!(vacuum.valve[1].commands, ["M42 P0 S255"]);
        let part_off = vacuum.part_off.unwrap();
        assert_eq!(part_off.probe, Duration::from_millis(30));
        assert_eq!(part_off.decay, Duration::from_millis(20));
        assert!(vacuum.part_on.confirm(45.0, "N1", "PartOn").is_ok());
        assert!(vacuum.part_on.confirm(60.0, "N1", "PartOn").is_ok());
        assert!(part_off.range.confirm(30.0, "N1", "PartOff").is_ok());
        assert!(part_off.range.confirm(45.0, "N1", "PartOff").is_err());
        assert!(part_off.range.confirm(f64::NAN, "N1", "PartOff").is_err());
    }

    #[test]
    fn preflight_rejects_unproven_or_unsupported_vacuum_settings() {
        for (old, new, expected) in [
            (
                "<method-part-off>Absolute",
                "<method-part-off>Difference",
                "method-part-off=Absolute",
            ),
            (
                "<vacuum-level-part-off-high>30",
                "<vacuum-level-part-off-high>45",
                "overlapping",
            ),
            (
                "<vacuum-level-part-off-high>30",
                "<vacuum-level-part-off-high>NaN",
                "non-finite",
            ),
            (
                "part-off-dwell-milliseconds=\"20\"",
                "part-off-dwell-milliseconds=\"-1\"",
                "negative part-off-dwell",
            ),
            (
                "<method-part-on>Absolute",
                "<part-on-check-before-place>invalid</part-on-check-before-place><method-part-on>Absolute",
                "invalid boolean",
            ),
        ] {
            let fixture = FIXTURE.replace(old, new);
            let error = load(&fixture, "D1").err().unwrap();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
        assert!(load(FIXTURE, "unrelated").is_err());
    }

    #[test]
    fn two_nozzles_require_independent_vacuum_inputs_and_outputs() {
        let fixture = FIXTURE
            .replace("</nozzles>", r#"
              <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N2" current-nozzle-tip-id="T1">
                <vacuum-actuator-name>Valve2</vacuum-actuator-name>
                <vacuum-sense-actuator-name>Sensor2</vacuum-sense-actuator-name>
              </nozzle>
            </nozzles>"#)
            .replace("</actuators>", r#"
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A3" name="Valve2" driver-id="D1" value-type="Boolean"/>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A4" name="Sensor2" driver-id="D1"/>
              <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A5" name="Pump" driver-id="D1" value-type="Boolean"/>
            </actuators>
            <pump-actuator-name>Pump</pump-actuator-name>"#)
            .replace("</driver>", r#"
              <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A3"><text>M42 P1 {True:S255}{False:S0}</text></command>
              <command type="ACTUATOR_READ_COMMAND" head-mountable-id="A4"><text>M105 P1</text></command>
              <command type="ACTUATOR_READ_REGEX" head-mountable-id="A4"><text>vacuum2: (?&lt;Value&gt;[\d.]+)</text></command>
              <command type="ACTUATE_BOOLEAN_COMMAND" head-mountable-id="A5"><text>M42 P2 {True:S255}{False:S0}</text></command>
            </driver>"#);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        let nozzle_ids = ["N1".into(), "N2".into()];
        std::fs::write(&path, &fixture).unwrap();
        let nozzles = LiveVacuum::load_all(&path, &nozzle_ids, "D1").unwrap();
        assert_eq!(nozzles["N1"].valve[0].commands, ["M42 P0 S0"]);
        assert_eq!(nozzles["N2"].valve[0].commands, ["M42 P1 S0"]);
        for nozzle in nozzles.values() {
            assert_eq!(nozzle.pump.as_ref().unwrap()[0].commands, ["M42 P2 S0"]);
        }
        for (old, new, expected) in [
            ("M105 P1", "m105 p0.0", "same vacuum sensor input"),
            ("M42 P1", "m42 p0.0", "same vacuum valve output"),
            (
                "M42 P2",
                "M42 P1",
                "shares a vacuum valve output with the pump",
            ),
        ] {
            std::fs::write(&path, fixture.replace(old, new)).unwrap();
            let error = LiveVacuum::load_all(&path, &nozzle_ids, "D1")
                .err()
                .unwrap();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
    }

    #[test]
    fn part_off_reads_at_the_configured_phase_and_closes_on_bad_vacuum() {
        use crate::controller::ControllerQuery;
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };

        for decay in [0, 20] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let firmware = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut stream = BufReader::new(stream);
                let mut commands = vec!["G21", "G90", "M400", "M114", "M42 P0 S255"];
                if decay == 0 {
                    commands.extend(["M400", "M105 P0", "M42 P0 S0"]);
                } else {
                    commands.extend(["M42 P0 S0", "M400", "M105 P0"]);
                }
                for expected in commands {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    assert_eq!(line.trim(), expected);
                    let reply: &[u8] = match expected {
                        "M114" => b"ok\nX:0\n",
                        "M105 P0" => b"ok\nvacuum: 45\n",
                        _ => b"ok\n",
                    };
                    stream.get_mut().write_all(reply).unwrap();
                }
            });
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("machine.xml");
            let fixture = FIXTURE
                .replace(
                    "part-off-dwell-milliseconds=\"20\"",
                    &format!("part-off-dwell-milliseconds=\"{decay}\""),
                )
                .replace(
                    "<drivers>",
                    "<axes><axis id=\"x\" type=\"X\" driver-id=\"D1\" letter=\"X\"/></axes><drivers>",
                )
                .replace(
                    "GcodeDriver\" id=\"D1\">",
                    &format!(
                        r#"GcodeDriver" id="D1" communications="tcp">
                        <tcp ip-address="127.0.0.1" port="{port}"/>
                        <command type="CONNECT_COMMAND"><text>G21</text><text>G90</text></command>
                        <command type="MOVE_TO_COMPLETE_COMMAND"><text>M400</text></command>
                        <command type="GET_POSITION_COMMAND"><text>M114</text></command>
                        <command type="COMMAND_CONFIRM_REGEX"><text>ok</text></command>
                        <command type="POSITION_REPORT_REGEX"><text>X:(?&lt;X&gt;\d+)</text></command>"#
                    ),
                );
            std::fs::write(&path, fixture).unwrap();
            let vacuum = LiveVacuum::load_all(&path, &["N1".into()], "D1")
                .unwrap()
                .remove("N1")
                .unwrap();
            let mut connection = ControllerQuery::load(&path, "D1")
                .unwrap()
                .connect(None)
                .unwrap();
            connection.begin_live().unwrap();
            let error = vacuum.check_part_off(&mut connection).unwrap_err();
            assert!(
                format!("{error:#}").contains("PartOff vacuum 45"),
                "{error:#}"
            );
            firmware.join().unwrap();
        }
    }
}
