//! Explicit serial or TCP connections to a configured OpenPnP G-code controller.

use std::{
    fs,
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    ops::Range,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use roxmltree::Document;
use serde::Serialize;
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::{
    gcode::{CommandSession, GcodeConfiguration, LineEnding, ResponsePatterns},
    motion::AxisUnit,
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
}

/// A preflighted parameterless read for an existing reference actuator.
pub struct ActuatorQuery {
    driver_id: String,
    actuator_id: String,
    commands: Vec<String>,
    pattern: Regex,
    wait_for_motion: bool,
}

impl ActuatorQuery {
    pub fn load(machine_xml: &Path, actuator_id: &str) -> Result<Self> {
        let (driver_id, name, index, wait_for_motion) = xml::read(
            machine_xml,
            "openpnp-machine",
            |root| {
                let machine = xml::child(root, "machine").context("missing <machine> element")?;
                let mut candidates = std::iter::once(machine)
                    .chain(xml::elements(machine, "heads"))
                    .flat_map(|owner| xml::elements(owner, "actuators"))
                    .filter(|actuator| actuator.attribute("id") == Some(actuator_id));
                let actuator = candidates
                    .next()
                    .with_context(|| format!("unknown actuator {actuator_id:?}"))?;
                ensure!(
                    candidates.next().is_none(),
                    "duplicate actuator {actuator_id:?}"
                );
                ensure!(
                    actuator.attribute("class")
                        == Some("org.openpnp.machine.reference.ReferenceActuator"),
                    "unsupported actuator class for {actuator_id:?}"
                );
                let driver_id = xml::required(actuator, "driver-id")?.to_owned();
                let wait_for_motion = xml::bool_attr(actuator, "coordinated-before-read", true)?;
                if wait_for_motion {
                    ensure!(
                        xml::elements(machine, "axes")
                            .filter_map(|axis| axis.attribute("driver-id"))
                            .all(|id| id == driver_id),
                        "actuator {actuator_id:?} requires motion coordination across multiple drivers"
                    );
                }
                let name = actuator.attribute("name").unwrap_or(actuator_id).to_owned();
                let index = actuator
                    .attribute("index")
                    .unwrap_or("0")
                    .parse()
                    .context("invalid actuator index")?;
                Ok((driver_id, name, index, wait_for_motion))
            },
        )?;
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (commands, pattern) = gcode
            .actuator_read(&driver_id, actuator_id, &name, index)
            .with_context(|| format!("actuator {actuator_id:?} on driver {driver_id:?}"))?;
        Ok(Self {
            driver_id,
            actuator_id: actuator_id.to_owned(),
            commands,
            pattern,
            wait_for_motion,
        })
    }

    pub fn driver_id(&self) -> &str {
        &self.driver_id
    }

    fn read(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<ActuatorReport> {
        let response = exchange(session, &self.commands)?;
        let controller_line = matching_response(session, response, &self.pattern)?
            .context("controller returned no matching actuator response")?;
        let value = self
            .pattern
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
    validate_connection(driver)?;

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
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "expected <openpnp-machine>"
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let mut drivers = xml::elements(machine, "drivers")
        .filter(|driver| driver.attribute("id") == Some(driver_id));
    let driver = drivers
        .next()
        .with_context(|| format!("unknown driver {driver_id:?}"))?;
    ensure!(drivers.next().is_none(), "duplicate driver {driver_id:?}");
    let class = driver
        .attribute("class")
        .and_then(|name| name.rsplit('.').next());
    ensure!(
        matches!(class, Some("GcodeDriver" | "GcodeAsyncDriver")),
        "unsupported controller class {class:?}"
    );
    Ok((machine, driver))
}

fn validate_connection(driver: Element<'_, '_>) -> Result<(ConnectionSettings, LineEnding)> {
    let section = xml::required(driver, "communications")?;
    let connection =
        xml::child(driver, section).context("missing configured controller connection")?;
    let settings = match section {
        "serial" => ConnectionSettings::Serial(SerialSettings::parse(connection)?),
        "tcp" => ConnectionSettings::Tcp {
            host: xml::required(connection, "ip-address")?.into(),
            port: xml::required(connection, "port")?
                .parse()
                .context("invalid controller TCP port")?,
        },
        kind => bail!("unsupported controller connection {kind:?}"),
    };
    let ending = match connection.attribute("line-ending-type").unwrap_or("LF") {
        "LF" => LineEnding::Lf,
        "CR" => LineEnding::Cr,
        "CRLF" => LineEnding::CrLf,
        kind => bail!("unsupported controller line ending {kind:?}"),
    };
    Ok((settings, ending))
}

impl ControllerQuery {
    /// Load the saved connection and position query for a specific G-code driver.
    pub fn load(machine_xml: impl AsRef<Path>, driver_id: &str) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let (machine, driver) = gcode_driver(root, driver_id)?;
            let (settings, line_ending) = validate_connection(driver)?;
            let milliseconds = driver
                .attribute("timeout-milliseconds")
                .unwrap_or("5000")
                .parse::<u64>()
                .context("invalid controller timeout")?;
            ensure!(milliseconds != 0, "controller timeout must be positive");

            let confirm = command(driver, "COMMAND_CONFIRM_REGEX")
                .context("missing controller confirmation pattern")?;
            let error = command(driver, "COMMAND_ERROR_REGEX");
            let patterns = ResponsePatterns::new(&confirm, error.as_deref())?;
            let query = command(driver, "GET_POSITION_COMMAND")
                .context("missing controller position query")?;
            let query = command_lines(&query);
            ensure!(!query.is_empty(), "controller position query is empty");
            let pattern = command(driver, "POSITION_REPORT_REGEX")
                .context("missing controller position report pattern")?;
            let parser = Regex::new(&format!(r"\A(?:{pattern})\z"))
                .context("invalid controller position report pattern")?;

            let letters = xml::bool_attr(driver, "using-letter-variables", true)?;
            let axes = xml::elements(machine, "axes")
                .filter(|axis| axis.attribute("driver-id") == Some(driver_id))
                .map(|axis| {
                    let letter = xml::required(axis, "letter")?;
                    let axis_type = xml::required(axis, "type")?;
                    let unit = if axis_type == "Rotation" {
                        AxisUnit::Degrees
                    } else {
                        AxisUnit::Millimeters
                    };
                    Ok(ReportAxis {
                        id: xml::required(axis, "id")?.into(),
                        variable: if letters { letter } else { axis_type }.into(),
                        letter: letter.into(),
                        unit,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            ensure!(!axes.is_empty(), "driver has no configured controller axes");
            Ok(Self {
                driver_id: driver_id.to_owned(),
                connection: settings,
                timeout: Duration::from_millis(milliseconds),
                serial_startup_delay: Duration::from_millis(
                    driver
                        .attribute("connect-wait-time-milliseconds")
                        .unwrap_or("3000")
                        .parse()
                        .context("invalid controller startup delay")?,
                ),
                line_ending,
                patterns,
                position: PositionQuery {
                    query,
                    parser,
                    axes,
                    unit_mm: xml::mm_per_unit(driver.attribute("units").unwrap_or("Millimeters"))?,
                },
                completion: MotionCompletion {
                    commands: command(driver, "MOVE_TO_COMPLETE_COMMAND")
                        .map(|value| command_lines(&value))
                        .unwrap_or_default(),
                    pattern: command(driver, "MOVE_TO_COMPLETE_REGEX"),
                },
            })
        })
    }

    /// Open the configured connection and send only its position query.
    pub fn read_position(self, serial_override: Option<&str>) -> Result<PositionReport> {
        self.connect(serial_override)?.read_position()
    }

    /// Open the configured connection without sending any G-code.
    pub fn connect(self, serial_override: Option<&str>) -> Result<ConnectedController> {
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
                ensure!(
                    serial_override.is_none(),
                    "serial port override applies only to serial drivers"
                );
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
        })
    }
}

impl ConnectedController {
    pub fn read_actuator(&mut self, actuator: &ActuatorQuery) -> Result<ActuatorReport> {
        ensure!(
            self.driver_id == actuator.driver_id,
            "actuator {} belongs to driver {}, this connection is for {}",
            actuator.actuator_id,
            actuator.driver_id,
            self.driver_id
        );
        if actuator.wait_for_motion {
            self.wait_for_motion_completion()?;
        }
        self.session.transport_mut().started = Instant::now();
        let result = actuator.read(&mut self.session);
        if result.is_err() {
            self.session.invalidate();
        }
        result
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

impl MotionCompletion {
    fn wait(&self, session: &mut CommandSession<DeadlineTransport>) -> Result<()> {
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
        let pattern = self
            .pattern
            .as_ref()
            .map(|pattern| {
                ensure!(!pattern.is_empty(), "empty MOVE_TO_COMPLETE_REGEX");
                Regex::new(&format!(r"\A(?:{pattern})\z")).context("invalid MOVE_TO_COMPLETE_REGEX")
            })
            .transpose()?;
        let response = exchange(session, &self.commands)?;
        if let Some(pattern) = pattern {
            matching_response(session, response, &pattern)?
                .context("controller returned no matching motion completion message")?;
        }
        Ok(())
    }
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

fn command(driver: Element<'_, '_>, kind: &str) -> Option<String> {
    let get = driver.children().find(|node| {
        node.has_tag_name("command")
            && node.attribute("type") == Some(kind)
            && matches!(node.attribute("head-mountable-id"), None | Some("*"))
    })?;
    Some(
        get.children()
            .filter(|node| node.has_tag_name("text"))
            .filter_map(|node| node.text())
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

impl SerialSettings {
    fn parse(node: Element<'_, '_>) -> Result<Self> {
        let baud = node
            .attribute("baud")
            .unwrap_or("115200")
            .parse()
            .context("invalid baud rate")?;
        ensure!(baud > 0, "baud rate must be positive");
        Ok(Self {
            port: node.attribute("port-name").unwrap_or_default().into(),
            baud,
            flow_control: match node.attribute("flow-control").unwrap_or("Off") {
                "Off" => FlowControl::None,
                "RtsCts" => FlowControl::Hardware,
                "XonXoff" => FlowControl::Software,
                value => bail!("unsupported serial flow control {value:?}"),
            },
            data_bits: match node.attribute("data-bits").unwrap_or("Eight") {
                "Five" => DataBits::Five,
                "Six" => DataBits::Six,
                "Seven" => DataBits::Seven,
                "Eight" => DataBits::Eight,
                value => bail!("unsupported serial data bits {value:?}"),
            },
            parity: match node.attribute("parity").unwrap_or("None") {
                "None" => Parity::None,
                "Odd" => Parity::Odd,
                "Even" => Parity::Even,
                value => bail!("unsupported serial parity {value:?}"),
            },
            stop_bits: match node.attribute("stop-bits").unwrap_or("One") {
                "One" => StopBits::One,
                "Two" => StopBits::Two,
                value => bail!("unsupported serial stop bits {value:?}"),
            },
            dtr: xml::bool_attr(node, "set-dtr", false)?,
            rts: xml::bool_attr(node, "set-rts", false)?,
        })
    }

    fn open(&self, override_port: Option<&str>, timeout: Duration) -> Result<Box<dyn SerialPort>> {
        let port = override_port.unwrap_or(&self.port);
        ensure!(!port.is_empty(), "no serial port configured");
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
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.wire {
            Wire::Tcp(socket) => socket.flush(),
            // Write completion is timed by the serial transport; do not drain an unresponsive port.
            Wire::Serial(_) => Ok(()),
        }
    }
}
