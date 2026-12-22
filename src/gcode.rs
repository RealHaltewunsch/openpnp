//! G-code move templates and confirmed command exchange.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::Serialize;

use crate::{
    model::{
        ActuatorValueType, AxisKind as ModelAxisKind, ReferenceActuator, ReferenceAxis,
        ReferenceDriver, ReferenceNozzle,
    },
    motion::{AxisCoordinate, AxisType, AxisUnit},
    xml::{self, Element},
};

#[derive(Debug)]
pub struct GcodeConfiguration {
    drivers: BTreeMap<String, Driver>,
    nozzles: HashMap<String, String>,
}

#[derive(Debug)]
struct Driver {
    unit_mm: f64,
    using_letter_variables: bool,
    supporting_pre_move: bool,
    pre_move_commands: HashMap<String, AxisPreMove>,
    max_feed_rate: f64,
    remove_comments: bool,
    commands: Vec<Command>,
}

#[derive(Debug)]
struct AxisPreMove {
    command: String,
    resolution: f64,
}

#[derive(Debug)]
struct Command {
    kind: String,
    mount_id: Option<String>,
    lines: Vec<String>,
}

#[derive(Debug)]
struct RenderedMove {
    commands: Vec<String>,
    pre_move_commands: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DriverMove {
    pub driver_id: String,
    pub commands: Vec<String>,
    /// Commands to send, in order, immediately before the main move command.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pre_move_commands: Vec<String>,
}

impl GcodeConfiguration {
    pub fn load(machine_xml: impl AsRef<Path>) -> Result<Self> {
        Self::load_inner(machine_xml, true)
    }

    /// Load G-code configuration while keeping duplicate commands for callers
    /// that validate live command ambiguity themselves.
    pub fn load_allow_duplicate_commands(machine_xml: impl AsRef<Path>) -> Result<Self> {
        Self::load_inner(machine_xml, false)
    }

