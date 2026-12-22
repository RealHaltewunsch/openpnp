//! Offline motion verification for the pick and place points in a simulated job.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::{
    gcode::{DriverMove, GcodeConfiguration},
    geometry::Pose,
    machine::MachineConfiguration,
    motion::{AxisCoordinate, Kinematics},
    simulation::{Operation, Simulation},
};

#[derive(Debug, Serialize)]
pub struct RoutePreview {
    pub operation_index: usize,
    pub nozzle_id: String,
    pub approach: RoutePoint,
    pub contact: RoutePoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vacuum: Option<BooleanActuation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pump: Option<BooleanActuation>,
    pub retract: RoutePoint,
    #[serde(skip)]
    pub(crate) rotation_offset_deg: f64,
}

/// A mock-only actuator transition followed by an optional dwell.
#[derive(Clone, Debug, Serialize)]
pub struct BooleanActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub on: bool,
    pub commands: Vec<String>,
    pub dwell_ms: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum FeederActuation {
    Boolean(BooleanActuation),
    Numeric(NumericActuation),
    String(StringActuation),
}

#[derive(Clone, Debug, Serialize)]
pub struct NumericActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub value: f64,
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StringActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub value: String,
    pub commands: Vec<String>,
}

/// Live Photon feeder bus feed. Unlike the pre-rendered output actuations, the
/// Photon state machine exchanges request/response packets while feeding.
#[derive(Clone, Debug, Serialize)]
pub struct PhotonActuation {
    pub driver_id: String,
    pub actuator_id: String,
    pub feeder_id: String,
    pub hardware_id: String,
    pub part_pitch: i32,
    pub move_while_feeding: bool,
}

#[derive(Debug, Serialize)]
pub struct RoutePoint {
    /// Nozzle pose in the rotation frame active at this point in the route.
    pub nozzle_pose: Pose,
    pub axes: Vec<AxisCoordinate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub driver_commands: Vec<DriverMove>,
}

/// Preview each pick or place between its traverse and contact positions.
/// The logical simulation identifies feeder and tool-change operations separately.
pub fn preview_routes(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
) -> Result<Vec<RoutePreview>> {
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, false, None)
}

/// Preview routes with the known raw-axis coordinates at the start of the
/// first route. Contact and retract moves always use the preceding waypoint
/// as their previous position; the first approach uses `start` when supplied.
pub fn preview_routes_with_start(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<RoutePreview>> {
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, false, start)
}

pub(crate) fn preview_routes_with_mode(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    live: bool,
) -> Result<Vec<RoutePreview>> {
    preview_routes_with_mode_and_start(simulation, machine, kinematics, gcode, live, None)
}

