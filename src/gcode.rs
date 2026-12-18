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
    motion::{AxisCoordinate, AxisUnit},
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
    max_feed_rate: f64,
    remove_comments: bool,
    commands: Vec<Command>,
}

#[derive(Debug)]
struct Command {
    kind: String,
    mount_id: Option<String>,
    lines: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DriverMove {
    pub driver_id: String,
    pub commands: Vec<String>,
}

impl GcodeConfiguration {
    pub fn load(machine_xml: impl AsRef<Path>) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut drivers = BTreeMap::new();
            for node in xml::elements(machine, "drivers") {
                let class = node
                    .attribute("class")
                    .and_then(|name| name.rsplit('.').next());
                if !matches!(class, Some("GcodeDriver" | "GcodeAsyncDriver")) {
                    continue;
                }
                let id = xml::required(node, "id")?;
                let driver =
                    Driver::parse(node).with_context(|| format!("reading G-code driver {id}"))?;
                ensure!(
                    drivers.insert(id.into(), driver).is_none(),
                    "duplicate driver {id}"
                );
            }
            let mut nozzles = HashMap::new();
            for head in xml::elements(machine, "heads") {
                for nozzle in xml::elements(head, "nozzles") {
                    let id = xml::required(nozzle, "id")?;
                    let name = nozzle.attribute("name").unwrap_or(id);
                    ensure!(
                        nozzles.insert(id.into(), name.into()).is_none(),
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
                let commands = driver
                    .preview(nozzle_id, name, &axes, feed_mm_per_min)
                    .with_context(|| format!("move for driver {id}"))?;
                Ok(DriverMove {
                    driver_id: id.into(),
                    commands,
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
        let variables = HashMap::from([
            ("Id".into(), Value::Text(actuator_id)),
            ("Name".into(), Value::Text(name)),
            ("Index".into(), Value::Number(f64::from(index))),
        ]);
        let mut lines = Vec::new();
        for line in command.lines.iter().flat_map(|text| text.lines()) {
            let line = line.split(';').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let rendered = expand(line, &variables, &mut HashSet::new())?;
            let rendered = rendered.trim();
            ensure!(
                !rendered.is_empty() && !rendered.contains(['\n', '\r', '\0', '{', '}', ';']),
                "invalid rendered actuator read command"
            );
            lines.push(rendered.to_owned());
        }
        ensure!(!lines.is_empty(), "empty ACTUATOR_READ_COMMAND");
        Ok((lines, pattern))
    }
}

impl Driver {
    fn parse(node: Element<'_, '_>) -> Result<Self> {
        let mut commands = Vec::new();
        let mut seen = HashSet::new();
        for command in node.children().filter(|node| node.has_tag_name("command")) {
            let kind = xml::required(command, "type")?;
            let mount_id = command.attribute("head-mountable-id");
            ensure!(
                seen.insert((kind, mount_id)),
                "duplicate {kind} for {mount_id:?}"
            );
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
            unit_mm: xml::mm_per_unit(node.attribute("units").unwrap_or("Millimeters"))?,
            using_letter_variables: xml::bool_attr(node, "using-letter-variables", true)?,
            max_feed_rate: xml::number_attr(node, "max-feed-rate", 0.0)?,
            remove_comments: xml::bool_attr(node, "remove-comments", false)?,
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
    ) -> Result<Vec<String>> {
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
        self.render_axes(template, axes, vars)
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

fn is_optional(name: &str) -> bool {
    if matches!(name, "Acceleration" | "AccelerationF" | "Jerk" | "JerkF") {
        return true;
    }
    let axis = name.trim_end_matches(['F', 'L']);
    matches!(axis, "X" | "Y" | "Z" | "Rotation")
        || (axis.len() == 1 && axis.bytes().all(|c| c.is_ascii_uppercase()))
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