    fn load_inner(machine_xml: impl AsRef<Path>, reject_duplicate_commands: bool) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut drivers = BTreeMap::new();
            for (index, node) in xml::elements(machine, "drivers").enumerate() {
                let class = node
                    .attribute("class")
                    .and_then(|name| name.rsplit('.').next());
                match class {
                    Some("GcodeDriver" | "GcodeAsyncDriver") => {
                        let id = xml::required(node, "id")?;
                        let driver = if reject_duplicate_commands {
                            Driver::parse(node)
                        } else {
                            Driver::parse_allow_duplicate_commands(node)
                        }
                        .with_context(|| format!("reading G-code driver {id}"))?;
                        ensure!(
                            drivers.insert(id.into(), driver).is_none(),
                            "duplicate driver {id}"
                        );
                    }
                    Some("NullDriver") => {
                        let id = node
                            .attribute("id")
                            .map(str::trim)
                            .filter(|id| !id.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("driver-{index}"));
                        let driver = Driver::null_driver(&id, machine)
                            .with_context(|| format!("reading NullDriver {id}"))?;
                        ensure!(
                            drivers.insert(id.clone(), driver).is_none(),
                            "duplicate driver {id}"
                        );
                    }
                    _ => {}
                }
            }
            for axis_node in xml::elements(machine, "axes") {
                let axis = ReferenceAxis::parse(axis_node)?;
                if axis.kind != ModelAxisKind::Controller {
                    continue;
                }
                let Some(driver_id) = axis.driver_id.as_deref().filter(|id| !id.is_empty()) else {
                    continue;
                };
                let Some(driver) = drivers.get_mut(driver_id) else {
                    continue;
                };
                if let Some(command) = axis.pre_move_command {
                    ensure!(
                        driver
                            .pre_move_commands
                            .insert(
                                axis.id.clone(),
                                AxisPreMove {
                                    command,
                                    resolution: axis.resolution,
                                }
                            )
                            .is_none(),
                        "duplicate pre-move command for axis {}",
                        axis.id
                    );
                }
            }
            let mut nozzles = HashMap::new();
            for head in xml::elements(machine, "heads") {
                let head_id = head
                    .attribute("id")
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned);
                for nozzle_node in xml::elements(head, "nozzles") {
                    let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, head_id.clone())?;
                    let id = nozzle.id;
                    let name = nozzle.name.unwrap_or_else(|| id.clone());
                    ensure!(
                        nozzles.insert(id.clone(), name).is_none(),
                        "duplicate nozzle {id}"
                    );
                }
            }
            Ok(Self { drivers, nozzles })
        })
    }

    /// Expand the saved move template for each driver receiving a coordinate.
    pub fn preview_absolute_move(
        &self,
        nozzle_id: &str,
        coordinates: &[AxisCoordinate],
        feed_mm_per_min: f64,
    ) -> Result<Vec<DriverMove>> {
        self.preview_absolute_move_internal(
            nozzle_id,
            coordinates,
            feed_mm_per_min,
            &HashMap::new(),
            false,
        )
    }

    /// Expand a move and its configured pre-move commands.
    ///
    /// `previous` holds each axis's current coordinate in the same units as
    /// [`AxisCoordinate`] (millimeters or degrees). It is required for every
    /// moving axis that has a configured pre-move command. Callers that do
    /// not know the previous position must use [`Self::preview_absolute_move`],
    /// which omits pre-move commands in that case.
    pub fn preview_absolute_move_with_previous(
        &self,
        nozzle_id: &str,
        coordinates: &[AxisCoordinate],
        feed_mm_per_min: f64,
        previous: &HashMap<String, f64>,
    ) -> Result<Vec<DriverMove>> {
        self.preview_absolute_move_internal(nozzle_id, coordinates, feed_mm_per_min, previous, true)
    }

    fn preview_absolute_move_internal(
        &self,
        nozzle_id: &str,
        coordinates: &[AxisCoordinate],
        feed_mm_per_min: f64,
        previous: &HashMap<String, f64>,
        require_previous: bool,
    ) -> Result<Vec<DriverMove>> {
        ensure!(
            feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
            "feed rate must be finite and positive"
        );
        let name = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        let mut grouped = BTreeMap::<&str, Vec<_>>::new();
        for axis in coordinates {
            if let Some(id) = axis.driver_id.as_deref() {
                grouped.entry(id).or_default().push(axis);
            }
        }
        ensure!(!grouped.is_empty(), "move has no controller coordinates");
        grouped
            .into_iter()
            .map(|(id, axes)| {
                let driver = self
                    .drivers
                    .get(id)
                    .with_context(|| format!("missing or unsupported G-code driver {id:?}"))?;
                let RenderedMove {
                    commands,
                    pre_move_commands,
                } = driver
                    .preview(
                        nozzle_id,
                        name,
                        &axes,
                        feed_mm_per_min,
                        previous,
                        require_previous,
                    )
                    .with_context(|| format!("move for driver {id}"))?;
                Ok(DriverMove {
                    driver_id: id.into(),
                    commands,
                    pre_move_commands,
                })
            })
            .collect()
    }

    /// Render the driver's configured global offset template for rotation axes only.
    pub fn preview_rotation_rebase(
        &self,
        driver_id: &str,
        axes: &[AxisCoordinate],
    ) -> Result<DriverMove> {
        ensure!(
            !axes.is_empty(),
            "rotation rebase requires at least one axis"
        );
        ensure!(
            axes.iter()
                .all(|axis| axis.driver_id.as_deref() == Some(driver_id)
                    && matches!(axis.axis_type, crate::motion::AxisType::Rotation)
                    && axis.unit == AxisUnit::Degrees
                    && axis.coordinate.is_finite()),
            "rotation rebase requires finite rotation axes from the selected driver"
        );
        self.preview_global_offsets(driver_id, axes)
    }

    /// Render the configured global offset template for the two Cartesian XY axes.
    pub fn preview_xy_rebase(
        &self,
        driver_id: &str,
        axes: &[AxisCoordinate],
    ) -> Result<DriverMove> {
        ensure!(
            axes.len() == 2
                && axes.iter().all(|axis| {
                    axis.driver_id.as_deref() == Some(driver_id)
                        && axis.unit == AxisUnit::Millimeters
                        && axis.coordinate.is_finite()
                        && matches!(
                            (axis.axis_type, axis.letter.as_deref()),
                            (crate::motion::AxisType::X, Some("X"))
                                | (crate::motion::AxisType::Y, Some("Y"))
                        )
                })
                && axes[0].letter != axes[1].letter,
            "XY rebase requires finite X and Y coordinates from the selected driver"
        );
        self.preview_global_offsets(driver_id, axes)
    }

    fn preview_global_offsets(
        &self,
        driver_id: &str,
        axes: &[AxisCoordinate],
    ) -> Result<DriverMove> {
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown driver {driver_id:?}"))?;
        let mut templates = driver.commands.iter().filter(|command| {
            command.kind == "SET_GLOBAL_OFFSETS_COMMAND"
                && matches!(command.mount_id.as_deref(), None | Some("*"))
        });
        let template = templates
            .next()
            .context("missing SET_GLOBAL_OFFSETS_COMMAND")?;
        ensure!(
            templates.next().is_none(),
            "ambiguous SET_GLOBAL_OFFSETS_COMMAND"
        );
        let axes = axes.iter().collect::<Vec<_>>();
        let commands = driver.render_axes(template, &axes, HashMap::new())?;
        Ok(DriverMove {
            driver_id: driver_id.to_owned(),
            commands,
            pre_move_commands: Vec::new(),
        })
    }

    /// Expand the Boolean actuator subset for an offline preview. Both states
    /// must produce distinct, nonempty commands before either can be used.
    pub(crate) fn boolean_commands(
        &self,
        driver_id: &str,
        id: &str,
        name: &str,
        index: i32,
    ) -> Result<[Vec<String>; 2]> {
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown G-code driver {driver_id:?}"))?;
        let template = driver
            .command("ACTUATE_BOOLEAN_COMMAND", id)
            .with_context(|| format!("missing ACTUATE_BOOLEAN_COMMAND for actuator {id}"))?;
        if template.mount_id.as_deref() != Some(id) {
            let defaults = driver.commands.iter().filter(|candidate| {
                candidate.kind == "ACTUATE_BOOLEAN_COMMAND"
                    && matches!(candidate.mount_id.as_deref(), None | Some("*"))
            });
            ensure!(
                defaults.count() == 1,
                "ambiguous ACTUATE_BOOLEAN_COMMAND default for {id}"
            );
        }
        let render = |on: bool| -> Result<Vec<String>> {
            let mut lines = Vec::new();
            for text in template.lines.iter().flat_map(|text| text.lines()) {
                let expanded = expand_boolean(text, on, id, name, index)?;
                let code = expanded.split(';').next().unwrap_or_default().trim();
                ensure!(
                    !code.contains(['\n', '\r', '\0', '{', '}', '¿']),
                    "unresolved actuator template"
                );
                if !code.is_empty() {
                    lines.push(code.to_owned());
                }
            }
            ensure!(
                !lines.is_empty(),
                "empty Boolean command for actuator {id} state {on}"
            );
            Ok(lines)
        };
        let off = render(false)?;
        let on = render(true)?;
        ensure!(on != off, "identical on and off commands for actuator {id}");
        Ok([off, on])
    }

    pub(crate) fn numeric_actuator_commands(
        &self,
        driver_id: &str,
        id: &str,
        name: &str,
        index: i32,
        value: f64,
    ) -> Result<Vec<String>> {
        ensure!(
            (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value),
            "numeric actuator value outside the supported signed 32-bit range"
        );
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown G-code driver {driver_id:?}"))?;
        let kind = "ACTUATE_DOUBLE_COMMAND";
        let template = driver
            .command(kind, id)
            .with_context(|| format!("missing {kind} for actuator {id}"))?;
        if template.mount_id.as_deref() != Some(id) {
            let defaults = driver.commands.iter().filter(|candidate| {
                candidate.kind == kind && matches!(candidate.mount_id.as_deref(), None | Some("*"))
            });
            ensure!(defaults.count() == 1, "ambiguous {kind} default for {id}");
        }
        let variables = HashMap::from([
            ("Id".into(), Value::Text(id)),
            ("Name".into(), Value::Text(name)),
            ("Index".into(), Value::Number(f64::from(index))),
            ("DoubleValue".into(), Value::Number(value)),
            ("IntegerValue".into(), Value::Number(value.trunc())),
        ]);
        let mut used = HashSet::new();
        let mut lines = Vec::new();
        for line in template.lines.iter().flat_map(|text| text.lines()) {
            let line = line.split(';').next().unwrap_or_default();
            if line.trim().is_empty() {
                continue;
            }
            // Numeric commands do not have MOVE_TO's optional axis placeholders.
            for token in line.split('{').skip(1) {
                let (token, _) = token
                    .split_once('}')
                    .context("unclosed actuator variable")?;
                let key = token.split(':').next().unwrap_or_default();
                ensure!(
                    variables.contains_key(key),
                    "unsupported numeric actuator variable {key}"
                );
            }
            let expanded = expand(line, &variables, &mut used)?;
            ensure!(
                !expanded.contains(['\n', '\r', '\0', '{', '}', '¿', ';']),
                "unresolved numeric actuator template"
            );
            lines.push(expanded.trim().to_owned());
        }
        ensure!(
            !lines.is_empty() && (used.contains("DoubleValue") || used.contains("IntegerValue")),
            "numeric actuator {id} needs a command with DoubleValue or IntegerValue"
        );
        Ok(lines)
    }

    pub(crate) fn string_actuator_commands(
        &self,
        driver_id: &str,
        id: &str,
        name: &str,
        index: i32,
        value: &str,
    ) -> Result<Vec<String>> {
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown G-code driver {driver_id:?}"))?;
        let kind = "ACTUATE_STRING_COMMAND";
        let template = driver
            .command(kind, id)
            .with_context(|| format!("missing {kind} for actuator {id}"))?;
        if template.mount_id.as_deref() != Some(id) {
            let defaults = driver.commands.iter().filter(|candidate| {
                candidate.kind == kind && matches!(candidate.mount_id.as_deref(), None | Some("*"))
            });
            ensure!(defaults.count() == 1, "ambiguous {kind} default for {id}");
        }
        let variables = HashMap::from([
            ("Id".into(), Value::Text(id)),
            ("Name".into(), Value::Text(name)),
            ("Index".into(), Value::Number(f64::from(index))),
            ("StringValue".into(), Value::Text(value)),
        ]);
        let mut used = HashSet::new();
        let mut lines = Vec::new();
        for line in template.lines.iter().flat_map(|text| text.lines()) {
            let line = line.split(';').next().unwrap_or_default();
            if line.trim().is_empty() {
                continue;
            }
            for token in line.split('{').skip(1) {
                let (token, _) = token
                    .split_once('}')
                    .context("unclosed actuator variable")?;
                let key = token.split(':').next().unwrap_or_default();
                ensure!(
                    variables.contains_key(key),
                    "unsupported string actuator variable {key}"
                );
            }
            let expanded = expand(line, &variables, &mut used)?;
            ensure!(
                !expanded.contains(['\n', '\r', '\0', '{', '}', '¿', ';']),
                "unresolved string actuator template"
            );
            lines.push(expanded.trim().to_owned());
        }
        ensure!(
            !lines.is_empty() && used.contains("StringValue"),
            "string actuator {id} needs a command with StringValue"
        );
        Ok(lines)
    }

    /// Compile the controller acknowledgement and error patterns from a saved driver.
    pub fn response_patterns(&self, driver_id: &str) -> Result<ResponsePatterns> {
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown driver {driver_id:?}"))?;
        let confirm = driver
            .command("COMMAND_CONFIRM_REGEX", "")
            .context("missing COMMAND_CONFIRM_REGEX")?
            .lines
            .join("\n");
        let error = driver
            .command("COMMAND_ERROR_REGEX", "")
            .map(|command| command.lines.join("\n"));
        ResponsePatterns::new(&confirm, error.as_deref())
    }

    #[cfg(feature = "controller")]
    pub(crate) fn actuator_read(
        &self,
        driver_id: &str,
        actuator_id: &str,
        name: &str,
        index: i32,
    ) -> Result<(Vec<String>, Regex)> {
        self.actuator_read_inner(driver_id, actuator_id, name, index, None, false)
    }

    /// Render an `ACTUATOR_READ_COMMAND` that receives a `Value` argument, as
    /// Java's `actuatorRead(Actuator, Object)` does for RS485/bus devices.
    #[cfg(feature = "controller")]
    pub(crate) fn actuator_read_with_value(
        &self,
        driver_id: &str,
        actuator_id: &str,
        name: &str,
        index: i32,
        value: &str,
    ) -> Result<(Vec<String>, Regex)> {
        ensure!(
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t'))
                && !value.contains([';', '{', '}', '¿']),
            "invalid actuator read Value argument"
        );
        self.actuator_read_inner(driver_id, actuator_id, name, index, Some(value), true)
    }

    #[cfg(feature = "controller")]
    fn actuator_read_inner(
        &self,
        driver_id: &str,
        actuator_id: &str,
        name: &str,
        index: i32,
        value: Option<&str>,
        require_value: bool,
    ) -> Result<(Vec<String>, Regex)> {
        let driver = self
            .drivers
            .get(driver_id)
            .with_context(|| format!("unknown G-code driver {driver_id:?}"))?;
        let command = driver
            .command("ACTUATOR_READ_COMMAND", actuator_id)
            .context("missing ACTUATOR_READ_COMMAND")?;
        let pattern = driver
            .command("ACTUATOR_READ_REGEX", actuator_id)
            .context("missing ACTUATOR_READ_REGEX")?
            .lines
            .join("\n");
        let pattern =
            Regex::new(&format!(r"\A(?:{pattern})\z")).context("invalid ACTUATOR_READ_REGEX")?;
        ensure!(
            pattern.capture_names().any(|name| name == Some("Value")),
            "ACTUATOR_READ_REGEX needs a named Value capture"
        );
        let mut variables = HashMap::from([
            ("Id".into(), Value::Text(actuator_id)),
            ("Name".into(), Value::Text(name)),
            ("Index".into(), Value::Number(f64::from(index))),
        ]);
        if let Some(value) = value {
            variables.insert("Value".into(), Value::Text(value));
        }
        let mut used = HashSet::new();
        let mut lines = Vec::new();
        for line in command.lines.iter().flat_map(|text| text.lines()) {
            let line = line.split(';').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let rendered = expand(line, &variables, &mut used)?;
            let rendered = rendered.trim();
            ensure!(
                !rendered.is_empty() && !rendered.contains(['\n', '\r', '\0', '{', '}', ';']),
                "invalid rendered actuator read command"
            );
            lines.push(rendered.to_owned());
        }
        ensure!(!lines.is_empty(), "empty ACTUATOR_READ_COMMAND");
        ensure!(
            !require_value || used.contains("Value"),
            "ACTUATOR_READ_COMMAND for actuator {actuator_id} needs a Value variable"
        );
        Ok((lines, pattern))
    }
}