fn preview_routes_with_mode_and_start(
    simulation: &Simulation<'_>,
    machine: &MachineConfiguration,
    kinematics: &Kinematics,
    gcode: Option<(&GcodeConfiguration, f64)>,
    live: bool,
    start: Option<&HashMap<String, f64>>,
) -> Result<Vec<RoutePreview>> {
    let offsets = pair_rotation_offsets(simulation, kinematics)?;
    let mut first_route = true;
    let mut raw_rotations = HashMap::new();
    let mut minimal_offsets = HashMap::new();
    let routes = simulation
        .operations
        .iter()
        .enumerate()
        .filter_map(|(index, operation)| match operation {
            Operation::Pick {
                nozzle_id,
                feeder_id,
                part_id,
                nominal_pose,
            } => Some((
                index,
                *nozzle_id,
                *part_id,
                false,
                nominal_pose
                    .with_context(|| format!("feeder {feeder_id} has no modeled pick position")),
            )),
            Operation::Place {
                nozzle_id,
                part_id,
                nominal_pose,
                ..
            } => Some((index, *nozzle_id, *part_id, true, Ok(*nominal_pose))),
            _ => None,
        })
        .map(|(index, nozzle, part, placing, target)| {
            let preview = || -> Result<RoutePreview> {
                let height = machine
                    .parts
                    .get(part)
                    .and_then(|part| part.height_mm)
                    .with_context(|| format!("part {part:?} has no calibrated height"))?;
                let mut contact = target?;
                if placing {
                    contact.z_mm += height;
                }
                let approach_z =
                    kinematics.traverse_z(nozzle, if placing { height } else { 0.0 })?;
                let retract_z =
                    kinematics.traverse_z(nozzle, if placing { 0.0 } else { height })?;
                let rotation_offset_deg = if live && kinematics.uses_minimal_rotation(nozzle) {
                    // Preflight XY/Z and output bindings independently of the C
                    // that the live controller will report before each pick.
                    contact.rotation_deg - kinematics.minimal_placeholder_rotation(nozzle)?
                } else if kinematics.uses_minimal_rotation(nozzle) {
                    if placing {
                        let (picked_part, offset) =
                            minimal_offsets.remove(nozzle).with_context(|| {
                                format!("MinimalRotation nozzle {nozzle} placed without a pick")
                            })?;
                        ensure!(
                            part == picked_part,
                            "MinimalRotation nozzle {nozzle} part mismatch"
                        );
                        offset
                    } else {
                        // Modeled automatic feeders with move-before-feed use this
                        // same pick pose. Their approach installs the chosen C;
                        // the subsequent Java pick preparation yields the same offset.
                        let offset = kinematics.minimal_pick_offset(
                            nozzle,
                            contact.rotation_deg,
                            &raw_rotations,
                        )?;
                        ensure!(
                            minimal_offsets.insert(nozzle, (part, offset)).is_none(),
                            "MinimalRotation nozzle {nozzle} picked again before placing"
                        );
                        offset
                    }
                } else {
                    offsets.get(&index).copied().unwrap_or_default()
                };
                let mut retract = Pose {
                    z_mm: retract_z,
                    ..contact
                };
                let mut retract_offset = rotation_offset_deg;
                if placing {
                    // Release clears the offset. The Safe Z move starts at the
                    // current physical angle in the newly unloaded frame.
                    retract.rotation_deg -= rotation_offset_deg;
                    retract_offset = 0.0;
                }
                let point = |nozzle_pose: Pose,
                             offset,
                             previous: Option<&HashMap<String, f64>>|
                 -> Result<_> {
                    let physical_pose = Pose {
                        rotation_deg: nozzle_pose.rotation_deg - offset,
                        ..nozzle_pose
                    };
                    let axes = kinematics.raw_from_nozzle(nozzle, physical_pose)?;
                    let driver_commands = gcode
                        .map(|(config, rate)| match previous {
                            Some(previous) => config
                                .preview_absolute_move_with_previous(nozzle, &axes, rate, previous),
                            None => config.preview_absolute_move(nozzle, &axes, rate),
                        })
                        .transpose()?
                        .unwrap_or_default();
                    Ok(RoutePoint {
                        nozzle_pose,
                        axes,
                        driver_commands,
                    })
                };
                let approach_previous = if first_route { start } else { None };
                first_route = false;
                let approach = point(
                    Pose {
                        z_mm: approach_z,
                        ..contact
                    },
                    rotation_offset_deg,
                    approach_previous,
                )?;
                let contact_previous = previous_coordinates(&approach.axes);
                let contact = point(contact, rotation_offset_deg, Some(&contact_previous))?;
                let retract_previous = previous_coordinates(&contact.axes);
                let retract = point(retract, retract_offset, Some(&retract_previous))?;
                let route = RoutePreview {
                    operation_index: index,
                    nozzle_id: nozzle.to_owned(),
                    approach,
                    contact,
                    vacuum: None,
                    pump: None,
                    retract,
                    rotation_offset_deg,
                };
                for axis in &route.retract.axes {
                    if matches!(axis.axis_type, crate::motion::AxisType::Rotation) {
                        raw_rotations.insert(axis.id.clone(), axis.coordinate);
                    }
                }
                Ok(route)
            };
            preview().with_context(|| {
                format!(
                    "motion preview for {} operation {index} on nozzle {nozzle}",
                    if placing { "place" } else { "pick" }
                )
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(nozzle) = minimal_offsets.keys().next() {
        anyhow::bail!("MinimalRotation nozzle {nozzle} picked without a matching place");
    }
    Ok(routes)
}

fn previous_coordinates(axes: &[AxisCoordinate]) -> HashMap<String, f64> {
    axes.iter()
        .map(|axis| (axis.id.clone(), axis.coordinate))
        .collect()
}

fn pair_rotation_offsets(
    simulation: &Simulation<'_>,
    kinematics: &Kinematics,
) -> Result<HashMap<usize, f64>> {
    let mut pending = HashMap::new();
    let mut offsets = HashMap::new();
    for (index, operation) in simulation.operations.iter().enumerate() {
        match operation {
            Operation::Pick {
                nozzle_id,
                part_id,
                nominal_pose,
                feeder_id,
            } if kinematics.uses_rotation_offset(nozzle_id)? => {
                ensure!(
                    pending
                        .insert(
                            *nozzle_id,
                            (
                                index,
                                *part_id,
                                nominal_pose.with_context(|| format!(
                                    "feeder {feeder_id} has no modeled pick position"
                                ))?
                            )
                        )
                        .is_none(),
                    "rotation-offset nozzle {nozzle_id} picked again before placing"
                );
            }
            Operation::Place {
                nozzle_id,
                part_id,
                nominal_pose,
                ..
            } if kinematics.uses_rotation_offset(nozzle_id)? => {
                let (pick, picked_part, pick_pose) =
                    pending.remove(nozzle_id).with_context(|| {
                        format!("rotation-offset nozzle {nozzle_id} placed without a pick")
                    })?;
                ensure!(
                    picked_part == *part_id,
                    "rotation-offset part mismatch on {nozzle_id}: picked {picked_part}, placing {part_id}"
                );
                // The simulated placement already incorporates board alignment.
                let [pick_offset, place_offset] = kinematics.pair_rotation_offsets(
                    nozzle_id,
                    pick_pose.rotation_deg,
                    nominal_pose.rotation_deg,
                )?;
                offsets.insert(pick, pick_offset);
                offsets.insert(index, place_offset);
            }
            _ => {}
        }
    }
    if let Some(nozzle_id) = pending.keys().next() {
        anyhow::bail!("rotation-offset nozzle {nozzle_id} picked without a matching place");
    }
    Ok(offsets)
}

/// Saved job processor state used by signalers (`AbstractJobProcessor.State`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobProcessorState {
    Stopped,
    Running,
    Error,
    Finished,
}

impl JobProcessorState {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "STOPPED" | "Stopped" | "stopped" => Ok(Self::Stopped),
            "RUNNING" | "Running" | "running" => Ok(Self::Running),
            "ERROR" | "Error" | "error" => Ok(Self::Error),
            "FINISHED" | "Finished" | "finished" => Ok(Self::Finished),
            other => anyhow::bail!("invalid job-state {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "STOPPED",
            Self::Running => "RUNNING",
            Self::Error => "ERROR",
            Self::Finished => "FINISHED",
        }
    }
}

/// Decoded signaler behavior from the saved machine XML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignalerKind {
    Actuator {
        actuator_id: Option<String>,
        job_state: Option<JobProcessorState>,
    },
    Sound {
        enable_error_sound: bool,
        enable_finished_sound: bool,
    },
    Unknown {
        class_name: String,
    },
}

/// One saved `<signalers>` entry (`ActuatorSignaler`, `SoundSignaler` or an
/// unknown plugin signaler kept readable).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalerConfig {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub kind: SignalerKind,
}

