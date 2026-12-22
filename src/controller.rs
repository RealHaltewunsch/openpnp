//! Explicit serial or TCP connections to a configured OpenPnP G-code controller.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    ops::Range,
    path::Path,
    sync::LazyLock,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use roxmltree::Document;
use serde::Serialize;
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::{
    gcode::{CommandSession, DriverMove, GcodeConfiguration, LineEnding, ResponsePatterns},
    model::{
        ActuatorValueType, AxisKind as ModelAxisKind, AxisType as ModelAxisType, DriverCommand,
        DriverCommandType, DriverCommunications, DriverLineEnding, Length, LengthSyntax,
        LengthUnit, ReferenceActuator, ReferenceDriver, ReferenceMachine, SerialDataBits,
        SerialFlowControl, SerialParity, SerialStopBits,
    },
    motion::{AxisCoordinate, AxisType, AxisUnit},
    routes::{
        BooleanActuation, NumericActuation, StringActuation,
        actuator_runtime::{
            HttpActuatorClient, ProfileValue, require_script_support, resolve_actuator_profile,
        },
    },
    xml::{self, Element},
};

pub struct ControllerQuery {
    driver_id: String,
    connection: ConnectionSettings,
    timeout: Duration,
    serial_startup_delay: Duration,
    patterns: ResponsePatterns,
    line_ending: LineEnding,
    position: PositionQuery,
    completion: MotionCompletion,
    live: LiveConfiguration,
    actuators: HashMap<String, ReferenceActuator>,
    gcode: GcodeConfiguration,
}

struct PositionQuery {
    query: Vec<String>,
    parser: Regex,
    axes: Vec<ReportAxis>,
    unit_mm: f64,
}

/// A persistent controller stream. Each request has a bounded exchange budget.
pub struct ConnectedController {
    driver_id: String,
    session: CommandSession<DeadlineTransport>,
    position: PositionQuery,
    completion: MotionCompletion,
    live: LiveConfiguration,
    live_started: bool,
    actuators: HashMap<String, ReferenceActuator>,
    gcode: GcodeConfiguration,
    http: HttpActuatorClient,
    actuator_states: HashMap<String, bool>,
}

struct LiveConfiguration {
    startup: Vec<String>,
    ambiguous_command: Option<&'static str>,
    setup_home: Result<SetupHome>,
}

struct SetupHome {
    completion: Option<Regex>,
    timeout: Duration,
    axes: Vec<HomeAxis>,
}