impl Driver {
    /// Synthesize the equivalent G-code surface for Java's `NullDriver`.
    ///
    /// The Java driver has no configured G-code commands: it tracks logical
    /// axis positions and actuation states in memory. The live planner and
    /// actuator preflights are written against G-code templates, so a
    /// NullDriver receives deterministic in-memory templates that the
    /// `Wire::Null` controller in `crate::controller` executes without a
    /// transport. Explicit saved commands are never added to NullDriver.
    fn null_driver(id: &str, machine: Element<'_, '_>) -> Result<Self> {
        let mut letters = Vec::new();
        for axis_node in xml::elements(machine, "axes") {
            let axis = ReferenceAxis::parse(axis_node)?;
            if axis.kind != ModelAxisKind::Controller || axis.driver_id.as_deref() != Some(id) {
                continue;
            }
            let letter = axis
                .letter
                .as_deref()
                .map(str::trim)
                .filter(|letter| {
                    letter.len() == 1 && letter.bytes().all(|byte| byte.is_ascii_alphabetic())
                })
                .with_context(|| {
                    format!(
                        "NullDriver {id} controller axis {} needs a single-letter axis letter",
                        axis.id
                    )
                })?
                .to_owned();
            if !letters.contains(&letter) {
                letters.push(letter);
            }
        }
        let mut move_template = String::from("G1");
        for letter in &letters {
            move_template.push_str(&format!(" {{{letter}:{letter}%.4f}}"));
        }
        move_template.push_str(" {FeedRate:F%.2f}");
        let position_pattern = if letters.is_empty() {
            ".+".to_owned()
        } else {
            letters
                .iter()
                .map(|letter| format!("{letter}:(?<{letter}>-?\\d+(?:\\.\\d+)?)"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut commands = Vec::new();
        let mut add = |kind: &str, mount: Option<&str>, lines: Vec<String>| {
            commands.push(Command {
                kind: kind.to_owned(),
                mount_id: mount.map(str::to_owned),
                lines,
            });
        };
        add("COMMAND_CONFIRM_REGEX", None, vec!["ok".to_owned()]);
        add(
            "CONNECT_COMMAND",
            None,
            vec!["G21".to_owned(), "G90".to_owned()],
        );
        add("GET_POSITION_COMMAND", None, vec!["M114".to_owned()]);
        add("POSITION_REPORT_REGEX", None, vec![position_pattern]);
        add("MOVE_TO_COMPLETE_COMMAND", None, vec!["M400".to_owned()]);
        add("MOVE_TO_COMMAND", None, vec![move_template]);

        let mut actuators = Vec::new();
        for actuator_node in xml::elements(machine, "actuators") {
            if let Ok(actuator) = ReferenceActuator::parse_with_head(actuator_node, None) {
                actuators.push(actuator);
            }
        }
        for head in xml::elements(machine, "heads") {
            let head_id = head
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
            for actuator_node in xml::elements(head, "actuators") {
                if let Ok(actuator) =
                    ReferenceActuator::parse_with_head(actuator_node, head_id.clone())
                {
                    actuators.push(actuator);
                }
            }
        }
        for actuator in actuators {
            let mount = Some(actuator.id.as_str());
            let index = actuator.index;
            match actuator.value_type {
                ActuatorValueType::Boolean => add(
                    "ACTUATE_BOOLEAN_COMMAND",
                    mount,
                    vec![format!("{{True:M42 P{index} S1}}{{False:M42 P{index} S0}}")],
                ),
                ActuatorValueType::Double => add(
                    "ACTUATE_DOUBLE_COMMAND",
                    mount,
                    vec![format!("M42 P{index} S{{IntegerValue}}")],
                ),
                ActuatorValueType::String => add(
                    "ACTUATE_STRING_COMMAND",
                    mount,
                    vec![format!("M603 A{index} {{StringValue}}")],
                ),
                ActuatorValueType::Profile => {}
            }
            add(
                "ACTUATOR_READ_COMMAND",
                mount,
                vec![format!("M105 P{index}")],
            );
            add(
                "ACTUATOR_READ_REGEX",
                mount,
                vec!["vacuum: (?<Value>-?\\d+(?:\\.\\d+)?)".to_owned()],
            );
        }
        Ok(Self {
            unit_mm: 1.0,
            using_letter_variables: true,
            supporting_pre_move: false,
            pre_move_commands: HashMap::new(),
            max_feed_rate: 0.0,
            remove_comments: true,
            commands,
        })
    }

    fn parse(node: Element<'_, '_>) -> Result<Self> {
        Self::parse_inner(node, true)
    }

    fn parse_allow_duplicate_commands(node: Element<'_, '_>) -> Result<Self> {
        Self::parse_inner(node, false)
    }

    fn parse_inner(node: Element<'_, '_>, reject_duplicate_commands: bool) -> Result<Self> {
        let parsed = if reject_duplicate_commands {
            ReferenceDriver::parse(node, None)
        } else {
            ReferenceDriver::parse_with_duplicate_commands(node, None)
        };
        match parsed {
            Ok(model) => Ok(Self::from_reference_driver(&model, node)),
            Err(error)
                if format!("{error:#}").contains(
                    "cannot enable both using-letter-variables and supporting-pre-move",
                ) =>
            {
                // GcodeConfiguration keeps the legacy behavior of loading a
                // conflicting driver and rejecting it when a move is rendered.
                Self::parse_pre_move_conflict(node, reject_duplicate_commands)
            }
            Err(error) => Err(error),
        }
    }

    fn from_reference_driver(model: &ReferenceDriver, node: Element<'_, '_>) -> Self {
        // The legacy G-code configuration treated an omitted max-feed-rate as
        // unlimited. ReferenceDriver uses Java's 1000 default, so keep the old
        // behavior when the attribute was not saved at all.
        let max_feed_rate = if node.attribute("max-feed-rate").is_some()
            || node.attribute("maxFeedRate").is_some()
        {
            model.max_feed_rate
        } else {
            0.0
        };
        Self {
            unit_mm: model.units.millimeters_per_unit(),
            using_letter_variables: model.using_letter_variables,
            supporting_pre_move: model.supporting_pre_move,
            pre_move_commands: HashMap::new(),
            max_feed_rate,
            remove_comments: model.remove_comments,
            commands: model
                .commands
                .iter()
                .map(|command| Command {
                    kind: command.command_type.as_str().to_owned(),
                    mount_id: command.head_mountable_id.clone(),
                    lines: command.lines.clone(),
                })
                .collect(),
        }
    }

    /// Legacy path for drivers saved with both letter variables and pre-move.
    /// The model rejects this combination during load; the G-code renderer
    /// reports the same error when a move is previewed.
    fn parse_pre_move_conflict(
        node: Element<'_, '_>,
        reject_duplicate_commands: bool,
    ) -> Result<Self> {
        let bool_attr = |hyphen: &str, camel: &str, default: bool| -> Result<bool> {
            let value = node.attribute(hyphen).or_else(|| node.attribute(camel));
            value
                .map(xml::boolean)
                .transpose()
                .with_context(|| format!("invalid {hyphen}"))?
                .map_or(Ok(default), Ok)
        };
        let using_letter_variables =
            bool_attr("using-letter-variables", "usingLetterVariables", true)?;
        let supporting_pre_move = bool_attr("supporting-pre-move", "supportingPreMove", false)?;
        let unit_mm = match node.attribute("units") {
            Some(raw) => crate::model::LengthUnit::parse(raw)
                .with_context(|| format!("invalid units {raw:?}"))?
                .millimeters_per_unit(),
            None => 1.0,
        };
        let max_feed_rate = match node
            .attribute("max-feed-rate")
            .or_else(|| node.attribute("maxFeedRate"))
        {
            Some(raw) => raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("invalid max-feed-rate {raw:?}"))?,
            None => 0.0,
        };
        ensure!(max_feed_rate.is_finite(), "non-finite max-feed-rate");
        let remove_comments = bool_attr("remove-comments", "removeComments", false)?;
        let mut commands = Vec::new();
        let mut seen = HashSet::new();
        for command in node.children().filter(|node| node.has_tag_name("command")) {
            let kind = xml::required(command, "type")?;
            let mount_id = command
                .attribute("head-mountable-id")
                .or_else(|| command.attribute("headMountableId"));
            if reject_duplicate_commands {
                ensure!(
                    seen.insert((kind, mount_id)),
                    "duplicate {kind} for {mount_id:?}"
                );
            }
            let lines = command
                .children()
                .filter(|node| node.has_tag_name("text"))
                .filter_map(|node| node.text())
                .map(str::to_owned)
                .collect();
            commands.push(Command {
                kind: kind.into(),
                mount_id: mount_id.map(str::to_owned),
                lines,
            });
        }
        Ok(Self {
            unit_mm,
            using_letter_variables,
            supporting_pre_move,
            pre_move_commands: HashMap::new(),
            max_feed_rate,
            remove_comments,
            commands,
        })
    }

    fn command(&self, kind: &str, mount: &str) -> Option<&Command> {
        self.commands
            .iter()
            .find(|c| c.kind == kind && c.mount_id.as_deref() == Some(mount))
            .or_else(|| {
                self.commands
                    .iter()
                    .find(|c| c.kind == kind && matches!(c.mount_id.as_deref(), None | Some("*")))
            })
    }

    fn preview(
        &self,
        nozzle_id: &str,
        nozzle_name: &str,
        axes: &[&AxisCoordinate],
        feed: f64,
        previous: &HashMap<String, f64>,
        require_previous: bool,
    ) -> Result<RenderedMove> {
        ensure!(
            !(self.using_letter_variables && self.supporting_pre_move),
            "configuration error: cannot enable both using-letter-variables and supporting-pre-move"
        );
        let template = self
            .command("MOVE_TO_COMMAND", nozzle_id)
            .context("missing MOVE_TO_COMMAND")?;
        let mut rate = feed / self.unit_mm;
        if self.max_feed_rate > 0.0 {
            rate = rate.min(self.max_feed_rate);
        }
        let vars = HashMap::from([
            ("Id".to_owned(), Value::Text(nozzle_id)),
            ("Name".to_owned(), Value::Text(nozzle_name)),
            ("FeedRate".to_owned(), Value::Number(rate)),
            ("FeedRateF".to_owned(), Value::Number(rate)),
        ]);
        let commands = self.render_axes(template, axes, vars)?;
        let pre_move_commands = if self.supporting_pre_move {
            self.render_pre_move_commands(axes, previous, require_previous)?
        } else {
            Vec::new()
        };
        Ok(RenderedMove {
            commands,
            pre_move_commands,
        })
    }

    fn render_pre_move_commands(
        &self,
        axes: &[&AxisCoordinate],
        previous: &HashMap<String, f64>,
        require_previous: bool,
    ) -> Result<Vec<String>> {
        if self.pre_move_commands.is_empty() {
            return Ok(Vec::new());
        }
        let mut ordered = axes.to_vec();
        ordered.sort_by_key(|axis| match axis.axis_type {
            AxisType::X => 0,
            AxisType::Y => 1,
            AxisType::Z => 2,
            AxisType::Rotation => 3,
        });
        let mut lines = Vec::new();
        for axis in ordered {
            let Some(pre_move) = self.pre_move_commands.get(&axis.id) else {
                continue;
            };
            let Some(previous_value) = previous.get(&axis.id).copied() else {
                ensure!(
                    !require_previous,
                    "pre-move command for axis {} requires its previous coordinate",
                    axis.id
                );
                continue;
            };
            ensure!(
                previous_value.is_finite() && axis.coordinate.is_finite(),
                "non-finite coordinate for pre-move axis {}",
                axis.id
            );
            let previous_driver = self.driver_coordinate(axis, previous_value)?;
            let target_driver = self.driver_coordinate(axis, axis.coordinate)?;
            let previous_tick = (previous_driver / pre_move.resolution + 0.5).floor();
            let target_tick = (target_driver / pre_move.resolution + 0.5).floor();
            if previous_tick == target_tick {
                continue;
            }
            for line in pre_move.command.lines() {
                let line = if self.remove_comments {
                    line.split_once(';').map_or(line, |(code, _)| code)
                } else {
                    line
                };
                if line.trim().is_empty() {
                    continue;
                }
                let expanded = expand_pre_move(line, previous_driver)?;
                ensure!(
                    !expanded.contains(['\n', '\r', '\0']),
                    "invalid expanded pre-move command"
                );
                let expanded = expanded.trim();
                if !expanded.is_empty() {
                    lines.push(expanded.to_owned());
                }
            }
        }
        Ok(lines)
    }

    fn driver_coordinate(&self, axis: &AxisCoordinate, coordinate: f64) -> Result<f64> {
        let converted = match axis.unit {
            AxisUnit::Millimeters => coordinate / self.unit_mm,
            AxisUnit::Degrees => coordinate,
        };
        ensure!(converted.is_finite(), "non-finite driver coordinate");
        Ok(converted)
    }

    fn render_axes<'a>(
        &self,
        template: &Command,
        axes: &[&'a AxisCoordinate],
        mut vars: HashMap<String, Value<'a>>,
    ) -> Result<Vec<String>> {
        let mut axis_keys = HashSet::new();
        for axis in axes {
            let letter = axis
                .letter
                .as_deref()
                .context("controller axis has no letter")?;
            let key = if self.using_letter_variables {
                letter
            } else {
                axis.axis_type.variable()
            };
            ensure!(
                axis_keys.insert(key.to_owned()),
                "more than one axis bound to {key}"
            );
            let coordinate = match axis.unit {
                AxisUnit::Millimeters => axis.coordinate / self.unit_mm,
                AxisUnit::Degrees => axis.coordinate,
            };
            vars.insert(key.to_owned(), Value::Number(coordinate));
            vars.insert(format!("{key}F"), Value::Number(coordinate));
            vars.insert(format!("{key}L"), Value::Text(letter));
        }
        let mut lines = Vec::new();
        let mut used = HashSet::new();
        for line in template.lines.iter().flat_map(|text| text.lines()) {
            let line = if self.remove_comments {
                line.split_once(';').map_or(line, |(code, _)| code)
            } else {
                line
            };
            let code = expand(line, &vars, &mut used)?;
            let code = code.trim();
            if !code.is_empty() {
                lines.push(code.to_owned());
            }
        }
        for axis in axis_keys {
            ensure!(
                used.contains(&axis) || used.contains(&format!("{axis}F")),
                "move template omits the coordinate for {axis}"
            );
        }
        ensure!(!lines.is_empty(), "move template produced no commands");
        Ok(lines)
    }
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Text(&'a str),
    Number(f64),
}

// GcodeDriver substitutes True and False before processing escaped nested
// placeholders such as {True:M42 P<((Index:%%d))> S1}.
fn expand_boolean(line: &str, on: bool, id: &str, name: &str, index: i32) -> Result<String> {
    let mut result = line.to_owned();
    for (variable, value) in [
        ("True", on.then_some("true")),
        ("False", (!on).then_some("false")),
        ("Id", Some(id)),
        ("Name", Some(name)),
        ("Index", Some(index.to_string().as_str())),
        ("BooleanValue", Some(if on { "true" } else { "false" })),
    ] {
        let mut rest = result.as_str();
        let mut buffer = String::new();
        while let Some((prefix, marker)) = rest.split_once('{') {
            buffer.push_str(prefix);
            let (token, tail) = marker
                .split_once('}')
                .context("unclosed actuator variable")?;
            let (key, format) = token.split_once(':').unwrap_or((token, "%s"));
            if key != variable {
                buffer.push('{');
                buffer.push_str(token);
                buffer.push('}');
            } else if let Some(value) = value {
                let mut formatted = String::new();
                let mut chars = format.chars();
                let mut replaced = false;
                while let Some(ch) = chars.next() {
                    if ch != '%' {
                        formatted.push(ch);
                        continue;
                    }
                    match chars.next() {
                        Some('%') => {
                            formatted.push('%');
                            continue;
                        }
                        Some('s') => (),
                        Some('d') if key == "Index" => (),
                        Some('b') if matches!(key, "BooleanValue" | "True" | "False") => (),
                        _ => bail!("unsupported actuator format {format:?}"),
                    }
                    ensure!(!replaced, "multiple replacements in actuator format");
                    replaced = true;
                    formatted.push_str(value);
                }
                buffer.push_str(&formatted.replace("<((", "{").replace("))>", "}"));
            }
            rest = tail;
        }
        buffer.push_str(rest);
        result = buffer;
    }
    Ok(result)
}

fn expand(
    template: &str,
    variables: &HashMap<String, Value<'_>>,
    used: &mut HashSet<String>,
) -> Result<String> {
    let mut buffer = String::new();
    let mut rest = template;
    while let Some((prefix, marker)) = rest.split_once('{') {
        buffer.push_str(prefix);
        let (token, tail) = marker
            .split_once('}')
            .context("unclosed G-code template variable")?;
        let (name, format) = token.split_once(':').unwrap_or((token, "%s"));
        if let Some(value) = variables.get(name) {
            buffer.push_str(&format_value(*value, format)?);
            used.insert(name.to_owned());
        } else {
            ensure!(
                is_optional(name),
                "unsupported G-code move variable {{{name}}}"
            );
        }
        rest = tail;
    }
    buffer.push_str(rest);
    Ok(buffer)
}

fn java_double_string(value: f64) -> String {
    let text = value.to_string();
    if text.contains(['.', 'e', 'E']) {
        text
    } else {
        format!("{text}.0")
    }
}

fn is_optional(name: &str) -> bool {
    if matches!(name, "Acceleration" | "AccelerationF" | "Jerk" | "JerkF") {
        return true;
    }
    let axis = name.trim_end_matches(['F', 'L']);
    matches!(axis, "X" | "Y" | "Z" | "Rotation")
        || (axis.len() == 1 && axis.bytes().all(|c| c.is_ascii_uppercase()))
}

fn expand_pre_move(template: &str, previous: f64) -> Result<String> {
    let mut buffer = String::new();
    let mut rest = template;
    while let Some((prefix, marker)) = rest.split_once('{') {
        buffer.push_str(prefix);
        let (token, tail) = marker
            .split_once('}')
            .context("unclosed pre-move template variable")?;
        let (name, format) = token.split_once(':').unwrap_or((token, "%s"));
        ensure!(
            name == "Coordinate",
            "unsupported pre-move template variable {{{name}}}"
        );
        let formatted = if format == "%s" {
            java_double_string(previous)
        } else {
            format_value(Value::Number(previous), format)?
        };
        buffer.push_str(&formatted);
        rest = tail;
    }
    buffer.push_str(rest);
    Ok(buffer)
}

fn format_value(value: Value<'_>, format: &str) -> Result<String> {
    if !format.contains('%') {
        return Ok(format.to_owned());
    }
    let (prefix, specifier) = format.split_once('%').unwrap();
    let (kind, end) = specifier
        .char_indices()
        .find(|(_, ch)| matches!(ch, 's' | 'f' | 'd'))
        .map(|(index, ch)| (&specifier[..=index], ch))
        .context("unsupported G-code format specifier")?;
    let suffix = &specifier[kind.len()..];
    ensure!(
        !suffix.contains('%'),
        "multiple replacements in one G-code format"
    );
    let formatted = match (value, kind, end) {
        (Value::Text(text), "s", _) => text.to_owned(),
        (Value::Number(number), "s", _) => number.to_string(),
        (Value::Number(number), "d", _) if number.fract() == 0.0 => format!("{number:.0}"),
        (Value::Number(number), "f", _) => format!("{number:.6}"),
        (Value::Number(number), precision, 'f') => {
            let decimals = precision
                .strip_prefix('.')
                .and_then(|p| p.strip_suffix('f'))
                .context("unsupported numeric G-code format")?
                .parse::<usize>()?;
            ensure!(decimals <= 15, "invalid G-code numeric precision");
            format!("{number:.decimals$}")
        }
        _ => bail!("unsupported G-code format %{kind}"),
    };
    Ok(format!("{prefix}{formatted}{suffix}")
        .replace("<((", "{")
        .replace("))>", "}"))
}

#[derive(Debug)]
pub struct ResponsePatterns {
    confirmation: Regex,
    error: Option<Regex>,
}

impl ResponsePatterns {
    pub fn new(confirmation: &str, error: Option<&str>) -> Result<Self> {
        fn exact(pattern: &str) -> Result<Regex> {
            ensure!(!pattern.is_empty(), "empty controller response pattern");
            Regex::new(&format!(r"\A(?:{pattern})\z"))
                .context("invalid controller response pattern")
        }
        Ok(Self {
            confirmation: exact(confirmation)?,
            error: error.map(exact).transpose()?,
        })
    }
}

/// A confirmed, synchronous command stream. The supplied transport owns its
/// read and write deadlines. Failed exchanges invalidate the session.
pub struct CommandSession<T> {
    transport: BufReader<T>,
    patterns: ResponsePatterns,
    line_ending: LineEnding,
    usable: bool,
}

#[derive(Debug)]
pub struct CommandReply {
    pub lines: Vec<String>,
    pub confirmation: String,
}

#[derive(Clone, Copy)]
pub enum LineEnding {
    Cr,
    Lf,
    CrLf,
}

impl LineEnding {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Cr => b"\r",
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
        }
    }
}

impl<T: Read + Write> CommandSession<T> {
    pub fn new(transport: T, patterns: ResponsePatterns, line_ending: LineEnding) -> Self {
        Self {
            transport: BufReader::new(transport),
            patterns,
            line_ending,
            usable: true,
        }
    }