/// Parse the `<signalers>` entries of a saved machine XML document.
pub fn parse_signalers_xml(source: &str) -> Result<Vec<SignalerConfig>> {
    crate::model::ReferenceActuator::parse_signalers_xml(source)
}

/// Load and parse the `<signalers>` entries of a machine XML file.
pub fn load_signalers(machine_xml: &std::path::Path) -> Result<Vec<SignalerConfig>> {
    let source = std::fs::read_to_string(machine_xml)
        .with_context(|| format!("reading {}", machine_xml.display()))?;
    parse_signalers_xml(&source)
}

/// Runtime helpers for actuators that do not need a G-code driver, actuator
/// profiles, axis interlocks and job-state signalers.
pub mod actuator_runtime {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use anyhow::{Context, Result, bail, ensure};
    use regex::Regex;
    use ureq::Agent;

    use super::{JobProcessorState, SignalerConfig, SignalerKind};
    use crate::model::{
        ActuatorInterlockMonitor, ActuatorProfile, ActuatorProfileValue, ActuatorProfiles,
        ActuatorValueType, ReferenceActuator,
    };

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum HttpValue<'a> {
        Text(&'a str),
        Number(f64),
    }

    /// Java-compatible `Double.toString` spelling for values printed by an
    /// `HttpActuator` or a thermistor sensor.
    pub fn java_double_string(value: f64) -> String {
        if value.is_nan() {
            return "NaN".to_owned();
        }
        if value.is_infinite() {
            return if value.is_sign_positive() {
                "Infinity".to_owned()
            } else {
                "-Infinity".to_owned()
            };
        }
        let text = value.to_string();
        if text.contains(['.', 'e', 'E']) {
            text
        } else {
            format!("{text}.0")
        }
    }