struct HomeAxis {
    id: String,
    letter: char,
    coordinate: f64,
    tolerance: f64,
    min: Option<f64>,
    max: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActuatorReadSource {
    Gcode,
    Http,
    Thermistor,
}

/// A preflighted parameterless read for a configured actuator.
pub struct ActuatorQuery {
    driver_id: String,
    actuator_id: String,
    commands: Vec<String>,
    pattern: Option<Regex>,
    wait_for_motion: bool,
    source: ActuatorReadSource,
}

impl ActuatorQuery {
    pub fn load(machine_xml: &Path, actuator_id: &str) -> Result<Self> {
        let actuator = xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut candidates = ReferenceMachine::saved_actuators(machine)?
                .into_iter()
                .filter(|actuator| actuator.id == actuator_id);
            let actuator = candidates
                .next()
                .with_context(|| format!("unknown actuator {actuator_id:?}"))?;
            ensure!(
                candidates.next().is_none(),
                "duplicate actuator {actuator_id:?}"
            );
            Ok(actuator)
        })?;
        if actuator.is_script_actuator() {
            bail!(
                "unsupported actuator class for {actuator_id:?}: ScriptActuator requires the Java scripting engine, which is not ported to Rust"
            );
        }
        if actuator.is_http_actuator() {
            ensure!(
                !actuator.http_read_url.trim().is_empty(),
                "HttpActuator {actuator_id:?} requires read-url"
            );
            if !actuator.http_regex.is_empty() {
                Regex::new(&actuator.http_regex).with_context(|| {
                    format!("invalid HttpActuator regex {:?}", actuator.http_regex)
                })?;
            }
            return Ok(Self {
                driver_id: String::new(),
                actuator_id: actuator_id.to_owned(),
                commands: Vec::new(),
                pattern: None,
                wait_for_motion: actuator.coordinated_before_read,
                source: ActuatorReadSource::Http,
            });
        }
        let source = if actuator.is_thermistor_actuator() {
            ActuatorReadSource::Thermistor
        } else if actuator.short_class_name() == Some("ReferenceActuator") {
            ActuatorReadSource::Gcode
        } else {
            bail!("unsupported actuator class for {actuator_id:?}");
        };
        let driver_id = actuator
            .driver_id
            .as_deref()
            .context("<actuator> requires driver-id")?
            .to_owned();
        let wait_for_motion = actuator.coordinated_before_read;
        if wait_for_motion {
            let axes = xml::read(machine_xml, "openpnp-machine", |root| {
                let machine = xml::child(root, "machine").context("missing <machine> element")?;
                ReferenceMachine::saved_axes(machine)
            })?;
            ensure!(
                axes.iter()
                    .filter_map(|axis| axis.driver_id.as_deref())
                    .all(|id| id == driver_id),
                "actuator {actuator_id:?} requires motion coordination across multiple drivers"
            );
        }
        let name = actuator
            .name
            .clone()
            .unwrap_or_else(|| actuator_id.to_owned());
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (commands, pattern) = gcode
            .actuator_read(&driver_id, actuator_id, &name, actuator.index)
            .with_context(|| format!("actuator {actuator_id:?} on driver {driver_id:?}"))?;
        Ok(Self {
            driver_id,
            actuator_id: actuator_id.to_owned(),
            commands,
            pattern: Some(pattern),
            wait_for_motion,
            source,
        })
    }

    pub fn driver_id(&self) -> &str {
        &self.driver_id
    }

    /// Find a shared input between two preflighted live sensor queries.
    pub(crate) fn shares_live_input(&self, other: &Self) -> Result<bool> {
        if self.source == ActuatorReadSource::Http || other.source == ActuatorReadSource::Http {
            return Ok(self.source == other.source && self.actuator_id == other.actuator_id);
        }
        if self.driver_id != other.driver_id {
            return Ok(false);
        }
        let channels = self
            .commands
            .iter()
            .map(|line| live_sensor_channel(line))
            .collect::<Result<Vec<_>>>()?;
        for line in &other.commands {
            if channels.contains(&live_sensor_channel(line)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Validate that this sensor's command is a read on the selected live driver.
    pub fn validate_live(&self, driver_id: &str) -> Result<()> {
        if self.source == ActuatorReadSource::Http {
            ensure!(
                self.driver_id.is_empty() && self.commands.is_empty(),
                "HTTP actuator {} must not use a controller driver",
                self.actuator_id
            );
            return Ok(());
        }
        ensure!(
            self.driver_id == driver_id,
            "actuator {} belongs to driver {}, not {driver_id}",
            self.actuator_id,
            self.driver_id
        );
        for line in &self.commands {
            live_sensor_channel(line).with_context(|| {
                format!(
                    "unsupported live sensor query {line:?} for actuator {}",
                    self.actuator_id
                )
            })?;
        }
        Ok(())
    }

    fn read(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<ActuatorReport> {
        let pattern = self
            .pattern
            .as_ref()
            .context("actuator query has no read pattern")?;
        let response = exchange(session, &self.commands)?;
        let controller_line = matching_response(session, response, pattern)?
            .context("controller returned no matching actuator response")?;
        let value = pattern
            .captures(&controller_line)
            .and_then(|capture| capture.name("Value"))
            .context("actuator response did not contain a Value")?
            .as_str()
            .to_owned();
        ensure!(!value.is_empty(), "empty Value in actuator response");
        Ok(ActuatorReport {
            actuator_id: self.actuator_id.clone(),
            value,
            controller_line,
        })
    }
}

/// A preflighted actuator read that sends a `Value` argument and parses a
/// named `Value` capture, for example RS485/Photon bus packets.
pub struct ActuatorValueQuery {
    driver_id: String,
    actuator_id: String,
    name: String,
    index: i32,
    wait_for_motion: bool,
    gcode: Option<GcodeConfiguration>,
    pattern: Regex,
}

impl ActuatorValueQuery {
    /// Load a saved ReferenceActuator by ID whose read command accepts `Value`.
    pub fn load(machine_xml: &Path, actuator_id: &str) -> Result<Self> {
        let (driver_id, name, index, wait_for_motion) = xml::read(
            machine_xml,
            "openpnp-machine",
            |root| {
                let machine = xml::child(root, "machine").context("missing <machine> element")?;
                let mut candidates = ReferenceMachine::saved_actuators(machine)?
                    .into_iter()
                    .filter(|actuator| actuator.id == actuator_id);
                let actuator = candidates
                    .next()
                    .with_context(|| format!("unknown actuator {actuator_id:?}"))?;
                ensure!(
                    candidates.next().is_none(),
                    "duplicate actuator {actuator_id:?}"
                );
                ensure!(
                    actuator.class_name.as_deref()
                        == Some("org.openpnp.machine.reference.ReferenceActuator"),
                    "unsupported actuator class for {actuator_id:?}"
                );
                let driver_id = actuator
                    .driver_id
                    .context("<actuator> requires driver-id")?;
                let wait_for_motion = actuator.coordinated_before_read;
                if wait_for_motion {
                    let axes = ReferenceMachine::saved_axes(machine)?;
                    ensure!(
                        axes.iter()
                            .filter_map(|axis| axis.driver_id.as_deref())
                            .all(|id| id == driver_id),
                        "actuator {actuator_id:?} requires motion coordination across multiple drivers"
                    );
                }
                let name = actuator.name.unwrap_or_else(|| actuator_id.to_owned());
                Ok((driver_id, name, actuator.index, wait_for_motion))
            },
        )?;
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (_, pattern) = gcode
            .actuator_read_with_value(&driver_id, actuator_id, &name, index, "00")
            .with_context(|| format!("actuator {actuator_id:?} on driver {driver_id:?}"))?;
        Ok(Self {
            driver_id,
            actuator_id: actuator_id.to_owned(),
            name,
            index,
            wait_for_motion,
            gcode: Some(gcode),
            pattern,
        })
    }

    /// Resolve Java's `PhotonFeederData` actuator. If the machine has a saved
    /// actuator with that name, use its configured read command. Otherwise
    /// synthesize Java's default `M485 {Value}` / `rs485-reply: (?<Value>.*)`
    /// read on the live driver without rewriting the configuration.
    pub fn load_photon_data(machine_xml: &Path, driver_id: &str) -> Result<Self> {
        let name = crate::photon::feeder::ACTUATOR_DATA_NAME;
        let actuator = xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut matching = ReferenceMachine::saved_actuators(machine)?
                .into_iter()
                .filter(|actuator| actuator.name.as_deref() == Some(name));
            let found = matching.next();
            ensure!(
                matching.next().is_none(),
                "duplicate actuator named {name:?}"
            );
            Ok(found)
        })?;
        match actuator {
            Some(actuator) => {
                ensure!(
                    actuator.class_name.as_deref()
                        == Some("org.openpnp.machine.reference.ReferenceActuator"),
                    "unsupported Photon data actuator class for {:?}",
                    actuator.id
                );
                let driver = actuator.driver_id.as_deref().unwrap_or(driver_id);
                ensure!(
                    driver == driver_id,
                    "Photon data actuator {} belongs to driver {driver}, not {driver_id}",
                    actuator.id
                );
                let name = actuator.name.unwrap_or_else(|| actuator.id.clone());
                let gcode = GcodeConfiguration::load(machine_xml)?;
                let (_, pattern) = gcode
                    .actuator_read_with_value(driver, &actuator.id, &name, actuator.index, "00")
                    .with_context(|| {
                        format!(
                            "Photon data actuator {:?} on driver {driver:?}",
                            actuator.id
                        )
                    })?;
                Ok(Self {
                    driver_id: driver.to_owned(),
                    actuator_id: actuator.id,
                    name,
                    index: actuator.index,
                    wait_for_motion: actuator.coordinated_before_read,
                    gcode: Some(gcode),
                    pattern,
                })
            }
            None => {
                let pattern = Regex::new(r"\A(?:rs485-reply: (?<Value>.*))\z")
                    .context("invalid default Photon actuator read regex")?;
                Ok(Self {
                    driver_id: driver_id.to_owned(),
                    actuator_id: name.to_owned(),
                    name: name.to_owned(),
                    index: 0,
                    wait_for_motion: false,
                    gcode: None,
                    pattern,
                })
            }
        }
    }

    pub fn actuator_id(&self) -> &str {
        &self.actuator_id
    }

    pub fn validate_live(&self, driver_id: &str) -> Result<()> {
        ensure!(
            self.driver_id == driver_id,
            "actuator {} belongs to driver {}, not {driver_id}",
            self.actuator_id,
            self.driver_id
        );
        if self.gcode.is_some() {
            for line in self.commands_for("00")? {
                validate_live_string_command(&line).with_context(|| {
                    format!(
                        "unsupported live actuator read {line:?} for actuator {}",
                        self.actuator_id
                    )
                })?;
            }
        } else {
            validate_live_string_command("M485 00")
                .context("unsupported live Photon actuator read")?;
        }
        Ok(())
    }

    fn commands_for(&self, value: &str) -> Result<Vec<String>> {
        match &self.gcode {
            Some(gcode) => Ok(gcode
                .actuator_read_with_value(
                    &self.driver_id,
                    &self.actuator_id,
                    &self.name,
                    self.index,
                    value,
                )?
                .0),
            None => {
                ensure!(
                    !value.is_empty()
                        && value.len() <= 128
                        && value
                            .bytes()
                            .all(|byte| byte.is_ascii_hexdigit() || byte == b' '),
                    "invalid Photon actuator read value"
                );
                Ok(vec![format!("M485 {value}")])
            }
        }
    }

    fn read(
        &self,
        session: &mut CommandSession<DeadlineTransport>,
        value: &str,
    ) -> Result<ActuatorReport> {
        let commands = self.commands_for(value)?;
        for line in &commands {
            validate_live_string_command(line).with_context(|| {
                format!(
                    "unsupported live actuator read {line:?} for actuator {}",
                    self.actuator_id
                )
            })?;
        }
        let response = exchange(session, &commands)?;
        let controller_line = matching_response(session, response, &self.pattern)?
            .context("controller returned no matching actuator response")?;
        let value = self
            .pattern
            .captures(&controller_line)
            .and_then(|capture| capture.name("Value"))
            .context("actuator response did not contain a Value")?
            .as_str()
            .to_owned();
        Ok(ActuatorReport {
            actuator_id: self.actuator_id.clone(),
            value,
            controller_line,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct ActuatorReport {
    pub actuator_id: String,
    pub value: String,
    pub controller_line: String,
}

struct MotionCompletion {
    commands: Vec<String>,
    pattern: Option<String>,
}

enum ConnectionSettings {
    Serial(SerialSettings),
    Tcp { host: String, port: u16 },
    Null,
}

struct SerialSettings {
    port: String,
    baud: u32,
    data_bits: DataBits,
    flow_control: FlowControl,
    parity: Parity,
    stop_bits: StopBits,
    dtr: bool,
    rts: bool,
}

struct ReportAxis {
    id: String,
    variable: String,
    letter: String,
    unit: AxisUnit,
}

#[derive(Debug, Serialize)]
pub struct PositionReport {
    pub axes: Vec<ReportedAxis>,
    pub controller_line: String,
}

#[derive(Debug, Serialize)]
pub struct ReportedAxis {
    pub axis_id: String,
    pub letter: String,
    pub unit: AxisUnit,
    pub coordinate: f64,
}

pub enum ControllerEndpoint<'a> {
    Serial { port: &'a str, baud: u32 },
    Tcp { host: &'a str, port: u16 },
}

/// Save a new machine XML with the selected driver's connection settings.
/// Untouched XML, including declarations the Rust port does not yet load, is preserved.
pub fn write_controller_configuration(
    source: &Path,
    output: &Path,
    driver_id: &str,
    endpoint: ControllerEndpoint<'_>,
) -> Result<()> {
    let input =
        fs::read_to_string(source).with_context(|| format!("reading {}", source.display()))?;
    let document =
        Document::parse(&input).with_context(|| format!("parsing {}", source.display()))?;
    let (_, driver) = gcode_driver(document.root_element(), driver_id)?;
    let (section, first, second) = match endpoint {
        ControllerEndpoint::Serial { port, baud } => {
            validate_endpoint_text(port)?;
            ensure!(baud > 0, "baud rate must be positive");
            ("serial", ("port-name", port), ("baud", baud.to_string()))
        }
        ControllerEndpoint::Tcp { host, port } => {
            validate_endpoint_text(host)?;
            ensure!(port > 0, "TCP port must be positive");
            ("tcp", ("ip-address", host), ("port", port.to_string()))
        }
    };
    let mut connections = driver.children().filter(|node| node.has_tag_name(section));
    let connection = connections
        .next()
        .with_context(|| format!("driver {driver_id:?} has no <{section}> settings"))?;
    ensure!(
        connections.next().is_none(),
        "driver {driver_id:?} has multiple <{section}> settings"
    );
    let mut edits = Vec::new();
    update_attributes(&input, driver, &[("communications", section)], &mut edits)?;
    update_attributes(
        &input,
        connection,
        &[first, (second.0, &second.1)],
        &mut edits,
    )?;
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let mut content = input;
    for (range, value) in edits.into_iter().rev() {
        content.replace_range(range, &value);
    }
    let document = Document::parse(&content).context("validating updated machine XML")?;
    let (_, driver) = gcode_driver(document.root_element(), driver_id)?;
    let driver = ReferenceDriver::parse_with_duplicate_commands(driver, None)?;
    connection_from_driver(&driver)?;

    let directory = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(content.as_bytes())
        .context("writing machine XML")?;
    file.as_file().sync_all().context("syncing machine XML")?;
    file.persist_noclobber(output)
        .with_context(|| format!("creating {}", output.display()))?;
    Ok(())
}

fn validate_endpoint_text(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control),
        "invalid controller endpoint"
    );
    Ok(())
}

fn update_attributes(
    source: &str,
    node: Element<'_, '_>,
    attributes: &[(&str, &str)],
    edits: &mut Vec<(Range<usize>, String)>,
) -> Result<()> {
    let mut added = String::new();
    for (name, value) in attributes {
        let value = value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;");
        if let Some(attribute) = node.attribute_node(*name) {
            edits.push((attribute.range_value(), value));
        } else {
            added.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    if !added.is_empty() {
        let tag = format!("<{}", node.tag_name().name());
        let start = node.range().start;
        ensure!(
            source[start..].starts_with(&tag),
            "unsupported qualified connection XML tag"
        );
        let position = start + tag.len();
        edits.push((position..position, added));
    }
    Ok(())
}

fn gcode_driver<'a, 'input>(
    root: Element<'a, 'input>,
    driver_id: &str,
) -> Result<(Element<'a, 'input>, Element<'a, 'input>)> {
    let (machine, driver) = controller_driver(root, driver_id)?;
    let class = driver
        .attribute("class")
        .and_then(|name| name.rsplit('.').next());
    ensure!(
        matches!(class, Some("GcodeDriver" | "GcodeAsyncDriver")),
        "unsupported controller class {class:?}"
    );
    Ok((machine, driver))
}

fn controller_driver<'a, 'input>(
    root: Element<'a, 'input>,
    driver_id: &str,
) -> Result<(Element<'a, 'input>, Element<'a, 'input>)> {
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "expected <openpnp-machine>"
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let mut matches = Vec::new();
    let mut index = 0usize;
    for group in machine
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("drivers"))
    {
        for driver in group
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("driver"))
        {
            let saved_id = driver
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty());
            let effective = saved_id
                .map(str::to_owned)
                .unwrap_or_else(|| format!("driver-{index}"));
            index += 1;
            if effective == driver_id {
                matches.push(driver);
            }
        }
    }
    for driver in machine
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("driver"))
    {
        let saved_id = driver
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let effective = saved_id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("driver-{index}"));
        index += 1;
        if effective == driver_id {
            matches.push(driver);
        }
    }
    let driver = matches
        .first()
        .copied()
        .with_context(|| format!("unknown driver {driver_id:?}"))?;
    ensure!(matches.len() == 1, "duplicate driver {driver_id:?}");
    let class = driver
        .attribute("class")
        .and_then(|name| name.rsplit('.').next());
    ensure!(
        matches!(
            class,
            Some("GcodeDriver" | "GcodeAsyncDriver" | "NullDriver")
        ),
        "unsupported controller class {class:?}"
    );
    Ok((machine, driver))
}

fn saved_actuator_map(machine: Element<'_, '_>) -> Result<HashMap<String, ReferenceActuator>> {
    // Ambiguous actuator IDs are rejected by `ActuatorQuery::load`; the
    // controller map keeps the first saved entry so unrelated driver queries
    // still load configurations with duplicate legacy entries.
    let mut actuators = HashMap::new();
    for actuator in ReferenceMachine::saved_actuators(machine)? {
        actuators.entry(actuator.id.clone()).or_insert(actuator);
    }
    Ok(actuators)
}

fn null_controller_query(
    machine: Element<'_, '_>,
    driver_id: &str,
    actuators: HashMap<String, ReferenceActuator>,
    gcode: GcodeConfiguration,
) -> Result<ControllerQuery> {
    let mut axes = Vec::new();
    for model in ReferenceMachine::saved_axes(machine)? {
        if model.driver_id.as_deref() != Some(driver_id) {
            continue;
        }
        let letter = model.letter.context("missing letter attribute")?;
        let letter = letter.trim().to_owned();
        ensure!(
            letter.len() == 1 && letter.bytes().all(|byte| byte.is_ascii_alphabetic()),
            "NullDriver axis {} needs a single-letter letter attribute",
            model.id
        );
        let axis_type = model.axis_type.context("missing type attribute")?;
        let unit = if matches!(axis_type, ModelAxisType::Rotation) {
            AxisUnit::Degrees
        } else {
            AxisUnit::Millimeters
        };
        axes.push(ReportAxis {
            id: model.id,
            variable: letter.clone(),
            letter,
            unit,
        });
    }
    ensure!(!axes.is_empty(), "driver has no configured controller axes");
    let pattern = axes
        .iter()
        .map(|axis| {
            format!(
                "{}:(?<{}>-?\\d+(?:\\.\\d+)?)",
                regex::escape(&axis.letter),
                axis.variable
            )
        })
        .collect::<Vec<_>>()
        .join("\\s+");
    let parser = Regex::new(&format!(r"\A(?:{pattern})\z"))
        .context("invalid NullDriver position report pattern")?;
    let standard_fault = r"(?i:(?:error|alarm)(?:[: ].*)?|!!.*)";
    let patterns = ResponsePatterns::new("ok", Some(standard_fault))?;
    Ok(ControllerQuery {
        driver_id: driver_id.to_owned(),
        connection: ConnectionSettings::Null,
        timeout: Duration::from_millis(5000),
        serial_startup_delay: Duration::ZERO,
        line_ending: LineEnding::Lf,
        patterns,
        position: PositionQuery {
            query: vec!["M114".to_owned()],
            parser,
            axes,
            unit_mm: 1.0,
        },
        completion: MotionCompletion {
            commands: vec!["M400".to_owned()],
            pattern: None,
        },
        live: LiveConfiguration {
            startup: vec!["G21".to_owned(), "G90".to_owned()],
            ambiguous_command: None,
            setup_home: Err(anyhow::anyhow!(
                "NullDriver {driver_id} has no controller homing; use offline simulation or configure a G-code driver for setup homing"
            )),
        },
        actuators,
        gcode,
    })
}

fn connection_from_driver(driver: &ReferenceDriver) -> Result<(ConnectionSettings, LineEnding)> {
    ensure!(
        driver.communications_specified,
        "<driver> requires communications"
    );
    match driver.communications {
        DriverCommunications::Serial => {
            ensure!(
                driver.has_serial_section,
                "missing configured controller connection"
            );
            let serial = &driver.serial;
            let data_bits = match serial.data_bits {
                SerialDataBits::Five => DataBits::Five,
                SerialDataBits::Six => DataBits::Six,
                SerialDataBits::Seven => DataBits::Seven,
                SerialDataBits::Eight => DataBits::Eight,
            };
            let flow_control = match serial.flow_control {
                SerialFlowControl::Off => FlowControl::None,
                SerialFlowControl::RtsCts => FlowControl::Hardware,
                SerialFlowControl::XonXoff => FlowControl::Software,
            };
            let parity = match serial.parity {
                SerialParity::None => Parity::None,
                SerialParity::Odd => Parity::Odd,
                SerialParity::Even => Parity::Even,
                SerialParity::Mark | SerialParity::Space => {
                    bail!("unsupported serial parity {:?}", serial.parity.as_str())
                }
            };
            let stop_bits = match serial.stop_bits {
                SerialStopBits::One => StopBits::One,
                SerialStopBits::Two => StopBits::Two,
                SerialStopBits::OnePointFive => {
                    bail!(
                        "unsupported serial stop bits {:?}",
                        serial.stop_bits.as_str()
                    )
                }
            };
            Ok((
                ConnectionSettings::Serial(SerialSettings {
                    port: serial.port_name.clone(),
                    baud: serial.baud,
                    data_bits,
                    flow_control,
                    parity,
                    stop_bits,
                    dtr: serial.set_dtr,
                    rts: serial.set_rts,
                }),
                line_ending(serial.line_ending),
            ))
        }
        DriverCommunications::Tcp => {
            ensure!(
                driver.has_tcp_section,
                "missing configured controller connection"
            );
            Ok((
                ConnectionSettings::Tcp {
                    host: driver.tcp.ip_address.clone(),
                    port: driver.tcp.port,
                },
                line_ending(driver.tcp.line_ending),
            ))
        }
    }
}

fn line_ending(ending: DriverLineEnding) -> LineEnding {
    match ending {
        DriverLineEnding::Cr => LineEnding::Cr,
        DriverLineEnding::Lf => LineEnding::Lf,
        DriverLineEnding::CrLf => LineEnding::CrLf,
    }
}

impl ControllerQuery {
    /// Load the saved connection and position query for a specific controller
    /// driver. `NullDriver` uses an in-process controller without a transport.
    pub fn load(machine_xml: impl AsRef<Path>, driver_id: &str) -> Result<Self> {
        let machine_xml = machine_xml.as_ref();
        let gcode = GcodeConfiguration::load_allow_duplicate_commands(machine_xml)?;
        xml::read(machine_xml, "openpnp-machine", |root| {
            let (machine, driver_element) = controller_driver(root, driver_id)?;
            let actuators = saved_actuator_map(machine)?;
            let driver =
                ReferenceDriver::parse_with_duplicate_commands(driver_element, Some(driver_id))?;
            if driver.is_null_driver() {
                return null_controller_query(machine, driver_id, actuators, gcode);
            }
            let (settings, line_ending) = connection_from_driver(&driver)?;
            let milliseconds = if driver.timeout_milliseconds_specified {
                u64::try_from(driver.timeout_milliseconds).context("invalid controller timeout")?
            } else {
                5000
            };
            ensure!(milliseconds != 0, "controller timeout must be positive");

            let confirm = global_command_text(&driver, DriverCommandType::CommandConfirmRegex)
                .context("missing controller confirmation pattern")?;
            let standard_fault = r"(?i:(?:error|alarm)(?:[: ].*)?|!!.*)";
            let error = match global_command_text(&driver, DriverCommandType::CommandErrorRegex) {
                Some(configured) => {
                    ensure!(!configured.is_empty(), "empty COMMAND_ERROR_REGEX");
                    format!("(?:{configured})|{standard_fault}")
                }
                None => standard_fault.to_owned(),
            };
            let patterns = ResponsePatterns::new(&confirm, Some(&error))?;
            let query = global_command_text(&driver, DriverCommandType::GetPositionCommand)
                .context("missing controller position query")?;
            let query = command_lines(&query);
            ensure!(!query.is_empty(), "controller position query is empty");
            let pattern = global_command_text(&driver, DriverCommandType::PositionReportRegex)
                .context("missing controller position report pattern")?;
            let parser = Regex::new(&format!(r"\A(?:{pattern})\z"))
                .context("invalid controller position report pattern")?;

            let letters = driver.using_letter_variables;
            let mut axes = Vec::new();
            for model in ReferenceMachine::saved_axes(machine)? {
                if model.driver_id.as_deref() != Some(driver_id) {
                    continue;
                }
                let letter = model.letter.context("missing letter attribute")?;
                let axis_type = model.axis_type.context("missing type attribute")?;
                let unit = if matches!(axis_type, ModelAxisType::Rotation) {
                    AxisUnit::Degrees
                } else {
                    AxisUnit::Millimeters
                };
                axes.push(ReportAxis {
                    id: model.id,
                    variable: if letters {
                        letter.clone()
                    } else {
                        axis_type.as_str().to_owned()
                    },
                    letter,
                    unit,
                });
            }
            ensure!(!axes.is_empty(), "driver has no configured controller axes");
            Ok(Self {
                driver_id: driver_id.to_owned(),
                connection: settings,
                timeout: Duration::from_millis(milliseconds),
                serial_startup_delay: Duration::from_millis(
                    u64::try_from(driver.connect_wait_time_milliseconds)
                        .context("invalid controller startup delay")?,
                ),
                line_ending,
                patterns,
                position: PositionQuery {
                    query,
                    parser,
                    axes,
                    unit_mm: length_mm(Length::new(1.0, driver.units))?,
                },
                completion: MotionCompletion {
                    commands: global_command_text(
                        &driver,
                        DriverCommandType::MoveToCompleteCommand,
                    )
                    .map(|value| command_lines(&value))
                    .unwrap_or_default(),
                    pattern: global_command_text(&driver, DriverCommandType::MoveToCompleteRegex),
                },
                live: LiveConfiguration {
                    startup: global_command_text(&driver, DriverCommandType::ConnectCommand)
                        .map(|value| command_lines(&value))
                        .unwrap_or_default(),
                    ambiguous_command: [
                        DriverCommandType::ConnectCommand,
                        DriverCommandType::GetPositionCommand,
                        DriverCommandType::PositionReportRegex,
                        DriverCommandType::MoveToCompleteCommand,
                        DriverCommandType::MoveToCompleteRegex,
                        DriverCommandType::CommandConfirmRegex,
                        DriverCommandType::CommandErrorRegex,
                    ]
                    .into_iter()
                    .find(|kind| global_command_count(&driver, *kind) > 1)
                    .map(DriverCommandType::as_str),
                    setup_home: SetupHome::load(machine, &driver, driver_id),
                },
                actuators,
                gcode,
            })
        })
    }

    /// Preflight the supported homed, millimeter-mode setup without connecting.
    pub fn validate_live_start(&self) -> Result<()> {
        self.live.validate(&self.position, &self.completion)
    }

    /// Validate controller homing and the configured XYZ setup position offline.
    pub fn validate_home_for_setup(&self) -> Result<()> {
        self.validate_live_start()?;
        self.live.setup_home().map(|_| ())
    }

    pub(crate) fn validate_connection(&self, serial_override: Option<&str>) -> Result<()> {
        match &self.connection {
            ConnectionSettings::Serial(settings) => {
                let port = serial_override.unwrap_or(&settings.port);
                ensure!(!port.trim().is_empty(), "no serial port configured");
            }
            ConnectionSettings::Tcp { .. } | ConnectionSettings::Null => ensure!(
                serial_override.is_none(),
                "serial port override applies only to serial drivers"
            ),
        }
        Ok(())
    }

    /// Open the configured connection and send only its position query.
    pub fn read_position(self, serial_override: Option<&str>) -> Result<PositionReport> {
        self.connect(serial_override)?.read_position()
    }

    /// Open the configured connection without sending any G-code.
    pub fn connect(self, serial_override: Option<&str>) -> Result<ConnectedController> {
        self.validate_connection(serial_override)?;
        let wire = match &self.connection {
            ConnectionSettings::Serial(settings) => {
                let serial = settings.open(serial_override, self.timeout)?;
                std::thread::sleep(self.serial_startup_delay);
                serial
                    .clear(serialport::ClearBuffer::Input)
                    .context("clearing controller startup messages")?;
                Wire::Serial(serial)
            }
            ConnectionSettings::Tcp { host, port } => {
                let started = Instant::now();
                let mut last_error = None;
                let mut socket = None;
                for address in (host.as_str(), *port)
                    .to_socket_addrs()
                    .context("resolving controller host")?
                {
                    let remaining = self
                        .timeout
                        .checked_sub(started.elapsed())
                        .context("controller connection timed out")?;
                    match try_connect(&address, remaining) {
                        Ok(stream) => {
                            socket = Some(stream);
                            break;
                        }
                        Err(error) => last_error = Some(error),
                    }
                }
                Wire::Tcp(socket.with_context(|| {
                    last_error.map_or_else(
                        || "controller host has no addresses".to_owned(),
                        |error| error.to_string(),
                    )
                })?)
            }
            ConnectionSettings::Null => Wire::Null(NullController::new(&self.position.axes)),
        };
        let transport = DeadlineTransport {
            wire,
            started: Instant::now(),
            budget: self.timeout,
        };
        Ok(ConnectedController {
            driver_id: self.driver_id,
            session: CommandSession::new(transport, self.patterns, self.line_ending),
            position: self.position,
            completion: self.completion,
            live: self.live,
            live_started: false,
            actuators: self.actuators,
            gcode: self.gcode,
            http: HttpActuatorClient::new(),
            actuator_states: HashMap::new(),
        })
    }
}

impl ConnectedController {
    /// Establish absolute millimeter mode, synchronize and report the current axes.
    /// The caller must establish that the controller is already homed.
    pub fn begin_live(&mut self) -> Result<PositionReport> {
        let result = (|| {
            self.prepare_live_mode()?;
            let report = self.read_position()?;
            self.live_started = true;
            Ok(report)
        })();
        self.finish_live(result)
            .context("establishing live controller mode")
    }

    /// Run the configured controller home for setup and verify raw XYZ at rest.
    /// This does not perform vision homing or reset controller coordinates.
    pub fn home_for_setup(&mut self) -> Result<PositionReport> {
        let result = (|| {
            self.live.setup_home()?;
            self.prepare_live_mode()?;
            let home = self.live.setup_home()?;
            let transport = self.session.transport_mut();
            let regular_timeout = transport.budget;
            transport.budget = home.timeout;
            transport.started = Instant::now();
            let home_result = home.send(&mut self.session);
            self.session.transport_mut().budget = regular_timeout;
            home_result?;
            self.wait_for_motion_completion()?;
            let report = self.read_position()?;
            self.live.setup_home()?.verify(&report)?;
            self.live_started = true;
            Ok(report)
        })();
        self.finish_live(result)
            .context("homing controller for setup")
    }

    fn prepare_live_mode(&mut self) -> Result<()> {
        ensure!(
            !self.live_started,
            "live controller mode already established"
        );
        self.live.validate(&self.position, &self.completion)?;
        self.session.transport_mut().started = Instant::now();
        exchange(&mut self.session, &self.live.startup)?;
        self.wait_for_motion_completion()
    }

    /// Execute a checked absolute move and wait for physical motion completion.
    pub fn execute_move(&mut self, movement: &DriverMove) -> Result<()> {
        let result = (|| {
            ensure!(
                self.live_started,
                "begin live controller mode before motion"
            );
            ensure!(
                movement.driver_id == self.driver_id,
                "move belongs to driver {}, not {}",
                movement.driver_id,
                self.driver_id
            );
            let (command, words, _) = live_move_words(movement)?;
            let pre_move_commands = validated_pre_move_commands(movement)?;
            for letter in words.keys() {
                ensure!(
                    self.position
                        .axes
                        .iter()
                        .any(|axis| single_letter(&axis.letter) == Some(*letter)),
                    "move addresses unknown axis {letter} on driver {}",
                    self.driver_id
                );
            }
            self.session.transport_mut().started = Instant::now();
            for pre_move in pre_move_commands {
                self.session.send(pre_move)?;
            }
            self.session.send(command)?;
            self.wait_for_motion_completion()
        })();
        self.finish_live(result)
            .context("executing controller move")
    }

    /// Relabel equivalent reported rotation coordinates using the configured G92.
    pub fn rebase_rotation(
        &mut self,
        movement: &DriverMove,
        axes: &[AxisCoordinate],
    ) -> Result<()> {
        let result = (|| {
            ensure!(
                self.live_started,
                "begin live controller mode before rotation rebase"
            );
            ensure!(
                movement.driver_id == self.driver_id,
                "rotation rebase is for a different driver"
            );
            let [line] = movement.commands.as_slice() else {
                bail!("rotation rebase requires one configured G92");
            };
            let (opcode, words) = live_words(line)?;
            ensure!(
                opcode == ('G', 92) && !words.is_empty(),
                "rotation rebase requires G92 with explicit rotation addresses"
            );
            ensure!(
                axes.iter()
                    .all(|axis| matches!(axis.axis_type, AxisType::Rotation)
                        && axis.unit == AxisUnit::Degrees
                        && axis
                            .letter
                            .as_deref()
                            .and_then(single_letter)
                            .is_some_and(|letter| "ABCUVWE".contains(letter))
                        && self.position.axes.iter().any(|known| known.id == axis.id
                            && Some(known.letter.as_str()) == axis.letter.as_deref()
                            && known.unit == AxisUnit::Degrees)),
                "rotation rebase contains unknown or non-rotation axes"
            );
            verify_axis_words(movement, axes, 1e-8, words)?;
            self.wait_for_motion_completion()?;
            let report = self.read_position()?;
            for axis in axes {
                let mut matching = report
                    .axes
                    .iter()
                    .filter(|reported| reported.axis_id == axis.id);
                let current = matching
                    .next()
                    .context("position report omitted rotation axis")?;
                let turns = (current.coordinate - axis.coordinate) / 360.0;
                ensure!(
                    matching.next().is_none()
                        && turns.round() != 0.0
                        && (turns - turns.round()).abs() <= 1e-8,
                    "rotation rebase must preserve the reported orientation on axis {}",
                    axis.id
                );
            }
            self.session.transport_mut().started = Instant::now();
            self.session.send(live_command_code(line)?)?;
            self.wait_for_motion_completion()
        })();
        self.finish_live(result)
            .context("rebasing controller rotation coordinates")
    }

    /// Relabel only X and Y, contingent on the complete report at exposure.
    pub fn rebase_xy(
        &mut self,
        movement: &DriverMove,
        axes: &[AxisCoordinate],
        exposure_position: &PositionReport,
    ) -> Result<PositionReport> {
        let result = (|| {
            ensure!(
                self.live_started,
                "begin live controller mode before XY rebase"
            );
            ensure!(
                movement.driver_id == self.driver_id,
                "XY rebase is for a different driver"
            );
            let [line] = movement.commands.as_slice() else {
                bail!("XY rebase requires one configured G92");
            };
            let (opcode, words) = live_words(line)?;
            ensure!(
                opcode == ('G', 92)
                    && words.len() == 2
                    && words.contains_key(&'X')
                    && words.contains_key(&'Y'),
                "XY rebase requires G92 with exactly X and Y addresses"
            );
            ensure!(
                axes.len() == 2
                    && axes.iter().all(|axis| {
                        axis.unit == AxisUnit::Millimeters
                            && matches!(
                                (axis.axis_type, axis.letter.as_deref()),
                                (AxisType::X, Some("X")) | (AxisType::Y, Some("Y"))
                            )
                            && self.position.axes.iter().any(|known| {
                                known.id == axis.id
                                    && Some(known.letter.as_str()) == axis.letter.as_deref()
                                    && known.unit == axis.unit
                            })
                    }),
                "XY rebase contains unknown or non-Cartesian axes"
            );
            // The configured X/Y template may round to four decimal places.
            verify_axis_words(movement, axes, 0.000_050_001, words)?;

            self.wait_for_motion_completion()?;
            let before = self.read_position()?;
            self.verify_rebase_report(exposure_position, &before, &[])?;
            self.session.transport_mut().started = Instant::now();
            self.session.send(live_command_code(line)?)?;
            self.wait_for_motion_completion()?;
            let after = self.read_position()?;
            self.verify_rebase_report(&before, &after, axes)
                .context("G92 was sent but the new coordinate report could not be verified")?;
            Ok(after)
        })();
        self.finish_live(result)
            .context("rebasing controller XY coordinates")
    }

    fn verify_rebase_report(
        &self,
        expected: &PositionReport,
        actual: &PositionReport,
        changed: &[AxisCoordinate],
    ) -> Result<()> {
        fn coordinate(report: &PositionReport, axis: &ReportAxis) -> Result<f64> {
            let mut matching = report
                .axes
                .iter()
                .filter(|reported| reported.axis_id == axis.id);
            let found = matching
                .next()
                .with_context(|| format!("position report omitted axis {}", axis.letter))?;
            ensure!(
                matching.next().is_none()
                    && found.unit == axis.unit
                    && found.letter == axis.letter
                    && found.coordinate.is_finite(),
                "invalid reported axis {}",
                axis.letter
            );
            Ok(found.coordinate)
        }

        for axis in &self.position.axes {
            let old = coordinate(expected, axis)?;
            let new = coordinate(actual, axis)?;
            let target = changed.iter().find(|candidate| candidate.id == axis.id);
            let (expected, tolerance) =
                target.map_or((old, 0.0), |value| (value.coordinate, 0.010000000001));
            ensure!(
                (new - expected).abs() <= tolerance,
                "axis {} reported {new}, expected {expected}",
                axis.letter
            );
        }
        Ok(())
    }

    /// Confirm every command in a configured Boolean output transition, then dwell.
    pub fn execute_boolean(&mut self, action: &BooleanActuation) -> Result<()> {
        if action.driver_id.is_empty() {
            ensure!(
                action.commands.is_empty(),
                "driverless Boolean actuator {} has unexpected output commands",
                action.actuator_id
            );
            let model = self.actuator_model(&action.actuator_id)?;
            let result = self.execute_boolean_for_model(&model, action.on, 0);
            if result.is_ok() {
                self.actuator_states
                    .insert(action.actuator_id.clone(), action.on);
            }
            return result
                .with_context(|| format!("executing Boolean output {}", action.actuator_id));
        }
        let result = self.execute_output(action, false);
        if result.is_ok() {
            self.actuator_states
                .insert(action.actuator_id.clone(), action.on);
        }
        result
    }

    pub(crate) fn execute_camera_light(&mut self, action: &BooleanActuation) -> Result<()> {
        if action.driver_id.is_empty() {
            ensure!(
                action.commands.is_empty(),
                "driverless camera light {} has unexpected output commands",
                action.actuator_id
            );
            let model = self.actuator_model(&action.actuator_id)?;
            let result = self.execute_boolean_for_model(&model, action.on, 0);
            if result.is_ok() {
                self.actuator_states
                    .insert(action.actuator_id.clone(), action.on);
            }
            return result
                .with_context(|| format!("executing camera light {}", action.actuator_id));
        }
        let result = self.execute_output(action, true);
        if result.is_ok() {
            self.actuator_states
                .insert(action.actuator_id.clone(), action.on);
        }
        result
    }

    pub(crate) fn execute_numeric(&mut self, action: &NumericActuation) -> Result<()> {
        if action.driver_id.is_empty() {
            ensure!(
                action.commands.is_empty(),
                "driverless numeric actuator {} has unexpected output commands",
                action.actuator_id
            );
            let model = self.actuator_model(&action.actuator_id)?;
            return self
                .execute_numeric_for_model(&model, action.value, 0)
                .with_context(|| format!("executing numeric output {}", action.actuator_id));
        }
        let result = validate_live_numeric(action, &self.driver_id)
            .and_then(|_| self.send_live_output(&action.commands, 0));
        self.finish_live(result)
            .with_context(|| format!("executing numeric output {}", action.actuator_id))
    }

    pub(crate) fn execute_string(&mut self, action: &StringActuation) -> Result<()> {
        if action.driver_id.is_empty() {
            ensure!(
                action.commands.is_empty(),
                "driverless String actuator {} has unexpected output commands",
                action.actuator_id
            );
            let model = self.actuator_model(&action.actuator_id)?;
            return self
                .execute_string_for_model(&model, &action.value, 0)
                .with_context(|| format!("executing String output {}", action.actuator_id));
        }
        let result = validate_live_string(action, &self.driver_id)
            .and_then(|_| self.send_live_output(&action.commands, 0));
        self.finish_live(result)
            .with_context(|| format!("executing String output {}", action.actuator_id))
    }

    pub(crate) fn actuator_state(&self, actuator_id: &str) -> Option<bool> {
        self.actuator_states.get(actuator_id).copied()
    }

    fn actuator_model(&self, actuator_id: &str) -> Result<ReferenceActuator> {
        self.actuators
            .get(actuator_id)
            .cloned()
            .with_context(|| format!("unknown actuator {actuator_id:?}"))
    }

    fn execute_boolean_for_model(
        &mut self,
        model: &ReferenceActuator,
        on: bool,
        depth: u8,
    ) -> Result<()> {
        if model.is_script_actuator() {
            require_script_support(model)?;
        }
        if model.is_thermistor_actuator() {
            bail!(
                "ThermistorToLinearSensorActuator {:?} can only read, not actuate",
                model.id
            );
        }
        if model.value_type == ActuatorValueType::Profile {
            self.execute_profile_for_model(model, None, Some(on), depth)?;
            self.actuator_states.insert(model.id.clone(), on);
            return Ok(());
        }
        if model.is_http_actuator() {
            ensure!(
                model.value_type == ActuatorValueType::Boolean,
                "expected a Boolean HttpActuator for {:?}",
                model.id
            );
            let result = self
                .http
                .actuate_boolean(model, on)
                .with_context(|| format!("actuating HTTP actuator {:?}", model.id));
            return self.finish_live(result);
        }
        ensure!(
            model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
                && model.value_type == ActuatorValueType::Boolean,
            "expected a Boolean ReferenceActuator for profile or signaler actuator {:?}",
            model.id
        );
        let name = model.name.as_deref().context("<actuator> requires name")?;
        let driver_id = model
            .driver_id
            .as_deref()
            .context("<actuator> requires driver-id")?;
        let [off, on_commands] =
            self.gcode
                .boolean_commands(driver_id, &model.id, name, model.index)?;
        let action = BooleanActuation {
            driver_id: driver_id.to_owned(),
            actuator_id: model.id.clone(),
            on,
            commands: if on { on_commands } else { off },
            dwell_ms: 0,
        };
        let result = self.execute_output(&action, false);
        if result.is_ok() {
            self.actuator_states.insert(model.id.clone(), on);
        }
        result
    }

    fn execute_numeric_for_model(
        &mut self,
        model: &ReferenceActuator,
        value: f64,
        _depth: u8,
    ) -> Result<()> {
        if model.is_script_actuator() {
            require_script_support(model)?;
        }
        if model.is_thermistor_actuator() {
            bail!(
                "ThermistorToLinearSensorActuator {:?} can only read, not actuate",
                model.id
            );
        }
        ensure!(
            model.value_type != ActuatorValueType::Profile,
            "Profile actuator {:?} cannot be actuated with a numeric value",
            model.id
        );
        if model.is_http_actuator() {
            ensure!(
                model.value_type == ActuatorValueType::Double,
                "expected a Double HttpActuator for {:?}",
                model.id
            );
            let result = self
                .http
                .actuate_double(model, value)
                .with_context(|| format!("actuating HTTP actuator {:?}", model.id));
            return self.finish_live(result);
        }
        ensure!(
            model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
                && model.value_type == ActuatorValueType::Double,
            "expected a Double ReferenceActuator for profile actuator {:?}",
            model.id
        );
        let name = model.name.as_deref().context("<actuator> requires name")?;
        let driver_id = model
            .driver_id
            .as_deref()
            .context("<actuator> requires driver-id")?;
        let action = NumericActuation {
            driver_id: driver_id.to_owned(),
            actuator_id: model.id.clone(),
            value,
            commands: self.gcode.numeric_actuator_commands(
                driver_id,
                &model.id,
                name,
                model.index,
                value,
            )?,
        };
        self.execute_numeric(&action)
    }

    fn execute_string_for_model(
        &mut self,
        model: &ReferenceActuator,
        value: &str,
        depth: u8,
    ) -> Result<()> {
        if model.is_script_actuator() {
            require_script_support(model)?;
        }
        if model.is_thermistor_actuator() {
            bail!(
                "ThermistorToLinearSensorActuator {:?} can only read, not actuate",
                model.id
            );
        }
        if model.value_type == ActuatorValueType::Profile {
            self.execute_profile_for_model(model, Some(value), None, depth)?;
            return Ok(());
        }
        if model.is_http_actuator() {
            ensure!(
                model.value_type == ActuatorValueType::String,
                "expected a String HttpActuator for {:?}",
                model.id
            );
            let result = self
                .http
                .actuate_string(model, value)
                .with_context(|| format!("actuating HTTP actuator {:?}", model.id));
            return self.finish_live(result);
        }
        ensure!(
            model.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator")
                && model.value_type == ActuatorValueType::String,
            "expected a String ReferenceActuator for profile actuator {:?}",
            model.id
        );
        let name = model.name.as_deref().context("<actuator> requires name")?;
        let driver_id = model
            .driver_id
            .as_deref()
            .context("<actuator> requires driver-id")?;
        let action = StringActuation {
            driver_id: driver_id.to_owned(),
            actuator_id: model.id.clone(),
            value: value.to_owned(),
            commands: self.gcode.string_actuator_commands(
                driver_id,
                &model.id,
                name,
                model.index,
                value,
            )?,
        };
        self.execute_string(&action)
    }

    fn execute_profile_for_model(
        &mut self,
        model: &ReferenceActuator,
        profile_name: Option<&str>,
        on: Option<bool>,
        depth: u8,
    ) -> Result<()> {
        ensure!(
            depth < 4,
            "actuator profile nesting exceeds the supported depth for {:?}",
            model.id
        );
        ensure!(
            model.value_type == ActuatorValueType::Profile,
            "actuator {:?} is not a Profile actuator",
            model.id
        );
        let profiles = model
            .actuator_profiles
            .as_ref()
            .with_context(|| format!("Profile actuator {:?} has no actuator-profiles", model.id))?;
        let mut linked_models: Vec<ReferenceActuator> = Vec::new();
        for number in 1..=6 {
            let Some(id) = profiles.actuator_id(number) else {
                continue;
            };
            if linked_models.iter().any(|candidate| candidate.id == id) {
                continue;
            }
            let target = self.actuator_model(id).with_context(|| {
                format!(
                    "Profile actuator {:?} links to unknown actuator {id:?}",
                    model.id
                )
            })?;
            linked_models.push(target);
        }
        let linked: Vec<&ReferenceActuator> = linked_models.iter().collect();
        let (name, activations) = resolve_actuator_profile(profiles, profile_name, on, &linked)
            .with_context(|| format!("selecting profile for actuator {:?}", model.id))?;
        for activation in activations {
            let target = linked_models
                .iter()
                .find(|candidate| candidate.id == activation.actuator_id)
                .cloned()
                .with_context(|| {
                    format!(
                        "Profile {name:?} of actuator {:?} references unknown actuator {:?}",
                        model.id, activation.actuator_id
                    )
                })?;
            let result = match &activation.value {
                ProfileValue::Boolean(value) => {
                    self.execute_boolean_for_model(&target, *value, depth + 1)
                }
                ProfileValue::Double(value) => {
                    self.execute_numeric_for_model(&target, *value, depth + 1)
                }
                ProfileValue::String(value) => {
                    self.execute_string_for_model(&target, value, depth + 1)
                }
                ProfileValue::Profile(value) => {
                    self.execute_profile_for_model(&target, Some(value), None, depth + 1)
                }
            };
            result.with_context(|| {
                format!(
                    "executing profile {name:?} of actuator {:?} on {:?}",
                    model.id, activation.actuator_id
                )
            })?;
        }
        Ok(())
    }

    fn execute_output(&mut self, action: &BooleanActuation, camera_light: bool) -> Result<()> {
        let result = validate_boolean_output(action, &self.driver_id, camera_light)
            .and_then(|_| self.send_live_output(&action.commands, action.dwell_ms));
        self.finish_live(result)
            .with_context(|| format!("executing Boolean output {}", action.actuator_id))
    }

    fn send_live_output(&mut self, commands: &[String], dwell_ms: u32) -> Result<()> {
        ensure!(
            self.live_started,
            "begin live controller mode before actuation"
        );
        self.session.transport_mut().started = Instant::now();
        for command in commands {
            self.session.send(live_command_code(command)?)?;
        }
        std::thread::sleep(Duration::from_millis(u64::from(dwell_ms)));
        Ok(())
    }

    fn finish_live<T>(&mut self, result: Result<T>) -> Result<T> {
        if result.is_err() {
            self.session.invalidate();
        }
        result
    }

    pub fn read_actuator(&mut self, actuator: &ActuatorQuery) -> Result<ActuatorReport> {
        if actuator.source == ActuatorReadSource::Http {
            let result = (|| {
                if actuator.wait_for_motion {
                    self.wait_for_motion_completion()?;
                }
                let model = self.actuator_model(&actuator.actuator_id)?;
                let value = self
                    .http
                    .read(&model)
                    .with_context(|| format!("reading HTTP actuator {:?}", model.id))?;
                Ok(ActuatorReport {
                    actuator_id: actuator.actuator_id.clone(),
                    value: value.clone(),
                    controller_line: value,
                })
            })();
            return self.finish_live(result);
        }
        let result = (|| {
            ensure!(
                self.driver_id == actuator.driver_id,
                "actuator {} belongs to driver {}, this connection is for {}",
                actuator.actuator_id,
                actuator.driver_id,
                self.driver_id
            );
            if self.live_started {
                actuator.validate_live(&self.driver_id)?;
            }
            if actuator.wait_for_motion {
                self.wait_for_motion_completion()?;
            }
            self.session.transport_mut().started = Instant::now();
            let report = actuator.read(&mut self.session)?;
            if actuator.source == ActuatorReadSource::Thermistor {
                let model = self.actuator_model(&actuator.actuator_id)?;
                let raw = report.value.clone();
                let value = crate::routes::actuator_runtime::read_thermistor(&model, || {
                    Ok::<_, anyhow::Error>(raw.clone())
                })?;
                return Ok(ActuatorReport { value, ..report });
            }
            Ok(report)
        })();
        self.finish_live(result)
    }

    /// Send a preflighted actuator read with a `Value` argument and return
    /// the captured `Value` response string.
    pub fn read_actuator_value(
        &mut self,
        actuator: &ActuatorValueQuery,
        value: &str,
    ) -> Result<ActuatorReport> {
        let result = (|| {
            ensure!(
                self.driver_id == actuator.driver_id,
                "actuator {} belongs to driver {}, this connection is for {}",
                actuator.actuator_id,
                actuator.driver_id,
                self.driver_id
            );
            if self.live_started {
                actuator.validate_live(&self.driver_id)?;
            }
            if actuator.wait_for_motion {
                self.wait_for_motion_completion()?;
            }
            self.session.transport_mut().started = Instant::now();
            actuator.read(&mut self.session, value)
        })();
        self.finish_live(result)
    }

    /// Query the position on the already open stream.
    pub fn read_position(&mut self) -> Result<PositionReport> {
        self.session.transport_mut().started = Instant::now();
        let result = self.position.read(&mut self.session);
        if result.is_err() {
            self.session.invalidate();
        }
        result
    }

    /// Wait for confirmation of the controller's configured motion barrier.
    pub fn wait_for_motion_completion(&mut self) -> Result<()> {
        self.session.transport_mut().started = Instant::now();
        let result = self.completion.wait(&mut self.session);
        if result.is_err() {
            self.session.invalidate();
        }
        result.context("waiting for controller motion completion")
    }
}

impl LiveConfiguration {
    fn setup_home(&self) -> Result<&SetupHome> {
        self.setup_home
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error:#}"))
    }

    fn validate(&self, position: &PositionQuery, completion: &MotionCompletion) -> Result<()> {
        ensure!(
            self.ambiguous_command.is_none(),
            "ambiguous configured command for live execution: {}",
            self.ambiguous_command.unwrap_or_default()
        );
        ensure!(
            position.unit_mm == 1.0,
            "live execution requires millimeter units"
        );
        ensure!(
            self.startup.len() == 2
                && self
                    .startup
                    .iter()
                    .any(|line| line.eq_ignore_ascii_case("G21"))
                && self
                    .startup
                    .iter()
                    .any(|line| line.eq_ignore_ascii_case("G90")),
            "live execution requires CONNECT_COMMAND with only standalone G21 and G90"
        );
        ensure!(
            matches!(position.query.as_slice(), [line] if line.eq_ignore_ascii_case("M114")),
            "live execution requires a standalone M114 position query"
        );
        ensure!(
            matches!(completion.commands.as_slice(), [line] if line.eq_ignore_ascii_case("M400")),
            "live execution requires a standalone M400 motion barrier"
        );
        completion.validate()?;
        Ok(())
    }
}

impl SetupHome {
    fn load(machine: Element<'_, '_>, driver: &ReferenceDriver, driver_id: &str) -> Result<Self> {
        for kind in [
            DriverCommandType::HomeCommand,
            DriverCommandType::HomeCompleteRegex,
        ] {
            ensure!(
                global_command_count(driver, kind) <= 1,
                "ambiguous configured command for controller setup: {}",
                kind.as_str()
            );
        }
        let home = global_command_text(driver, DriverCommandType::HomeCommand)
            .context("missing configured HOME_COMMAND")?;
        let mut lines = home
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with(';'));
        let mut first = lines.next().context("empty configured HOME_COMMAND")?;
        if optional_home_acceleration(first) {
            first = lines
                .next()
                .context("missing configured G28 after acceleration setting")?;
        }
        ensure!(
            live_command_code(first)?.eq_ignore_ascii_case("G28") && lines.next().is_none(),
            "controller setup requires a standalone configured G28"
        );
        let completion = global_command_text(driver, DriverCommandType::HomeCompleteRegex)
            .map(|pattern| {
                ensure!(!pattern.is_empty(), "empty HOME_COMPLETE_REGEX");
                Regex::new(&format!(r"\A(?:{pattern})\z")).context("invalid HOME_COMPLETE_REGEX")
            })
            .transpose()?;
        let timeout = u64::try_from(driver.infinity_timeout_milliseconds)
            .context("invalid configured homing timeout")?;
        ensure!(timeout > 0, "configured homing timeout must be positive");

        let parsed_axes = ReferenceMachine::saved_axes(machine)?;
        let mut axes = Vec::new();
        for letter in ['X', 'Y', 'Z'] {
            let mut matching = parsed_axes.iter().filter(|model| {
                model.driver_id.as_deref() == Some(driver_id)
                    && model.letter.as_deref().and_then(single_letter) == Some(letter)
            });
            let model = matching
                .next()
                .with_context(|| format!("missing raw {letter} axis for setup home"))?;
            ensure!(
                matching.next().is_none(),
                "duplicate raw {letter} axis for setup home"
            );
            let expected_type = match letter {
                'X' => ModelAxisType::X,
                'Y' => ModelAxisType::Y,
                'Z' => ModelAxisType::Z,
                _ => unreachable!(),
            };
            ensure!(
                model.class_name.as_deref()
                    == Some("org.openpnp.machine.reference.axis.ReferenceControllerAxis")
                    && model.kind == ModelAxisKind::Controller
                    && model.axis_type == Some(expected_type),
                "setup home requires a raw Cartesian {letter} axis"
            );
            let coordinate = explicit_model_length(
                "home-coordinate",
                model.home_coordinate_syntax,
                model.home_coordinate,
            )?;
            let tolerance = if model.acceptable_tolerance_syntax.present {
                length_mm(model.acceptable_tolerance)?
            } else {
                0.01
            };
            ensure!(
                tolerance > 0.0,
                "invalid {letter} home coordinate tolerance"
            );
            let bound = |enabled: bool,
                         value: Length,
                         syntax: LengthSyntax,
                         name: &str|
             -> Result<Option<f64>> {
                if enabled {
                    explicit_model_length(name, syntax, value).map(Some)
                } else {
                    Ok(None)
                }
            };
            let soft_min = bound(
                model.soft_limit_low_enabled,
                model.soft_limit_low,
                model.soft_limit_low_syntax,
                "soft-limit-low",
            )?;
            let soft_max = bound(
                model.soft_limit_high_enabled,
                model.soft_limit_high,
                model.soft_limit_high_syntax,
                "soft-limit-high",
            )?;
            let (mut min, mut max) = (soft_min, soft_max);
            if letter == 'Z' {
                let safe_min = bound(
                    model.safe_zone_low_enabled,
                    model.safe_zone_low,
                    model.safe_zone_low_syntax,
                    "safe-zone-low",
                )?
                .context("setup home needs the configured lower raw Z safe-zone bound")?;
                let safe_max = bound(
                    model.safe_zone_high_enabled,
                    model.safe_zone_high,
                    model.safe_zone_high_syntax,
                    "safe-zone-high",
                )?
                .context("setup home needs the configured upper raw Z safe-zone bound")?;
                min = Some(soft_min.map_or(safe_min, |value| value.max(safe_min)));
                max = Some(soft_max.map_or(safe_max, |value| value.min(safe_max)));
            }
            let home = HomeAxis {
                id: model.id.clone(),
                letter,
                coordinate,
                tolerance: tolerance.min(0.05),
                min,
                max,
            };
            ensure!(
                home.in_bounds(coordinate),
                "configured home for raw {letter} is outside setup limits"
            );
            axes.push(home);
        }
        Ok(Self {
            completion,
            timeout: Duration::from_millis(timeout),
            axes,
        })
    }

    fn send(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<()> {
        let reply = session.send("G28")?;
        if let Some(pattern) = &self.completion {
            let mut response = reply.lines;
            response.push(reply.confirmation);
            matching_response(session, response, pattern)?
                .context("controller returned no matching home completion message")?;
        }
        Ok(())
    }

    fn verify(&self, report: &PositionReport) -> Result<()> {
        for axis in &self.axes {
            let mut matches = report
                .axes
                .iter()
                .filter(|reported| reported.axis_id == axis.id);
            let reported = matches
                .next()
                .with_context(|| format!("post-home report omitted raw {}", axis.letter))?;
            ensure!(
                matches.next().is_none()
                    && single_letter(&reported.letter) == Some(axis.letter)
                    && reported.unit == AxisUnit::Millimeters,
                "ambiguous post-home report for raw {}",
                axis.letter
            );
            ensure!(
                axis.in_bounds(reported.coordinate)
                    && (reported.coordinate - axis.coordinate).abs() <= axis.tolerance,
                "post-home raw {} reported {}, expected {} within setup limits",
                axis.letter,
                reported.coordinate,
                axis.coordinate
            );
        }
        Ok(())
    }
}

impl HomeAxis {
    fn in_bounds(&self, value: f64) -> bool {
        value.is_finite()
            && self.min.is_none_or(|min| value >= min)
            && self.max.is_none_or(|max| value <= max)
    }
}

fn optional_home_acceleration(line: &str) -> bool {
    let Some(expression) = line
        .strip_prefix('{')
        .and_then(|line| line.strip_suffix('}'))
    else {
        return false;
    };
    let expression = expression.split(';').next().unwrap_or_default().trim();
    let Some(precision) = expression
        .strip_prefix("Acceleration:M204 S%.")
        .and_then(|expression| expression.strip_suffix('f'))
    else {
        return false;
    };
    precision.parse::<u8>().is_ok_and(|places| places <= 12)
}

fn explicit_model_length(name: &str, syntax: LengthSyntax, value: Length) -> Result<f64> {
    syntax.require_explicit(name)?;
    length_mm(value)
}

fn length_mm(length: Length) -> Result<f64> {
    match length.units() {
        Some(_) => Ok(length.convert_to_units(LengthUnit::Millimeters)?.value()),
        None => Ok(length.value()),
    }
}

impl MotionCompletion {
    fn validate(&self) -> Result<Option<Regex>> {
        ensure!(
            !self.commands.is_empty(),
            "missing MOVE_TO_COMPLETE_COMMAND"
        );
        ensure!(
            self.commands
                .iter()
                .all(|line| !line.contains(['{', '}', '\0'])),
            "unresolved MOVE_TO_COMPLETE_COMMAND template"
        );
        self.pattern
            .as_ref()
            .map(|pattern| {
                ensure!(!pattern.is_empty(), "empty MOVE_TO_COMPLETE_REGEX");
                Regex::new(&format!(r"\A(?:{pattern})\z")).context("invalid MOVE_TO_COMPLETE_REGEX")
            })
            .transpose()
    }

    fn wait(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<()> {
        let pattern = self.validate()?;
        let response = exchange(session, &self.commands)?;
        if let Some(pattern) = pattern {
            matching_response(session, response, &pattern)?
                .context("controller returned no matching motion completion message")?;
        }
        Ok(())
    }
}

fn live_command_code(line: &str) -> Result<&str> {
    ensure!(
        !line.contains(['\n', '\r', '\0']),
        "expected one live controller command"
    );
    let code = line.split(';').next().unwrap_or_default().trim();
    ensure!(!code.is_empty(), "empty live controller command");
    Ok(code)
}

type GcodeWords = BTreeMap<char, f64>;

fn live_sensor_channel(line: &str) -> Result<((char, u16), f64)> {
    let (opcode, words) = live_words(line)?;
    let channel = match (opcode, words.len()) {
        (('M', 105 | 119), 0) => Some(0.0),
        (('M', 105), 1) => words.get(&'P').copied(),
        // The Compact machine config assigns its two vacuum reads to T1 and T2.
        (('M', 3427), 1) => words
            .get(&'T')
            .copied()
            .filter(|channel| matches!(channel, 1.0 | 2.0)),
        _ => None,
    };
    Ok((
        opcode,
        channel.context("unsupported sensor opcode or selector")?,
    ))
}

fn live_words(line: &str) -> Result<((char, u16), GcodeWords)> {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([a-zA-Z])([+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+))").unwrap());
    let code = live_command_code(line)?;
    let mut end = 0;
    let mut opcode = None;
    let mut words = BTreeMap::new();
    for captures in WORD.captures_iter(code) {
        let token = captures.get(0).expect("matched G-code word");
        ensure!(
            code[end..token.start()]
                .bytes()
                .all(|byte| matches!(byte, b' ' | b'\t')),
            "invalid word in live controller command {line:?}"
        );
        end = token.end();
        let letter = char::from(captures[1].as_bytes()[0].to_ascii_uppercase());
        let value = &captures[2];
        if opcode.is_none() {
            opcode = Some((
                letter,
                value.parse::<u16>().context("invalid G-code opcode")?,
            ));
        } else {
            let value = value.parse::<f64>().context("invalid G-code word value")?;
            ensure!(value.is_finite(), "non-finite G-code word {letter}");
            ensure!(
                words.insert(letter, value).is_none(),
                "duplicate G-code word {letter}"
            );
        }
    }
    ensure!(
        end == code.len(),
        "invalid live controller command {line:?}"
    );
    Ok((opcode.context("missing G-code opcode")?, words))
}

fn single_letter(letter: &str) -> Option<char> {
    match letter.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => Some(char::from(letter.to_ascii_uppercase())),
        _ => None,
    }
}

fn validated_pre_move_commands(movement: &DriverMove) -> Result<Vec<&str>> {
    let mut commands = Vec::with_capacity(movement.pre_move_commands.len());
    for line in &movement.pre_move_commands {
        ensure!(
            !line.contains(['\n', '\r', '\0']),
            "pre-move requires one controller command per line"
        );
        let code = live_command_code(line)?;
        ensure!(
            !code.contains(['{', '}', '¿']),
            "unresolved pre-move controller command variable"
        );
        live_words(code).context("invalid pre-move controller command")?;
        commands.push(code);
    }
    Ok(commands)
}

fn live_move_words(movement: &DriverMove) -> Result<(&str, GcodeWords, f64)> {
    let [line] = movement.commands.as_slice() else {
        bail!("live move requires one linear controller command");
    };
    let (opcode, mut words) = live_words(line)?;
    ensure!(
        matches!(opcode, ('G', 0) | ('G', 1)),
        "unsupported live move command {line:?}"
    );
    let feed = words
        .remove(&'F')
        .filter(|feed| *feed > 0.0)
        .context("live move requires a positive feed rate")?;
    ensure!(
        !words.is_empty(),
        "live move must address at least one axis"
    );
    ensure!(
        words.keys().all(|letter| "XYZABCUVWE".contains(*letter)),
        "live move contains a non-axis address"
    );
    Ok((live_command_code(line)?, words, feed))
}

pub(crate) fn validate_live_sneak_up(movement: &DriverMove, feed_limit: f64) -> Result<()> {
    let (line, _, feed) = live_move_words(movement)?;
    let (opcode, _) = live_words(line)?;
    ensure!(
        opcode == ('G', 1),
        "backlash sneak-up requires G1 to honor its feed rate"
    );
    ensure!(
        feed <= feed_limit + 1e-8,
        "rendered sneak-up exceeds its configured feed"
    );
    Ok(())
}

/// Verify that the rendered move only changes the exact preflighted raw axes.
pub(crate) fn validate_live_move_axes(
    movement: &DriverMove,
    axes: &[AxisCoordinate],
) -> Result<()> {
    rendered_live_axis_values(movement, axes, 1e-8).map(|_| ())
}

pub(crate) fn rendered_live_axis_values(
    movement: &DriverMove,
    axes: &[AxisCoordinate],
    tolerance: f64,
) -> Result<Vec<f64>> {
    let (_, words, _) = live_move_words(movement)?;
    verify_axis_words(movement, axes, tolerance, words)
}

fn verify_axis_words(
    movement: &DriverMove,
    axes: &[AxisCoordinate],
    tolerance: f64,
    mut words: GcodeWords,
) -> Result<Vec<f64>> {
    let mut rendered = Vec::with_capacity(axes.len());
    for axis in axes {
        ensure!(
            axis.driver_id.as_deref() == Some(movement.driver_id.as_str()),
            "axis {} is not bound to move driver {}",
            axis.id,
            movement.driver_id
        );
        let letter = axis
            .letter
            .as_deref()
            .and_then(single_letter)
            .with_context(|| format!("invalid G-code letter for axis {}", axis.id))?;
        let value = words
            .remove(&letter)
            .with_context(|| format!("live move omits planned axis {letter}"))?;
        ensure!(
            (value - axis.coordinate).abs() <= tolerance,
            "live move changes planned axis {letter} from {} to {value}",
            axis.coordinate
        );
        rendered.push(value);
    }
    ensure!(
        words.is_empty(),
        "live move contains unplanned controller axes {words:?}"
    );
    Ok(rendered)
}

/// Preflight the supported non-motion Boolean output commands.
pub(crate) fn validate_live_boolean(action: &BooleanActuation, driver_id: &str) -> Result<()> {
    validate_boolean_output(action, driver_id, false)
}

pub(crate) fn validate_camera_light(action: &BooleanActuation, driver_id: &str) -> Result<()> {
    validate_boolean_output(action, driver_id, true)
}

fn validate_boolean_output(
    action: &BooleanActuation,
    driver_id: &str,
    camera_light: bool,
) -> Result<()> {
    if action.driver_id.is_empty() {
        ensure!(
            action.commands.is_empty(),
            "driverless Boolean actuator {} has unexpected output commands",
            action.actuator_id
        );
        return Ok(());
    }
    ensure!(
        action.driver_id == driver_id,
        "actuator {} belongs to driver {}, not {driver_id}",
        action.actuator_id,
        action.driver_id
    );
    ensure!(
        !action.commands.is_empty(),
        "actuator {} has no output command",
        action.actuator_id
    );
    for line in &action.commands {
        let (opcode, words) = live_words(line)?;
        let valid = match opcode {
            ('M', 8 | 9) => words.is_empty(),
            ('M', 42) => words.len() == 2 && words.contains_key(&'P') && words.contains_key(&'S'),
            ('M', 150) if camera_light => {
                !words.is_empty()
                    && words.iter().all(|(letter, value)| {
                        value.fract() == 0.0
                            && match letter {
                                'S' => (0.0..=1.0).contains(value),
                                'P' | 'R' | 'U' | 'B' | 'W' => (0.0..=255.0).contains(value),
                                _ => false,
                            }
                    })
            }
            ('M', 106) => words.keys().all(|letter| matches!(letter, 'P' | 'S')),
            ('M', 107) => words.keys().all(|letter| *letter == 'P'),
            _ => false,
        };
        ensure!(
            valid,
            "unsupported live Boolean output {line:?} for actuator {}",
            action.actuator_id
        );
    }
    Ok(())
}

/// Qualify numeric feeder output as bounded, non-motion controller commands.
pub(crate) fn validate_live_numeric(action: &NumericActuation, driver_id: &str) -> Result<()> {
    if action.driver_id.is_empty() {
        ensure!(
            action.commands.is_empty(),
            "driverless numeric actuator {} has unexpected output commands",
            action.actuator_id
        );
        return Ok(());
    }
    ensure!(
        action.driver_id == driver_id && !action.commands.is_empty(),
        "numeric feeder actuator {} has no output on driver {driver_id}",
        action.actuator_id
    );
    for line in &action.commands {
        let (opcode, words) = live_words(line)?;
        let valid_address =
            |address: &f64| (0.0..=f64::from(i32::MAX)).contains(address) && address.fract() == 0.0;
        let valid_level = |level: &f64| (0.0..=255.0).contains(level);
        let valid = match opcode {
            ('M', 42) => {
                words.len() == 2
                    && words.get(&'P').is_some_and(valid_address)
                    && words.get(&'S').is_some_and(valid_level)
            }
            ('M', 106) => {
                words.keys().all(|word| matches!(word, 'P' | 'S'))
                    && words.get(&'P').is_none_or(valid_address)
                    && words.get(&'S').is_some_and(valid_level)
            }
            _ => false,
        };
        ensure!(
            valid,
            "unsupported live numeric output {line:?} for actuator {}",
            action.actuator_id
        );
    }
    Ok(())
}

/// Qualify String feeder output as one bounded, non-motion controller command.
///
/// String actuators can render opaque device-specific M-codes such as
/// `M603 A1 8`, so live execution cannot use the numeric output whitelist.
/// Accept single-line printable M-codes, validate known output M-codes with
/// their bounded arguments, and reject motion, homing, program control,
/// queries, configuration changes, waits, and resets.
pub(crate) fn validate_live_string(action: &StringActuation, driver_id: &str) -> Result<()> {
    if action.driver_id.is_empty() {
        ensure!(
            action.commands.is_empty(),
            "driverless String actuator {} has unexpected output commands",
            action.actuator_id
        );
        return Ok(());
    }
    ensure!(
        action.driver_id == driver_id && !action.commands.is_empty(),
        "string feeder actuator {} has no output on driver {driver_id}",
        action.actuator_id
    );
    for line in &action.commands {
        validate_live_string_command(line).with_context(|| {
            format!(
                "unsupported live String output {line:?} for actuator {}",
                action.actuator_id
            )
        })?;
    }
    Ok(())
}

fn live_string_opcode(line: &str) -> Result<u16> {
    let code = live_command_code(line)?;
    ensure!(
        code.bytes()
            .all(|byte| byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t')),
        "live String output must be printable ASCII"
    );
    ensure!(
        !code.contains(['{', '}', '¿']),
        "unresolved live String output variable"
    );
    let bytes = code.as_bytes();
    ensure!(
        bytes
            .first()
            .is_some_and(|byte| byte.eq_ignore_ascii_case(&b'M')),
        "live String output must start with an M-code"
    );
    let digits = bytes
        .iter()
        .skip(1)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    ensure!(digits > 0, "live String output has no M-code number");
    let end = digits + 1;
    ensure!(
        end == bytes.len() || bytes[end].is_ascii_whitespace(),
        "invalid live String M-code"
    );
    code[1..end]
        .parse::<u16>()
        .context("invalid live String M-code")
}

fn validate_live_string_command(line: &str) -> Result<()> {
    let opcode = live_string_opcode(line)?;
    let valid_address =
        |address: &f64| (0.0..=f64::from(i32::MAX)).contains(address) && address.fract() == 0.0;
    let valid_level = |level: &f64| (0.0..=255.0).contains(level);
    let valid = match opcode {
        8 | 9 => {
            let (_, words) = live_words(line)?;
            words.is_empty()
        }
        42 => {
            let (_, words) = live_words(line)?;
            words.len() == 2
                && words.get(&'P').is_some_and(valid_address)
                && words.get(&'S').is_some_and(valid_level)
        }
        106 => {
            let (_, words) = live_words(line)?;
            words.keys().all(|word| matches!(word, 'P' | 'S'))
                && words.get(&'P').is_none_or(valid_address)
                && words.get(&'S').is_some_and(valid_level)
        }
        107 => {
            let (_, words) = live_words(line)?;
            words.keys().all(|word| matches!(word, 'P'))
        }
        150 => {
            let (_, words) = live_words(line)?;
            !words.is_empty()
                && words.iter().all(|(letter, value)| {
                    value.fract() == 0.0
                        && match letter {
                            'S' => (0.0..=1.0).contains(value),
                            'P' | 'R' | 'U' | 'B' | 'W' => (0.0..=255.0).contains(value),
                            _ => false,
                        }
                })
        }
        _ => !matches!(
            opcode,
            0..=5
                | 17
                | 18
                | 24
                | 25
                | 30
                | 60
                | 82..=84
                | 92
                | 98
                | 99
                | 105
                | 112
                | 114
                | 115
                | 119
                | 201..=209
                | 400
                | 500..=503
                | 540
                | 600
                | 999
        ),
    };
    ensure!(valid, "unsupported live String M-code M{opcode}");
    Ok(())
}

pub(crate) fn live_output_channel(line: &str) -> Result<(u16, u64)> {
    let ((_, opcode), words) = live_words(line)?;
    let group = match opcode {
        9 => 8,
        107 => 106,
        _ => opcode,
    };
    let address = words.get(&'P').copied().unwrap_or_default();
    Ok((group, if address == 0.0 { 0 } else { address.to_bits() }))
}

pub(crate) fn live_string_output_channel(line: &str) -> Result<(u16, u64)> {
    if let Ok(channel) = live_output_channel(line) {
        return Ok(channel);
    }
    Ok((live_string_opcode(line)?, 0))
}

/// Find common output addresses between two preflighted Boolean valves or pumps.
pub(crate) fn shares_live_boolean_output(
    actions: &[BooleanActuation; 2],
    other: &[BooleanActuation; 2],
) -> Result<bool> {
    if actions[0].driver_id != other[0].driver_id {
        return Ok(false);
    }
    let channels = actions
        .iter()
        .flat_map(|action| &action.commands)
        .map(|line| live_output_channel(line))
        .collect::<Result<Vec<_>>>()?;
    for line in other.iter().flat_map(|action| &action.commands) {
        if channels.contains(&live_output_channel(line)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl PositionQuery {
    fn read(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<PositionReport> {
        let response = exchange(session, &self.query)?;
        let controller_line = matching_response(session, response, &self.parser)?
            .context("controller returned no matching position report")?;
        let capture = self
            .parser
            .captures(&controller_line)
            .expect("matched position report");
        let matches = self
            .axes
            .iter()
            .map(|axis| capture.name(&axis.variable).map(|value| value.as_str()))
            .collect::<Vec<_>>();
        let axes = self
            .axes
            .iter()
            .zip(matches)
            .filter_map(|(axis, value)| value.map(|value| (axis, value)))
            .map(|(axis, value)| {
                let coordinate = value
                    .parse::<f64>()
                    .context("invalid reported axis value")?;
                let coordinate = match axis.unit {
                    AxisUnit::Millimeters => coordinate * self.unit_mm,
                    AxisUnit::Degrees => coordinate,
                };
                ensure!(
                    coordinate.is_finite(),
                    "non-finite position report on {}",
                    axis.letter
                );
                Ok(ReportedAxis {
                    axis_id: axis.id.clone(),
                    letter: axis.letter.clone(),
                    unit: axis.unit,
                    coordinate,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !axes.is_empty(),
            "no configured axes were present in the controller report"
        );
        Ok(PositionReport {
            axes,
            controller_line,
        })
    }
}

fn exchange(
    session: &mut CommandSession<DeadlineTransport>,
    commands: &[String],
) -> Result<Vec<String>> {
    let mut response = Vec::new();
    for line in commands {
        let reply = session.send(line)?;
        response.extend(reply.lines);
        response.push(reply.confirmation);
    }
    Ok(response)
}

fn matching_response(
    session: &mut CommandSession<DeadlineTransport>,
    response: Vec<String>,
    pattern: &Regex,
) -> Result<Option<String>> {
    if let Some(line) = response
        .into_iter()
        .rev()
        .find(|line| pattern.is_match(line))
    {
        return Ok(Some(line));
    }
    // Position and completion messages may follow the command acknowledgment.
    for _ in 0..1024 {
        let line = session.receive()?;
        if pattern.is_match(&line) {
            return Ok(Some(line));
        }
    }
    Ok(None)
}

fn command_lines(value: &str) -> Vec<String> {
    value
        .lines()
        .map(|line| line.split(';').next().unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn global_command(driver: &ReferenceDriver, kind: DriverCommandType) -> Option<&DriverCommand> {
    driver.commands.iter().find(|command| {
        command.command_type == kind
            && matches!(command.head_mountable_id.as_deref(), None | Some("*"))
    })
}

fn global_command_count(driver: &ReferenceDriver, kind: DriverCommandType) -> usize {
    driver
        .commands
        .iter()
        .filter(|command| {
            command.command_type == kind
                && matches!(command.head_mountable_id.as_deref(), None | Some("*"))
        })
        .count()
}

fn global_command_text(driver: &ReferenceDriver, kind: DriverCommandType) -> Option<String> {
    global_command(driver, kind).map(DriverCommand::text)
}

impl SerialSettings {
    fn open(&self, override_port: Option<&str>, timeout: Duration) -> Result<Box<dyn SerialPort>> {
        let port = override_port.unwrap_or(&self.port);
        let mut serial = serialport::new(port, self.baud)
            .timeout(timeout)
            .data_bits(self.data_bits)
            .flow_control(self.flow_control)
            .parity(self.parity)
            .stop_bits(self.stop_bits)
            .dtr_on_open(self.dtr)
            .open()
            .with_context(|| format!("opening serial port {port}"))?;
        if self.flow_control != FlowControl::Hardware {
            serial
                .write_request_to_send(self.rts)
                .context("setting serial RTS")?;
        }
        Ok(serial)
    }
}

fn try_connect(address: &SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    let socket = TcpStream::connect_timeout(address, timeout)?;
    socket.set_nodelay(true)?;
    Ok(socket)
}

enum Wire {
    Tcp(TcpStream),
    Serial(Box<dyn SerialPort>),
    Null(NullController),
}

/// In-process controller used for saved `NullDriver` configuration. It tracks
/// logical axis positions and actuator outputs and acknowledges the synthesized
/// G-code commands without a serial or TCP transport.
struct NullController {
    axes: Vec<String>,
    positions: BTreeMap<String, f64>,
    input: Vec<u8>,
    output: VecDeque<u8>,
    outputs: BTreeMap<(u16, u64), f64>,
}

impl NullController {
    fn new(axes: &[ReportAxis]) -> Self {
        let mut letters = Vec::new();
        let mut positions = BTreeMap::new();
        for axis in axes {
            if positions.insert(axis.letter.clone(), 0.0).is_none() {
                letters.push(axis.letter.clone());
            }
        }
        Self {
            axes: letters,
            positions,
            input: Vec::new(),
            output: VecDeque::new(),
            outputs: BTreeMap::new(),
        }
    }

    fn respond(&mut self, text: &str) {
        self.output.extend(text.as_bytes());
    }

    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;
        while read < buffer.len() {
            let Some(byte) = self.output.pop_front() else {
                break;
            };
            buffer[read] = byte;
            read += 1;
        }
        Ok(read)
    }

    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.input.extend_from_slice(buffer);
        while let Some(index) = self
            .input
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'))
        {
            let line: Vec<u8> = self.input.drain(..=index).collect();
            let line = String::from_utf8_lossy(&line[..index]).trim().to_owned();
            if !line.is_empty() {
                self.handle(&line);
            }
        }
        Ok(buffer.len())
    }

    fn channel(words: &BTreeMap<char, f64>) -> u64 {
        let address = words.get(&'P').copied().unwrap_or(0.0);
        if address == 0.0 { 0 } else { address.to_bits() }
    }

    fn handle(&mut self, line: &str) {
        let code = line.split(';').next().unwrap_or_default().trim();
        match live_words(code) {
            Ok((('M', 114), _)) => {
                let report = self
                    .axes
                    .iter()
                    .map(|letter| {
                        format!(
                            "{letter}:{:.4}",
                            self.positions.get(letter).copied().unwrap_or(0.0)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                self.respond(&format!("ok\n{report}\n"));
            }
            Ok((('G', 0 | 1), words)) => {
                for (letter, value) in words {
                    if letter != 'F' {
                        if let Some(position) = self.positions.get_mut(&letter.to_string()) {
                            *position = value;
                        }
                    }
                }
                self.respond("ok\n");
            }
            Ok((('M', 42), words)) => {
                if let Some(level) = words.get(&'S').copied() {
                    self.outputs.insert((42, Self::channel(&words)), level);
                }
                self.respond("ok\n");
            }
            Ok((('M', 106), words)) => {
                if let Some(level) = words.get(&'S').copied() {
                    self.outputs.insert((106, Self::channel(&words)), level);
                }
                self.respond("ok\n");
            }
            Ok((('M', 107), words)) => {
                self.outputs.insert((106, Self::channel(&words)), 0.0);
                self.respond("ok\n");
            }
            Ok((('M', 8), _)) => {
                self.outputs.insert((8, 0), 1.0);
                self.respond("ok\n");
            }
            Ok((('M', 9), _)) => {
                self.outputs.insert((8, 0), 0.0);
                self.respond("ok\n");
            }
            Ok((('M', 105), _)) => {
                let vacuum = if self
                    .outputs
                    .values()
                    .any(|level| *level > 0.0 && *level <= 1.0)
                {
                    50
                } else {
                    10
                };
                self.respond(&format!("ok\nvacuum: {vacuum}\n"));
            }
            _ => self.respond("ok\n"),
        }
    }
}

struct DeadlineTransport {
    wire: Wire,
    started: Instant,
    budget: Duration,
}

impl DeadlineTransport {
    fn remaining(&self) -> io::Result<Duration> {
        self.budget
            .checked_sub(self.started.elapsed())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "controller position query timed out",
                )
            })
    }
}

impl Read for DeadlineTransport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let remaining = self.remaining()?;
        match &mut self.wire {
            Wire::Tcp(socket) => {
                socket.set_read_timeout(Some(remaining))?;
                socket.read(buffer)
            }
            Wire::Serial(port) => {
                port.set_timeout(remaining)?;
                port.read(buffer)
            }
            Wire::Null(controller) => controller.read(buffer),
        }
    }
}

impl Write for DeadlineTransport {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let remaining = self.remaining()?;
        match &mut self.wire {
            Wire::Tcp(socket) => {
                socket.set_write_timeout(Some(remaining))?;
                socket.write(buffer)
            }
            Wire::Serial(port) => {
                port.set_timeout(remaining)?;
                port.write(buffer)
            }
            Wire::Null(controller) => controller.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.wire {
            Wire::Tcp(socket) => socket.flush(),
            // Write completion is timed by the serial transport; do not drain an unresponsive port.
            Wire::Serial(_) => Ok(()),
            Wire::Null(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod illumination_tests {
    use super::*;

    #[test]
    fn compact_vacuum_queries_use_distinct_read_only_selectors() {
        let left = live_sensor_channel("M3427 T1").unwrap();
        let right = live_sensor_channel("M3427 T2").unwrap();
        assert_ne!(left, right);
        for rejected in ["M3427", "M3427 T0", "M3427 T3", "M3427 P1", "M3427 T1 S1"] {
            assert!(live_sensor_channel(rejected).is_err(), "{rejected}");
        }
    }

    #[test]
    fn live_string_output_allows_opaque_mcodes_and_rejects_unsafe_commands() {
        let action = |commands: Vec<String>| StringActuation {
            actuator_id: "rapid".into(),
            driver_id: "D".into(),
            value: "A1 8".into(),
            commands,
        };
        for command in [
            "M603 A1 8",
            "m603 A1 8",
            "M8 ; feeder on",
            "M42 P3 S1.50",
            "M106 P0 S255",
            "M107 P1",
            "M150 S1 P192 R255",
        ] {
            assert!(
                validate_live_string(&action(vec![command.into()]), "D").is_ok(),
                "{command}"
            );
        }
        assert!(validate_live_string(&action(vec!["M603 A1 8".into()]), "other").is_err());
        assert!(validate_live_string(&action(Vec::new()), "D").is_err());
        for command in [
            "",
            "RAPID A1 8",
            "G1 X1",
            "G28",
            "M0",
            "M105",
            "M112",
            "M114",
            "M400",
            "M500",
            "M999",
            "M603 {StringValue}",
            "M603 A1\nG1 X1",
            "M42 P1 X5",
            "M42 P1 S300",
            "M603 A1 ; comment\nG1 X1",
        ] {
            assert!(
                validate_live_string(&action(vec![command.into()]), "D").is_err(),
                "{command:?}"
            );
        }
        assert_eq!(live_string_output_channel("M603 A1 8").unwrap(), (603, 0));
        assert_eq!(
            live_string_output_channel("M42 P3 S1").unwrap(),
            live_output_channel("M42 P3 S1").unwrap()
        );
    }

    #[test]
    fn rgb_output_requires_camera_context_and_valid_parameters() {
        let mut action = BooleanActuation {
            actuator_id: "camera-light".into(),
            driver_id: "D".into(),
            commands: vec!["M150 S1 P192 R255 U255 B192".into()],
            on: true,
            dwell_ms: 0,
        };
        assert!(validate_camera_light(&action, "D").is_ok());
        assert!(validate_camera_light(&action, "other").is_err());
        assert!(validate_live_boolean(&action, "D").is_err());
        for command in ["M150 S1 P256", "M150 S2 P0", "M150 S1 P192 G28"] {
            action.commands[0] = command.into();
            assert!(validate_camera_light(&action, "D").is_err());
        }
    }
}