    #[cfg(feature = "controller")]
    pub(crate) fn receive(&mut self) -> Result<String> {
        ensure!(
            self.usable,
            "command session needs a new connection after a failed exchange"
        );
        self.usable = false;
        let line = read_line(&mut self.transport)?;
        let line = line.trim();
        self.check_error(line)?;
        self.usable = true;
        Ok(line.to_owned())
    }

    #[cfg(feature = "controller")]
    pub(crate) fn transport_mut(&mut self) -> &mut T {
        self.transport.get_mut()
    }

    #[cfg(feature = "controller")]
    pub(crate) fn invalidate(&mut self) {
        self.usable = false;
    }

    fn check_error(&self, line: &str) -> Result<()> {
        ensure!(
            !self
                .patterns
                .error
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(line)),
            "controller reported {line:?}"
        );
        Ok(())
    }

    /// Wait for confirmation and return intermediate lines, for example position reports.
    pub fn send(&mut self, command: &str) -> Result<CommandReply> {
        ensure!(
            self.usable,
            "command session needs a new connection after a failed exchange"
        );
        ensure!(
            !command.is_empty() && !command.contains(['\n', '\r', '\0']),
            "expected one controller command"
        );
        self.usable = false;
        let writer = self.transport.get_mut();
        writer
            .write_all(command.as_bytes())
            .context("sending controller command")?;
        writer.write_all(self.line_ending.bytes())?;
        writer.flush()?;

        let mut messages = Vec::new();
        for _ in 0..1024 {
            let line = read_line(&mut self.transport)?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            self.check_error(line)?;
            if self.patterns.confirmation.is_match(line) {
                self.usable = true;
                return Ok(CommandReply {
                    lines: messages,
                    confirmation: line.to_owned(),
                });
            }
            messages.push(line.to_owned());
        }
        bail!("controller did not confirm the command");
    }
}