    /// Substitute one `{Name}`/`{Name:format}` placeholder like Java's
    /// `TextUtils.substituteVar`. Other variables stay untouched and nested
    /// `<( (`/`))>` escapes are restored like Java.
    pub fn substitute_http_var(template: &str, name: &str, value: HttpValue<'_>) -> String {
        let pattern = Regex::new(r"\{(\w+)(?::(.+?))?\}").unwrap();
        let mut output = String::new();
        let mut last = 0;
        for captures in pattern.captures_iter(template) {
            let matched = captures.get(0).unwrap();
            output.push_str(&template[last..matched.start()]);
            if captures[1].eq_ignore_ascii_case(name) {
                let format = captures.get(2).map(|m| m.as_str()).unwrap_or("%s");
                output.push_str(
                    &format_http_value(format, value)
                        .replace("<((", "{")
                        .replace("))>", "}"),
                );
            } else {
                output.push_str(matched.as_str());
            }
            last = matched.end();
        }
        output.push_str(&template[last..]);
        output
    }

    fn format_http_value(format: &str, value: HttpValue<'_>) -> String {
        let pattern = Regex::new(r"%([0 ]?)(\d*)(?:\.(\d+))?([sdf])").unwrap();
        let Some(captures) = pattern.captures(format) else {
            return match value {
                HttpValue::Text(text) => text.to_owned(),
                HttpValue::Number(number) => java_double_string(number),
            };
        };
        let zero_pad = captures.get(1).is_some_and(|m| m.as_str() == "0");
        let width: usize = captures
            .get(2)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        let precision: Option<usize> = captures.get(3).and_then(|m| m.as_str().parse().ok());
        let conversion = captures.get(4).unwrap().as_str();
        let formatted = match (value, conversion) {
            (HttpValue::Text(text), _) => text.to_owned(),
            (HttpValue::Number(number), "s") => java_double_string(number),
            (HttpValue::Number(number), "f") => {
                format!("{:.*}", precision.unwrap_or(6), number)
            }
            (HttpValue::Number(number), "d") => format!("{}", number.trunc() as i64),
            (HttpValue::Number(number), _) => java_double_string(number),
        };
        let padded = if formatted.len() < width {
            let pad_char = if zero_pad { '0' } else { ' ' };
            let padding = pad_char.to_string().repeat(width - formatted.len());
            if zero_pad && formatted.starts_with('-') {
                format!("-{padding}{}", &formatted[1..])
            } else {
                format!("{padding}{formatted}")
            }
        } else {
            formatted
        };
        let matched = captures.get(0).unwrap();
        format!(
            "{}{}{}",
            &format[..matched.start()],
            padded,
            &format[matched.end()..]
        )
    }

    /// Client for `HttpActuator` with Java's last-URL deduplication.
    #[derive(Debug)]
    pub struct HttpActuatorClient {
        agent: Agent,
        last_actuation_url: Option<String>,
    }

    impl Default for HttpActuatorClient {
        fn default() -> Self {
            Self::new()
        }
    }