fn read_line(reader: &mut impl BufRead) -> Result<String> {
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf().context("reading controller response")?;
        ensure!(
            !chunk.is_empty(),
            "controller disconnected before confirming"
        );
        let ending = chunk.iter().position(|byte| matches!(byte, b'\r' | b'\n'));
        let bytes = ending.unwrap_or(chunk.len());
        ensure!(
            line.len() + bytes <= 4096,
            "controller response line exceeds 4096 bytes"
        );
        line.extend_from_slice(&chunk[..bytes]);
        reader.consume(bytes + usize::from(ending.is_some()));
        if ending.is_some() {
            return String::from_utf8(line).context("controller response is not UTF-8");
        }
    }
}

#[cfg(test)]
mod null_driver_tests {
    use super::*;

    const MACHINE: &str = r#"<openpnp-machine>
      <machine>
        <drivers>
          <driver class="org.openpnp.machine.reference.driver.NullDriver" id="D"/>
        </drivers>
        <axes>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="D" letter="X"/>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="y" type="Y" driver-id="D" letter="Y"/>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="z" type="Z" driver-id="D" letter="Z"/>
          <axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="c" type="Rotation" driver-id="D" letter="C"/>
        </axes>
        <heads><head id="H"><nozzles><nozzle id="N1" name="Nozzle"/></nozzles>
          <actuators>
            <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A1" name="Valve" driver-id="D" value-type="Boolean"/>
            <actuator class="org.openpnp.machine.reference.ReferenceActuator" id="A2" name="Sensor" driver-id="D" value-type="Double"/>
          </actuators>
        </head></heads>
      </machine>
    </openpnp-machine>"#;

    fn load() -> GcodeConfiguration {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        std::fs::write(&path, MACHINE).unwrap();
        GcodeConfiguration::load(&path).unwrap()
    }

    fn axis(id: &str, letter: &str, axis_type: AxisType, coordinate: f64) -> AxisCoordinate {
        AxisCoordinate {
            id: id.to_owned(),
            name: id.to_owned(),
            driver_id: Some("D".to_owned()),
            letter: Some(letter.to_owned()),
            unit: if matches!(axis_type, AxisType::Rotation) {
                AxisUnit::Degrees
            } else {
                AxisUnit::Millimeters
            },
            axis_type,
            coordinate,
        }
    }

    #[test]
    fn synthesizes_move_actuation_and_read_commands_for_null_driver() {
        let gcode = load();
        let coordinates = vec![
            axis("x", "X", AxisType::X, 10.0),
            axis("y", "Y", AxisType::Y, 20.0),
            axis("z", "Z", AxisType::Z, -3.0),
            axis("c", "C", AxisType::Rotation, 45.0),
        ];
        let moves = gcode
            .preview_absolute_move("N1", &coordinates, 600.0)
            .unwrap();
        assert_eq!(
            moves[0].commands,
            ["G1 X10.0000 Y20.0000 Z-3.0000 C45.0000 F600.00"]
        );
        let [off, on] = gcode.boolean_commands("D", "A1", "Valve", 0).unwrap();
        assert_eq!(off, ["M42 P0 S0"]);
        assert_eq!(on, ["M42 P0 S1"]);
        let (commands, pattern) = gcode.actuator_read("D", "A2", "Sensor", 0).unwrap();
        assert_eq!(commands, ["M105 P0"]);
        assert!(pattern.is_match("vacuum: 50"));
        let numeric = gcode
            .numeric_actuator_commands("D", "A2", "Sensor", 0, 3.5)
            .unwrap();
        assert_eq!(numeric, ["M42 P0 S3"]);
    }

    #[test]
    fn null_driver_uses_fallback_id_for_id_less_driver_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        std::fs::write(
            &path,
            r#"<openpnp-machine><machine>
                <drivers><driver class="org.openpnp.machine.reference.driver.NullDriver"/></drivers>
                <axes><axis class="org.openpnp.machine.reference.axis.ReferenceControllerAxis" id="x" type="X" driver-id="driver-0" letter="X"/></axes>
                <heads><head><nozzles><nozzle id="N1"/></nozzles></head></heads>
            </machine></openpnp-machine>"#,
        )
        .unwrap();
        let gcode = GcodeConfiguration::load(&path).unwrap();
        let mut coordinate = axis("x", "X", AxisType::X, 5.0);
        coordinate.driver_id = Some("driver-0".to_owned());
        let moves = gcode
            .preview_absolute_move("N1", &[coordinate], 600.0)
            .unwrap();
        assert_eq!(moves[0].driver_id, "driver-0");
        assert_eq!(moves[0].commands, ["G1 X5.0000 F600.00"]);
    }
}