    impl HttpActuatorClient {
        pub fn new() -> Self {
            let agent: Agent = Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(30)))
                .http_status_as_error(false)
                .build()
                .into();
            Self {
                agent,
                last_actuation_url: None,
            }
        }

        pub fn last_actuation_url(&self) -> Option<&str> {
            self.last_actuation_url.as_deref()
        }

        fn get(&self, url: &str) -> Result<String> {
            ensure!(!url.trim().is_empty(), "HTTP actuator URL is empty");
            let mut response = self
                .agent
                .get(url)
                .header("User-Agent", "Mozilla/5.0")
                .call()
                .with_context(|| format!("requesting HTTP actuator URL {url}"))?;
            let status = response.status();
            let body = response
                .body_mut()
                .with_config()
                .limit(4 * 1024 * 1024)
                .read_to_string()
                .with_context(|| format!("reading HTTP actuator response from {url}"))?;
            ensure!(
                status.is_success(),
                "HTTP actuator {url} returned HTTP {status}"
            );
            Ok(body)
        }

        fn actuate_url(&mut self, url: &str) -> Result<()> {
            let url = url.trim();
            ensure!(!url.is_empty(), "HTTP actuator URL is empty");
            if self.last_actuation_url.as_deref() == Some(url) {
                return Ok(());
            }
            self.get(url)?;
            self.last_actuation_url = Some(url.to_owned());
            Ok(())
        }

        fn require_http(actuator: &ReferenceActuator) -> Result<()> {
            ensure!(
                actuator.is_http_actuator(),
                "actuator {:?} is not an HttpActuator",
                actuator.id
            );
            Ok(())
        }

        pub fn actuate_boolean(&mut self, actuator: &ReferenceActuator, on: bool) -> Result<()> {
            Self::require_http(actuator)?;
            let url = if on {
                actuator.http_on_url.trim()
            } else {
                actuator.http_off_url.trim()
            };
            if url.is_empty() {
                let value = if on { "1" } else { "0" };
                self.actuate_string(actuator, value)
            } else {
                self.actuate_url(url)
            }
        }

        pub fn actuate_double(&mut self, actuator: &ReferenceActuator, value: f64) -> Result<()> {
            Self::require_http(actuator)?;
            ensure!(
                value.is_finite(),
                "HTTP actuator double value must be finite"
            );
            let url =
                substitute_http_var(&actuator.http_param_url, "val", HttpValue::Number(value));
            self.actuate_url(&url)
        }

        pub fn actuate_string(&mut self, actuator: &ReferenceActuator, value: &str) -> Result<()> {
            Self::require_http(actuator)?;
            let url = substitute_http_var(&actuator.http_param_url, "val", HttpValue::Text(value));
            self.actuate_url(&url)
        }

        pub fn read(&mut self, actuator: &ReferenceActuator) -> Result<String> {
            Self::require_http(actuator)?;
            let url = actuator.http_read_url.trim();
            ensure!(
                !url.is_empty(),
                "HttpActuator {:?} requires read-url",
                actuator.id
            );
            let body = self.get(url)?;
            if actuator.http_regex.is_empty() {
                return Ok(body.lines().collect::<Vec<_>>().concat());
            }
            let pattern = Regex::new(&actuator.http_regex)
                .with_context(|| format!("invalid HttpActuator regex {:?}", actuator.http_regex))?;
            let mut result = String::new();
            for line in body.lines() {
                if let Some(captures) = pattern.captures(line) {
                    let full = captures.get(0).unwrap();
                    if full.start() == 0 && full.end() == line.len() {
                        let value = captures.name("Value").with_context(|| {
                            format!(
                                "HttpActuator regex {:?} has no named group Value",
                                actuator.http_regex
                            )
                        })?;
                        result.push_str(value.as_str());
                    }
                }
            }
            Ok(result)
        }
    }

    /// Port of `ThermistorToLinearSensorActuator` adjustment math.
    pub fn thermistor_linearize(actuator: &ReferenceActuator, temperature_c: f64) -> f64 {
        let t_k = temperature_c + 273.15;
        let a = actuator.thermistor_a;
        let b = actuator.thermistor_b;
        let c = actuator.thermistor_c;
        let x = 1.0 / (2.0 * c) * (a - 1.0 / t_k);
        let y = ((b / (3.0 * c)).powi(3) + x * x).sqrt();
        let resistance = ((y - x).powf(1.0 / 3.0) - (y + x).powf(1.0 / 3.0)).exp();
        let adc =
            (actuator.thermistor_adc_max * resistance) / (resistance + actuator.thermistor_r2);
        let voltage = (adc / actuator.thermistor_adc_max) * actuator.thermistor_v_ref;
        voltage * actuator.thermistor_scale + actuator.thermistor_offset
    }

    /// Convert a raw thermistor reading into the Java `Double.toString` value.
    pub fn read_thermistor(
        actuator: &ReferenceActuator,
        read_raw: impl FnOnce() -> Result<String>,
    ) -> Result<String> {
        ensure!(
            actuator.is_thermistor_actuator(),
            "actuator {:?} is not a ThermistorToLinearSensorActuator",
            actuator.id
        );
        let raw = read_raw()?;
        let temperature: f64 = raw.trim().parse().with_context(|| {
            format!(
                "ThermistorToLinearSensorActuator {:?} reading is not a number: {raw}",
                actuator.id
            )
        })?;
        ensure!(
            temperature.is_finite(),
            "ThermistorToLinearSensorActuator {:?} reading is not finite",
            actuator.id
        );
        Ok(java_double_string(thermistor_linearize(
            actuator,
            temperature,
        )))
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum ProfileValue {
        Boolean(bool),
        Double(f64),
        String(String),
        Profile(String),
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct ProfileActuation {
        pub actuator_id: String,
        pub value: ProfileValue,
    }

    /// Find a named profile or the default ON/OFF profile.
    pub fn select_actuator_profile<'a>(
        profiles: &'a ActuatorProfiles,
        profile_name: Option<&str>,
        on: Option<bool>,
    ) -> Result<&'a ActuatorProfile> {
        if let Some(name) = profile_name {
            return profiles
                .profile(name)
                .with_context(|| format!("Actuator profile {name} not found."));
        }
        if let Some(on) = on {
            return if on {
                profiles.default_on_profile()
            } else {
                profiles.default_off_profile()
            }
            .with_context(|| {
                format!(
                    "Actuator {} profile not found.",
                    if on { "default-on" } else { "default-off" }
                )
            });
        }
        bail!("profile name or ON/OFF state is required")
    }

    fn profile_value_class(value: &ActuatorProfileValue) -> &str {
        value
            .class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next())
            .unwrap_or("")
    }

    /// Convert one profile value to the target actuator's saved value type.
    pub fn typed_profile_value(
        target: &ReferenceActuator,
        value: &ActuatorProfileValue,
    ) -> ProfileValue {
        let raw = value.value.as_str();
        let class = profile_value_class(value);
        let numeric = |fallback: f64| raw.parse::<f64>().ok().unwrap_or(fallback);
        match target.value_type {
            ActuatorValueType::Boolean => {
                let on = match class {
                    "Boolean" => raw.eq_ignore_ascii_case("true"),
                    "Double" | "Float" | "Integer" | "Long" => numeric(0.0) != 0.0,
                    _ => {
                        if raw.is_empty() || raw == "false" {
                            false
                        } else {
                            raw.parse::<f64>()
                                .map(|number| number != 0.0)
                                .unwrap_or(false)
                        }
                    }
                };
                ProfileValue::Boolean(on)
            }
            ActuatorValueType::Double => {
                let number = match class {
                    "Boolean" => {
                        if raw.eq_ignore_ascii_case("true") {
                            target.default_on_double
                        } else {
                            target.default_off_double
                        }
                    }
                    "Double" | "Float" | "Integer" | "Long" => numeric(target.default_off_double),
                    _ => {
                        if raw == "true" {
                            target.default_on_double
                        } else {
                            numeric(target.default_off_double)
                        }
                    }
                };
                ProfileValue::Double(number)
            }
            ActuatorValueType::String | ActuatorValueType::Profile => {
                let text = if class == "Boolean" {
                    if raw.eq_ignore_ascii_case("true") {
                        target.default_on_string.clone()
                    } else {
                        target.default_off_string.clone()
                    }
                } else {
                    raw.to_owned()
                };
                if target.value_type == ActuatorValueType::Profile {
                    ProfileValue::Profile(text)
                } else {
                    ProfileValue::String(text)
                }
            }
        }
    }

    /// Resolve a profile into the actuations for its linked actuators.
    pub fn resolve_actuator_profile(
        profiles: &ActuatorProfiles,
        profile_name: Option<&str>,
        on: Option<bool>,
        linked: &[&ReferenceActuator],
    ) -> Result<(String, Vec<ProfileActuation>)> {
        let profile = select_actuator_profile(profiles, profile_name, on)?;
        let mut actions = Vec::new();
        for number in 1..=6 {
            let Some(id) = profiles.actuator_id(number) else {
                continue;
            };
            let Some(value) = profile.value(number) else {
                continue;
            };
            let Some(target) = linked.iter().find(|actuator| actuator.id == id) else {
                continue;
            };
            actions.push(ProfileActuation {
                actuator_id: target.id.clone(),
                value: typed_profile_value(target, value),
            });
        }
        Ok((profile.name.clone(), actions))
    }

    /// Evaluate one `ActuatorInterlockMonitor` transition.
    ///
    /// `before_move` is true before and false after an axis move. Returns the
    /// requested interlock actuator state, or `None` when the interlock does
    /// not apply. Confirmation interlocks read the actuator and fail on a
    /// violated range or pattern.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_interlock(
        monitor: &ActuatorInterlockMonitor,
        actuator_name: &str,
        interlock_axes_moved: bool,
        before_move: bool,
        speed: f64,
        conditional_actuator: Option<bool>,
        conditional_last_state: &mut Option<bool>,
        inside_safe_zone: bool,
        parked: bool,
        read_actuator: &mut dyn FnMut() -> Result<String>,
    ) -> Result<Option<bool>> {
        use crate::model::ActuatorInterlockType::{
            ConfirmInRangeAfterAxesMove, ConfirmInRangeBeforeAxesMove, ConfirmMatchAfterAxesMove,
            ConfirmMatchBeforeAxesMove, None as NoInterlock, SignalAxesInsideSafeZone,
            SignalAxesMoving, SignalAxesOutsideSafeZone, SignalAxesParked, SignalAxesStandingStill,
            SignalAxesUnparked,
        };
        if !interlock_axes_moved {
            return Ok(None);
        }
        if speed < monitor.conditional_speed_min || speed > monitor.conditional_speed_max {
            return Ok(None);
        }
        let has_conditional = monitor
            .conditional_actuator_id
            .as_deref()
            .is_some_and(|id| !id.is_empty());
        if has_conditional {
            match conditional_actuator {
                Some(state) => {
                    let setting = monitor.conditional_actuator_state;
                    if setting.just_changed() && *conditional_last_state == Some(state) {
                        return Ok(None);
                    }
                    *conditional_last_state = Some(state);
                    if setting.may_be_on() != state {
                        return Ok(None);
                    }
                }
                None => {
                    if monitor.conditional_actuator_state.must_be_known() {
                        return Ok(None);
                    }
                }
            }
        }
        let Some(kind) = monitor.interlock_type else {
            return Ok(None);
        };
        match kind {
            NoInterlock => Ok(None),
            SignalAxesMoving => Ok(Some(before_move)),
            SignalAxesStandingStill => Ok(Some(!before_move)),
            SignalAxesInsideSafeZone | SignalAxesOutsideSafeZone => {
                if before_move ^ !inside_safe_zone {
                    let outside = matches!(kind, SignalAxesOutsideSafeZone);
                    Ok(Some(inside_safe_zone ^ outside))
                } else {
                    Ok(None)
                }
            }
            SignalAxesParked | SignalAxesUnparked => {
                if before_move ^ parked {
                    let unparked = matches!(kind, SignalAxesUnparked);
                    Ok(Some(parked ^ unparked))
                } else {
                    Ok(None)
                }
            }
            ConfirmInRangeBeforeAxesMove | ConfirmInRangeAfterAxesMove => {
                let after = matches!(kind, ConfirmInRangeAfterAxesMove);
                if before_move ^ after {
                    let raw = read_actuator()?;
                    let value: f64 = raw.trim().parse().with_context(|| {
                        format!("{actuator_name} interlock confirmation is not a number: {raw}")
                    })?;
                    ensure!(
                        value.is_finite(),
                        "{actuator_name} interlock confirmation is not finite"
                    );
                    if value < monitor.confirmation_good_min {
                        *conditional_last_state = None;
                        bail!(
                            "{actuator_name} interlock confirmation below good range: {value} < {}",
                            monitor.confirmation_good_min
                        );
                    }
                    if value > monitor.confirmation_good_max {
                        *conditional_last_state = None;
                        bail!(
                            "{actuator_name} interlock confirmation above good range: {value} > {}",
                            monitor.confirmation_good_max
                        );
                    }
                }
                Ok(None)
            }
            ConfirmMatchBeforeAxesMove | ConfirmMatchAfterAxesMove => {
                let after = matches!(kind, ConfirmMatchAfterAxesMove);
                if before_move ^ after {
                    let raw = read_actuator()?;
                    let pattern = monitor.confirmation_pattern.as_deref().unwrap_or("");
                    let matched = if monitor.confirmation_by_regex {
                        let regex = Regex::new(&format!("^(?:{pattern})$")).with_context(|| {
                            format!("invalid interlock confirmation pattern {pattern:?}")
                        })?;
                        regex.is_match(&raw)
                    } else {
                        raw.trim() == pattern.trim()
                    };
                    if !matched {
                        *conditional_last_state = None;
                        bail!(
                            "{actuator_name} interlock confirmation does not match: {raw} vs. {pattern}"
                        );
                    }
                }
                Ok(None)
            }
        }
    }

    /// `ScriptActuator` needs the Java scripting engine, which is not ported.
    pub fn require_script_support(actuator: &ReferenceActuator) -> Result<()> {
        ensure!(
            actuator.is_script_actuator(),
            "actuator {:?} is not a ScriptActuator",
            actuator.id
        );
        bail!(
            "ScriptActuator {:?} ({:?}) requires the Java scripting engine, which is not ported to Rust",
            actuator.id,
            actuator.script_name
        )
    }

    /// Compute actuator signaler changes for one job processor state.
    ///
    /// `known_states` remembers the last signaled boolean per actuator so an
    /// unchanged state is not actuated again, matching `ActuatorSignaler`.
    pub fn signaler_actions(
        signalers: &[SignalerConfig],
        state: JobProcessorState,
        known_states: &mut HashMap<String, bool>,
    ) -> Vec<(String, bool)> {
        let mut actions = Vec::new();
        for signaler in signalers {
            let SignalerKind::Actuator {
                actuator_id: Some(id),
                job_state: Some(target),
            } = &signaler.kind
            else {
                continue;
            };
            let on = state == *target;
            if known_states.get(id) == Some(&on) {
                continue;
            }
            known_states.insert(id.clone(), on);
            actions.push((id.clone(), on));
        }
        actions
    }

    /// Return the sound resources requested by `SoundSignaler` entries.
    pub fn signaler_sounds(
        signalers: &[SignalerConfig],
        state: JobProcessorState,
    ) -> Vec<&'static str> {
        let mut sounds = Vec::new();
        for signaler in signalers {
            let SignalerKind::Sound {
                enable_error_sound,
                enable_finished_sound,
            } = &signaler.kind
            else {
                continue;
            };
            match state {
                JobProcessorState::Error if *enable_error_sound => sounds.push("sounds/error.wav"),
                JobProcessorState::Finished if *enable_finished_sound => {
                    sounds.push("sounds/success.wav")
                }
                _ => {}
            }
        }
        sounds
    }

    /// Resolve a `SoundSignaler` resource, preferring a configuration override.
    pub fn resolve_sound_path(configuration_dir: &Path, relative: &str) -> Option<PathBuf> {
        let override_path = configuration_dir.join(relative);
        if override_path.is_file() {
            return Some(override_path);
        }
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/main/resources")
            .join(relative);
        bundled.is_file().then_some(bundled)
    }

    /// Play a signaler sound asynchronously (best effort, Windows only).
    pub fn play_sound(configuration_dir: &Path, relative: &str) {
        let Some(path) = resolve_sound_path(configuration_dir, relative) else {
            return;
        };
        play_sound_file(&path);
    }

    #[cfg(windows)]
    fn play_sound_file(path: &Path) {
        use std::os::windows::ffi::OsStrExt;

        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        const SND_FILENAME: u32 = 0x0002_0000;
        const SND_ASYNC: u32 = 0x0001;
        const SND_NODEFAULT: u32 = 0x0002;
        unsafe {
            PlaySoundW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    #[cfg(windows)]
    #[link(name = "winmm")]
    unsafe extern "system" {
        #[allow(non_snake_case)]
        fn PlaySoundW(psz_sound: *const u16, module: *mut std::ffi::c_void, flags: u32) -> i32;
    }

    #[cfg(not(windows))]
    fn play_sound_file(_path: &Path) {}
}
