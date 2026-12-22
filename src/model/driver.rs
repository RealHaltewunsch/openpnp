//! Driver configuration model ported from
//! `org.openpnp.machine.reference.driver.GcodeDriver`,
//! `GcodeAsyncDriver`, `AbstractReferenceDriver`,
//! `SerialPortCommunications`, `TcpCommunications`,
//! `SimulatedCommunications` and the saved identity fields of
//! `org.openpnp.spi.base.AbstractDriver`.
//!
//! The model covers saved driver configuration, communications settings,
//! G-code command templates, geometry/calibration options, async-driver
//! settings and axis bindings. Runtime command exchange and motion planning
//! remain in `crate::gcode` and `crate::controller`.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Saved `MotionControlType` from `org.openpnp.spi.Driver`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriverMotionControlType {
    #[default]
    ToolpathFeedRate,
    EuclideanAxisLimits,
    ConstantAcceleration,
    ModeratedConstantAcceleration,
    SimpleSCurve,
    Simulated3rdOrderControl,
    Full3rdOrderControl,
}

impl DriverMotionControlType {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "ToolpathFeedRate" => Ok(Self::ToolpathFeedRate),
            "EuclideanAxisLimits" => Ok(Self::EuclideanAxisLimits),
            "ConstantAcceleration" => Ok(Self::ConstantAcceleration),
            "ModeratedConstantAcceleration" => Ok(Self::ModeratedConstantAcceleration),
            "SimpleSCurve" => Ok(Self::SimpleSCurve),
            "Simulated3rdOrderControl" => Ok(Self::Simulated3rdOrderControl),
            "Full3rdOrderControl" => Ok(Self::Full3rdOrderControl),
            other => bail!("invalid motion-control-type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToolpathFeedRate => "ToolpathFeedRate",
            Self::EuclideanAxisLimits => "EuclideanAxisLimits",
            Self::ConstantAcceleration => "ConstantAcceleration",
            Self::ModeratedConstantAcceleration => "ModeratedConstantAcceleration",
            Self::SimpleSCurve => "SimpleSCurve",
            Self::Simulated3rdOrderControl => "Simulated3rdOrderControl",
            Self::Full3rdOrderControl => "Full3rdOrderControl",
        }
    }
}

/// Saved `communications` attribute of `AbstractReferenceDriver`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriverCommunications {
    #[default]
    Serial,
    Tcp,
}

impl DriverCommunications {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "serial" => Ok(Self::Serial),
            "tcp" => Ok(Self::Tcp),
            _ => bail!("invalid communications {value:?}"),
        }
    }

    /// Java saves these enum values in lower case.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Serial => "serial",
            Self::Tcp => "tcp",
        }
    }
}

/// Line ending used by `ReferenceDriverCommunications`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriverLineEnding {
    Cr,
    #[default]
    Lf,
    CrLf,
}

impl DriverLineEnding {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "CR" => Ok(Self::Cr),
            "LF" => Ok(Self::Lf),
            "CRLF" => Ok(Self::CrLf),
            other => bail!("invalid line-ending-type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cr => "CR",
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }

    pub const fn sequence(self) -> &'static str {
        match self {
            Self::Cr => "\r",
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }
}

/// Serial flow control enum from `SerialPortCommunications.FlowControl`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SerialFlowControl {
    #[default]
    Off,
    RtsCts,
    XonXoff,
}

impl SerialFlowControl {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Off" => Ok(Self::Off),
            "RtsCts" => Ok(Self::RtsCts),
            "XonXoff" => Ok(Self::XonXoff),
            other => bail!("invalid flow-control {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::RtsCts => "RtsCts",
            Self::XonXoff => "XonXoff",
        }
    }
}

/// Serial data bits enum from `SerialPortCommunications.DataBits`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SerialDataBits {
    Five,
    Six,
    Seven,
    #[default]
    Eight,
}

impl SerialDataBits {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Five" => Ok(Self::Five),
            "Six" => Ok(Self::Six),
            "Seven" => Ok(Self::Seven),
            "Eight" => Ok(Self::Eight),
            other => bail!("invalid data-bits {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Five => "Five",
            Self::Six => "Six",
            Self::Seven => "Seven",
            Self::Eight => "Eight",
        }
    }

    pub const fn bit_count(self) -> u8 {
        match self {
            Self::Five => 5,
            Self::Six => 6,
            Self::Seven => 7,
            Self::Eight => 8,
        }
    }
}

/// Serial stop bits enum from `SerialPortCommunications.StopBits`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SerialStopBits {
    #[default]
    One,
    OnePointFive,
    Two,
}

impl SerialStopBits {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "One" => Ok(Self::One),
            "OnePointFive" => Ok(Self::OnePointFive),
            "Two" => Ok(Self::Two),
            other => bail!("invalid stop-bits {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::One => "One",
            Self::OnePointFive => "OnePointFive",
            Self::Two => "Two",
        }
    }
}

/// Serial parity enum from `SerialPortCommunications.Parity`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SerialParity {
    #[default]
    None,
    Mark,
    Space,
    Even,
    Odd,
}

impl SerialParity {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "Mark" => Ok(Self::Mark),
            "Space" => Ok(Self::Space),
            "Even" => Ok(Self::Even),
            "Odd" => Ok(Self::Odd),
            other => bail!("invalid parity {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Mark => "Mark",
            Self::Space => "Space",
            Self::Even => "Even",
            Self::Odd => "Odd",
        }
    }
}

/// Saved `<serial>` communications settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverSerialSettings {
    pub line_ending: DriverLineEnding,
    pub port_name: String,
    pub baud: u32,
    pub flow_control: SerialFlowControl,
    pub data_bits: SerialDataBits,
    pub stop_bits: SerialStopBits,
    pub parity: SerialParity,
    pub set_dtr: bool,
    pub set_rts: bool,
}

impl Default for DriverSerialSettings {
    fn default() -> Self {
        Self {
            line_ending: DriverLineEnding::Lf,
            port_name: String::new(),
            baud: 115_200,
            flow_control: SerialFlowControl::Off,
            data_bits: SerialDataBits::Eight,
            stop_bits: SerialStopBits::One,
            parity: SerialParity::None,
            set_dtr: false,
            set_rts: false,
        }
    }
}

/// Saved `<tcp>` communications settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverTcpSettings {
    pub line_ending: DriverLineEnding,
    pub ip_address: String,
    pub port: u16,
}

impl Default for DriverTcpSettings {
    fn default() -> Self {
        Self {
            line_ending: DriverLineEnding::Lf,
            ip_address: "127.0.0.1".to_owned(),
            port: 23,
        }
    }
}

/// Saved `<simulated>` communications settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverSimulatedSettings {
    pub line_ending: DriverLineEnding,
}

impl Default for DriverSimulatedSettings {
    fn default() -> Self {
        Self {
            line_ending: DriverLineEnding::Lf,
        }
    }
}

/// Java `GcodeDriver.CommandType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriverCommandType {
    CommandConfirmRegex,
    PositionReportRegex,
    CommandErrorRegex,
    ConnectCommand,
    EnableCommand,
    DisableCommand,
    PostVisionHomeCommand,
    HomeCommand,
    HomeCompleteRegex,
    SetGlobalOffsetsCommand,
    GetPositionCommand,
    PumpOnCommand,
    PumpOffCommand,
    MoveToCommand,
    MoveToCompleteCommand,
    MoveToCompleteRegex,
    PickCommand,
    PlaceCommand,
    ActuateBooleanCommand,
    ActuateDoubleCommand,
    ActuateStringCommand,
    ActuatorReadCommand,
    ActuatorReadWithDoubleCommand,
    ActuatorReadRegex,
    DelayCommand,
}

impl DriverCommandType {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "COMMAND_CONFIRM_REGEX" => Ok(Self::CommandConfirmRegex),
            "POSITION_REPORT_REGEX" => Ok(Self::PositionReportRegex),
            "COMMAND_ERROR_REGEX" => Ok(Self::CommandErrorRegex),
            "CONNECT_COMMAND" => Ok(Self::ConnectCommand),
            "ENABLE_COMMAND" => Ok(Self::EnableCommand),
            "DISABLE_COMMAND" => Ok(Self::DisableCommand),
            "POST_VISION_HOME_COMMAND" => Ok(Self::PostVisionHomeCommand),
            "HOME_COMMAND" => Ok(Self::HomeCommand),
            "HOME_COMPLETE_REGEX" => Ok(Self::HomeCompleteRegex),
            "SET_GLOBAL_OFFSETS_COMMAND" => Ok(Self::SetGlobalOffsetsCommand),
            "GET_POSITION_COMMAND" => Ok(Self::GetPositionCommand),
            "PUMP_ON_COMMAND" => Ok(Self::PumpOnCommand),
            "PUMP_OFF_COMMAND" => Ok(Self::PumpOffCommand),
            "MOVE_TO_COMMAND" => Ok(Self::MoveToCommand),
            "MOVE_TO_COMPLETE_COMMAND" => Ok(Self::MoveToCompleteCommand),
            "MOVE_TO_COMPLETE_REGEX" => Ok(Self::MoveToCompleteRegex),
            "PICK_COMMAND" => Ok(Self::PickCommand),
            "PLACE_COMMAND" => Ok(Self::PlaceCommand),
            "ACTUATE_BOOLEAN_COMMAND" => Ok(Self::ActuateBooleanCommand),
            "ACTUATE_DOUBLE_COMMAND" => Ok(Self::ActuateDoubleCommand),
            "ACTUATE_STRING_COMMAND" => Ok(Self::ActuateStringCommand),
            "ACTUATOR_READ_COMMAND" => Ok(Self::ActuatorReadCommand),
            "ACTUATOR_READ_WITH_DOUBLE_COMMAND" => Ok(Self::ActuatorReadWithDoubleCommand),
            "ACTUATOR_READ_REGEX" => Ok(Self::ActuatorReadRegex),
            "DELAY_COMMAND" => Ok(Self::DelayCommand),
            other => bail!("invalid command type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CommandConfirmRegex => "COMMAND_CONFIRM_REGEX",
            Self::PositionReportRegex => "POSITION_REPORT_REGEX",
            Self::CommandErrorRegex => "COMMAND_ERROR_REGEX",
            Self::ConnectCommand => "CONNECT_COMMAND",
            Self::EnableCommand => "ENABLE_COMMAND",
            Self::DisableCommand => "DISABLE_COMMAND",
            Self::PostVisionHomeCommand => "POST_VISION_HOME_COMMAND",
            Self::HomeCommand => "HOME_COMMAND",
            Self::HomeCompleteRegex => "HOME_COMPLETE_REGEX",
            Self::SetGlobalOffsetsCommand => "SET_GLOBAL_OFFSETS_COMMAND",
            Self::GetPositionCommand => "GET_POSITION_COMMAND",
            Self::PumpOnCommand => "PUMP_ON_COMMAND",
            Self::PumpOffCommand => "PUMP_OFF_COMMAND",
            Self::MoveToCommand => "MOVE_TO_COMMAND",
            Self::MoveToCompleteCommand => "MOVE_TO_COMPLETE_COMMAND",
            Self::MoveToCompleteRegex => "MOVE_TO_COMPLETE_REGEX",
            Self::PickCommand => "PICK_COMMAND",
            Self::PlaceCommand => "PLACE_COMMAND",
            Self::ActuateBooleanCommand => "ACTUATE_BOOLEAN_COMMAND",
            Self::ActuateDoubleCommand => "ACTUATE_DOUBLE_COMMAND",
            Self::ActuateStringCommand => "ACTUATE_STRING_COMMAND",
            Self::ActuatorReadCommand => "ACTUATOR_READ_COMMAND",
            Self::ActuatorReadWithDoubleCommand => "ACTUATOR_READ_WITH_DOUBLE_COMMAND",
            Self::ActuatorReadRegex => "ACTUATOR_READ_REGEX",
            Self::DelayCommand => "DELAY_COMMAND",
        }
    }

    /// Whether Java accepts a `head-mountable-id` for this command type.
    pub const fn is_head_mountable(self) -> bool {
        matches!(
            self,
            Self::MoveToCommand
                | Self::MoveToCompleteCommand
                | Self::MoveToCompleteRegex
                | Self::PickCommand
                | Self::PlaceCommand
                | Self::ActuateBooleanCommand
                | Self::ActuateDoubleCommand
                | Self::ActuateStringCommand
                | Self::ActuatorReadCommand
                | Self::ActuatorReadWithDoubleCommand
                | Self::ActuatorReadRegex
        )
    }
}

/// One saved `<command>` template of a G-code driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverCommand {
    pub command_type: DriverCommandType,
    pub head_mountable_id: Option<String>,
    pub lines: Vec<String>,
}

impl DriverCommand {
    /// Joined command text, matching Java's `Command.getCommand()`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// Saved `<driver>` entry from `machine.xml`.
///
/// Fields shared by `GcodeDriver` and `GcodeAsyncDriver` are present for all
/// drivers. Non-G-code drivers keep their identity and tolerate unknown
/// elements, so existing configurations with `NullDriver`/`TestDriver` remain
/// loadable.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceDriver {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,

    pub motion_control_type: DriverMotionControlType,
    pub communications: DriverCommunications,
    /// True when the saved driver explicitly named its communications type.
    pub communications_specified: bool,
    /// True when the saved XML contained a `<serial>` communications section.
    pub has_serial_section: bool,
    /// True when the saved XML contained a `<tcp>` communications section.
    pub has_tcp_section: bool,
    pub connection_keep_alive: bool,
    pub sync_initial_location: bool,
    pub allow_unhomed_motion: bool,
    pub serial: DriverSerialSettings,
    pub tcp: DriverTcpSettings,
    pub simulated: DriverSimulatedSettings,

    pub units: LengthUnit,
    pub max_feed_rate: f64,
    /// True when the saved driver explicitly stored a max feed rate.
    pub max_feed_rate_specified: bool,
    pub backlash_offset_x: f64,
    pub backlash_offset_y: f64,
    pub backlash_offset_z: f64,
    pub backlash_offset_r: f64,
    pub non_squareness_factor: f64,
    pub backlash_feed_rate_factor: f64,
    pub timeout_milliseconds: i32,
    /// True when the saved driver explicitly stored a command timeout.
    pub timeout_milliseconds_specified: bool,
    pub connect_wait_time_milliseconds: i32,
    pub dollar_wait_time_milliseconds: i32,
    pub visual_homing_enabled: bool,
    pub backslash_escaped_characters_enabled: bool,
    pub remove_comments: bool,
    pub compress_gcode: bool,
    pub compression_excludes: String,
    pub logging_gcode: bool,
    pub homing_fiducial_location: Location,
    pub supporting_pre_move: bool,
    pub using_letter_variables: bool,
    pub infinity_timeout_milliseconds: i32,
    pub detected_firmware: Option<String>,
    pub reported_axes: Option<String>,
    pub configured_axes: Option<String>,
    pub commands: Vec<DriverCommand>,

    // `GcodeAsyncDriver` settings. Fields keep their Java defaults on plain
    // `GcodeDriver` entries as well.
    pub writer_polling_interval: i64,
    pub writer_queue_timeout: i64,
    pub max_commands_queued: i32,
    pub confirmation_flow_control: bool,
    pub reported_location_confirmation: bool,
    pub interpolation_max_steps: i32,
    pub interpolation_jerk_steps: i32,
    pub interpolation_time_step: f64,
    pub interpolation_min_step: i32,
    pub junction_deviation: Length,

    /// Saved `feed-rate-mm-per-minute` field used by `NullDriver`.
    pub null_driver_feed_rate_mm_per_minute: Option<f64>,

    /// Axes assigned to this driver, from machine `<axes>` entries and any
    /// deprecated nested `<axes>` list.
    pub bound_axis_ids: Vec<String>,
}

impl ReferenceDriver {
    /// Parse a standalone `<driver>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("driver.xml"), source, "driver", |entry| {
            Self::parse(entry, None)
        })
    }

    pub(crate) fn parse(entry: Element<'_, '_>, fallback_id: Option<&str>) -> Result<Self> {
        Self::parse_inner(entry, fallback_id, true)
    }

    /// Parse a driver for callers that validate duplicate commands themselves.
    pub(crate) fn parse_with_duplicate_commands(
        entry: Element<'_, '_>,
        fallback_id: Option<&str>,
    ) -> Result<Self> {
        Self::parse_inner(entry, fallback_id, false)
    }

    fn parse_inner(
        entry: Element<'_, '_>,
        fallback_id: Option<&str>,
        reject_duplicate_commands: bool,
    ) -> Result<Self> {
        let class_name =
            optional_attr(entry, &["class"]).or_else(|| optional_attr(entry, &["class-name"]));
        ensure!(class_name.is_some(), "driver requires class");
        let short_class = class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next());
        let is_gcode = matches!(short_class, Some("GcodeDriver" | "GcodeAsyncDriver"));
        let id = match optional_attr(entry, &["id"]) {
            Some(id) => id,
            None if is_gcode => bail!("driver requires id"),
            None => fallback_id
                .map(str::to_owned)
                .context("driver requires id")?,
        };
        let name = optional_attr(entry, &["name"]);

        let motion_control_type =
            match attr_any(entry, &["motion-control-type", "motionControlType"]) {
                Some(value) => DriverMotionControlType::parse(value)?,
                // Java NullDriver always reports Full3rdOrderControl regardless
                // of any saved motion-control-type attribute.
                None if short_class == Some("NullDriver") => {
                    DriverMotionControlType::Full3rdOrderControl
                }
                None => DriverMotionControlType::default(),
            };
        let communications_specified = attr_any(entry, &["communications"]).is_some();
        let communications = match attr_any(entry, &["communications"]) {
            Some(value) => DriverCommunications::parse(value)?,
            None => DriverCommunications::default(),
        };
        let has_serial_section = child_node(entry, &["serial"]).is_some();
        let has_tcp_section = child_node(entry, &["tcp"]).is_some();
        let connection_keep_alive = bool_attr_any(
            entry,
            &["connection-keep-alive", "connectionKeepAlive"],
            false,
        )?;
        let sync_initial_location = bool_attr_any(
            entry,
            &["sync-initial-location", "syncInitialLocation"],
            false,
        )?;
        let allow_unhomed_motion = bool_attr_any(
            entry,
            &["allow-unhomed-motion", "allowUnhomedMotion"],
            false,
        )?;

        let serial = parse_serial(entry)?;
        let tcp = parse_tcp(entry)?;
        let simulated = parse_simulated(entry)?;

        let units = match attr_any(entry, &["units"]) {
            Some(raw) => {
                LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?
            }
            None => LengthUnit::Millimeters,
        };
        let max_feed_rate_specified = attr_any(entry, &["max-feed-rate", "maxFeedRate"]).is_some();
        let max_feed_rate = number_attr_any(entry, &["max-feed-rate", "maxFeedRate"], 1000.0)?;
        ensure!(
            max_feed_rate >= 0.0,
            "negative driver max-feed-rate {max_feed_rate}"
        );
        let backlash_offset_x =
            number_attr_any(entry, &["backlash-offset-x", "backlashOffsetX"], -1.0)?;
        let backlash_offset_y =
            number_attr_any(entry, &["backlash-offset-y", "backlashOffsetY"], -1.0)?;
        let backlash_offset_z =
            number_attr_any(entry, &["backlash-offset-z", "backlashOffsetZ"], 0.0)?;
        let backlash_offset_r =
            number_attr_any(entry, &["backlash-offset-r", "backlashOffsetR"], 0.0)?;
        let non_squareness_factor = number_attr_any(
            entry,
            &["non-squareness-factor", "nonSquarenessFactor"],
            0.0,
        )?;
        let backlash_feed_rate_factor = number_attr_any(
            entry,
            &["backlash-feed-rate-factor", "backlashFeedRateFactor"],
            0.1,
        )?;
        ensure!(
            backlash_feed_rate_factor >= 0.0,
            "backlash-feed-rate-factor must not be negative"
        );
        let timeout_milliseconds_specified =
            attr_any(entry, &["timeout-milliseconds", "timeoutMilliseconds"]).is_some();
        let timeout_milliseconds = int_attr_any(
            entry,
            &["timeout-milliseconds", "timeoutMilliseconds"],
            20_000,
        )?;
        ensure!(
            timeout_milliseconds > 0,
            "timeout-milliseconds must be positive"
        );
        let connect_wait_time_milliseconds = int_attr_any(
            entry,
            &[
                "connect-wait-time-milliseconds",
                "connectWaitTimeMilliseconds",
            ],
            3_000,
        )?;
        ensure!(
            connect_wait_time_milliseconds >= 0,
            "connect-wait-time-milliseconds must not be negative"
        );
        let dollar_wait_time_milliseconds = int_attr_any(
            entry,
            &[
                "dollar-wait-time-milliseconds",
                "dollarWaitTimeMilliseconds",
            ],
            50,
        )?;
        ensure!(
            dollar_wait_time_milliseconds >= 0,
            "dollar-wait-time-milliseconds must not be negative"
        );
        let visual_homing_enabled = bool_attr_any(
            entry,
            &["visual-homing-enabled", "visualHomingEnabled"],
            true,
        )?;
        let backslash_escaped_characters_enabled = bool_attr_any(
            entry,
            &[
                "backslash-escaped-characters-enabled",
                "backslashEscapedCharactersEnabled",
            ],
            false,
        )?;
        let remove_comments = bool_attr_any(entry, &["remove-comments", "removeComments"], false)?;
        let compress_gcode = bool_attr_any(entry, &["compress-gcode", "compressGcode"], false)?;
        let compression_excludes =
            string_attr_any(entry, &["compression-excludes", "compressionExcludes"])
                .unwrap_or_else(|| "[]\"".to_owned());
        let logging_gcode = bool_attr_any(entry, &["logging-gcode", "loggingGcode"], false)?;
        let homing_fiducial_location = child_location_any(
            entry,
            &["homing-fiducial-location", "homingFiducialLocation"],
            Location::origin(),
        )?;
        let supporting_pre_move =
            bool_attr_any(entry, &["supporting-pre-move", "supportingPreMove"], false)?;
        let using_letter_variables = bool_attr_any(
            entry,
            &["using-letter-variables", "usingLetterVariables"],
            true,
        )?;
        ensure!(
            !(using_letter_variables && supporting_pre_move),
            "configuration error: cannot enable both using-letter-variables and supporting-pre-move"
        );
        let infinity_timeout_milliseconds = int_attr_any(
            entry,
            &[
                "infinity-timeout-milliseconds",
                "infinityTimeoutMilliseconds",
            ],
            60_000,
        )?;
        ensure!(
            infinity_timeout_milliseconds > 0,
            "infinity-timeout-milliseconds must be positive"
        );
        let detected_firmware = child_text_any(entry, &["detected-firmware", "detectedFirmware"]);
        let reported_axes = child_text_any(entry, &["reported-axes", "reportedAxes"]);
        let configured_axes = child_text_any(entry, &["configured-axes", "configuredAxes"]);
        let commands = parse_commands(entry, reject_duplicate_commands)?;

        let writer_polling_interval = int_attr_any_wide(
            entry,
            &["writer-polling-interval", "writerPollingInterval"],
            100,
        )?;
        ensure!(
            writer_polling_interval > 0,
            "writer-polling-interval must be positive"
        );
        let writer_queue_timeout = int_attr_any_wide(
            entry,
            &["writer-queue-timeout", "writerQueueTimeout"],
            60_000,
        )?;
        ensure!(
            writer_queue_timeout > 0,
            "writer-queue-timeout must be positive"
        );
        let max_commands_queued =
            int_attr_any(entry, &["max-commands-queued", "maxCommandsQueued"], 1_000)?;
        ensure!(
            max_commands_queued > 0,
            "max-commands-queued must be positive"
        );
        let confirmation_flow_control = bool_attr_any(
            entry,
            &["confirmation-flow-control", "confirmationFlowControl"],
            true,
        )?;
        let reported_location_confirmation = bool_attr_any(
            entry,
            &[
                "reported-location-confirmation",
                "reportedLocationConfirmation",
            ],
            true,
        )?;
        let interpolation_max_steps = int_attr_any(
            entry,
            &["interpolation-max-steps", "interpolationMaxSteps"],
            32,
        )?;
        ensure!(
            interpolation_max_steps > 0,
            "interpolation-max-steps must be positive"
        );
        let interpolation_jerk_steps = int_attr_any(
            entry,
            &["interpolation-jerk-steps", "interpolationJerkSteps"],
            4,
        )?;
        ensure!(
            interpolation_jerk_steps >= 0,
            "interpolation-jerk-steps must not be negative"
        );
        let interpolation_time_step = number_attr_any(
            entry,
            &["interpolation-time-step", "interpolationTimeStep"],
            0.001,
        )?;
        ensure!(
            interpolation_time_step > 0.0,
            "interpolation-time-step must be positive"
        );
        let interpolation_min_step = int_attr_any(
            entry,
            &["interpolation-min-step", "interpolationMinStep"],
            16,
        )?;
        ensure!(
            interpolation_min_step > 0,
            "interpolation-min-step must be positive"
        );
        let junction_deviation =
            child_length_any(entry, &["junction-deviation", "junctionDeviation"])?
                .unwrap_or_else(|| Length::new(0.02, LengthUnit::Millimeters));

        let null_driver_feed_rate_mm_per_minute =
            match attr_any(entry, &["feed-rate-mm-per-minute", "feedRateMmPerMinute"]) {
                Some(raw) => {
                    let value = raw
                        .trim()
                        .parse::<f64>()
                        .with_context(|| format!("invalid feed-rate-mm-per-minute {raw:?}"))?;
                    ensure!(value.is_finite(), "non-finite feed-rate-mm-per-minute");
                    ensure!(value >= 0.0, "feed-rate-mm-per-minute must not be negative");
                    Some(value)
                }
                None => None,
            };

        let bound_axis_ids = parse_nested_axes(entry)?;

        Ok(Self {
            id,
            name,
            class_name,
            motion_control_type,
            communications,
            communications_specified,
            has_serial_section,
            has_tcp_section,
            connection_keep_alive,
            sync_initial_location,
            allow_unhomed_motion,
            serial,
            tcp,
            simulated,
            units,
            max_feed_rate,
            max_feed_rate_specified,
            backlash_offset_x,
            backlash_offset_y,
            backlash_offset_z,
            backlash_offset_r,
            non_squareness_factor,
            backlash_feed_rate_factor,
            timeout_milliseconds,
            timeout_milliseconds_specified,
            connect_wait_time_milliseconds,
            dollar_wait_time_milliseconds,
            visual_homing_enabled,
            backslash_escaped_characters_enabled,
            remove_comments,
            compress_gcode,
            compression_excludes,
            logging_gcode,
            homing_fiducial_location,
            supporting_pre_move,
            using_letter_variables,
            infinity_timeout_milliseconds,
            detected_firmware,
            reported_axes,
            configured_axes,
            commands,
            writer_polling_interval,
            writer_queue_timeout,
            max_commands_queued,
            confirmation_flow_control,
            reported_location_confirmation,
            interpolation_max_steps,
            interpolation_jerk_steps,
            interpolation_time_step,
            interpolation_min_step,
            junction_deviation,
            null_driver_feed_rate_mm_per_minute,
            bound_axis_ids,
        })
    }

    pub fn short_class_name(&self) -> Option<&str> {
        self.class_name
            .as_deref()
            .and_then(|class| class.rsplit('.').next())
    }

    pub fn is_gcode_driver(&self) -> bool {
        matches!(
            self.short_class_name(),
            Some("GcodeDriver" | "GcodeAsyncDriver")
        )
    }

    pub fn is_async_gcode_driver(&self) -> bool {
        self.short_class_name() == Some("GcodeAsyncDriver")
    }

    pub fn is_null_driver(&self) -> bool {
        self.short_class_name() == Some("NullDriver")
    }

    /// Java `NullDriver.feedRateMmPerMinute` with its 5000 mm/min default.
    pub fn null_driver_feed_rate_mm_per_minute(&self) -> f64 {
        self.null_driver_feed_rate_mm_per_minute.unwrap_or(5000.0)
    }

    /// Look up a command for a head-mountable, falling back to a wildcard or
    /// unrestricted entry, matching Java's command lookup order.
    pub fn command(&self, kind: DriverCommandType, mount: &str) -> Option<&DriverCommand> {
        self.commands
            .iter()
            .find(|command| {
                command.command_type == kind && command.head_mountable_id.as_deref() == Some(mount)
            })
            .or_else(|| {
                self.commands.iter().find(|command| {
                    command.command_type == kind
                        && matches!(command.head_mountable_id.as_deref(), None | Some("*"))
                })
            })
    }
}

impl Identifiable for ReferenceDriver {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceDriver {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn parse_serial(entry: Element<'_, '_>) -> Result<DriverSerialSettings> {
    let mut serial = DriverSerialSettings::default();
    if let Some(node) = child_node(entry, &["serial"]) {
        serial.line_ending = match attr_any(node, &["line-ending-type", "lineEndingType"]) {
            Some(value) => DriverLineEnding::parse(value)?,
            None => DriverLineEnding::default(),
        };
        serial.port_name = string_attr_any(node, &["port-name", "portName"]).unwrap_or_default();
        let baud = int_attr_any(node, &["baud"], 115_200)?;
        ensure!(baud > 0, "baud rate must be positive");
        serial.baud = u32::try_from(baud).context("baud rate is out of range")?;
        serial.flow_control = match attr_any(node, &["flow-control", "flowControl"]) {
            Some(value) => SerialFlowControl::parse(value)?,
            None => SerialFlowControl::default(),
        };
        serial.data_bits = match attr_any(node, &["data-bits", "dataBits"]) {
            Some(value) => SerialDataBits::parse(value)?,
            None => SerialDataBits::default(),
        };
        serial.stop_bits = match attr_any(node, &["stop-bits", "stopBits"]) {
            Some(value) => SerialStopBits::parse(value)?,
            None => SerialStopBits::default(),
        };
        serial.parity = match attr_any(node, &["parity"]) {
            Some(value) => SerialParity::parse(value)?,
            None => SerialParity::default(),
        };
        serial.set_dtr = bool_attr_any(node, &["set-dtr", "setDtr"], false)?;
        serial.set_rts = bool_attr_any(node, &["set-rts", "setRts"], false)?;
    }

    // Java `AbstractReferenceDriver.commit` migrates top-level legacy serial
    // attributes into the nested communications settings when port-name is set.
    if let Some(port_name) = optional_attr(entry, &["port-name", "portName"]) {
        serial.port_name = port_name;
        if let Some(raw) = attr_any(entry, &["baud"]) {
            let baud = raw
                .trim()
                .parse::<i32>()
                .with_context(|| format!("invalid baud {raw:?}"))?;
            ensure!(baud > 0, "baud rate must be positive");
            serial.baud = u32::try_from(baud).context("baud rate is out of range")?;
        }
        if let Some(value) = attr_any(entry, &["flow-control", "flowControl"]) {
            serial.flow_control = SerialFlowControl::parse(value)?;
        }
        if let Some(value) = attr_any(entry, &["data-bits", "dataBits"]) {
            serial.data_bits = SerialDataBits::parse(value)?;
        }
        if let Some(value) = attr_any(entry, &["stop-bits", "stopBits"]) {
            serial.stop_bits = SerialStopBits::parse(value)?;
        }
        if let Some(value) = attr_any(entry, &["parity"]) {
            serial.parity = SerialParity::parse(value)?;
        }
        if attr_any(entry, &["set-dtr", "setDtr"]).is_some() {
            serial.set_dtr = bool_attr_any(entry, &["set-dtr", "setDtr"], false)?;
        }
        if attr_any(entry, &["set-rts", "setRts"]).is_some() {
            serial.set_rts = bool_attr_any(entry, &["set-rts", "setRts"], false)?;
        }
    }
    Ok(serial)
}

fn parse_tcp(entry: Element<'_, '_>) -> Result<DriverTcpSettings> {
    let mut tcp = DriverTcpSettings::default();
    let Some(node) = child_node(entry, &["tcp"]) else {
        return Ok(tcp);
    };
    tcp.line_ending = match attr_any(node, &["line-ending-type", "lineEndingType"]) {
        Some(value) => DriverLineEnding::parse(value)?,
        None => DriverLineEnding::default(),
    };
    tcp.ip_address =
        string_attr_any(node, &["ip-address", "ipAddress"]).unwrap_or_else(|| "127.0.0.1".into());
    let port = int_attr_any(node, &["port"], 23)?;
    ensure!(
        (1..=65_535).contains(&port),
        "TCP port must be between 1 and 65535"
    );
    tcp.port = u16::try_from(port).context("TCP port is out of range")?;
    Ok(tcp)
}

fn parse_simulated(entry: Element<'_, '_>) -> Result<DriverSimulatedSettings> {
    let mut simulated = DriverSimulatedSettings::default();
    if let Some(node) = child_node(entry, &["simulated"]) {
        simulated.line_ending = match attr_any(node, &["line-ending-type", "lineEndingType"]) {
            Some(value) => DriverLineEnding::parse(value)?,
            None => DriverLineEnding::default(),
        };
    }
    Ok(simulated)
}

fn parse_commands(
    entry: Element<'_, '_>,
    reject_duplicate_commands: bool,
) -> Result<Vec<DriverCommand>> {
    let mut commands = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for node in entry
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("command"))
    {
        let raw = xml::required(node, "type")?;
        let command_type = DriverCommandType::parse(raw)?;
        let head_mountable_id = optional_attr(node, &["head-mountable-id", "headMountableId"]);
        if reject_duplicate_commands {
            ensure!(
                seen.insert((command_type, head_mountable_id.clone())),
                "duplicate {} for {head_mountable_id:?}",
                command_type.as_str()
            );
        }
        let lines = node
            .children()
            .filter(|child| child.is_element() && child.has_tag_name("text"))
            .filter_map(|child| child.text())
            .map(str::to_owned)
            .collect();
        commands.push(DriverCommand {
            command_type,
            head_mountable_id,
            lines,
        });
    }
    Ok(commands)
}

fn parse_nested_axes(entry: Element<'_, '_>) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for axes in entry
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("axes"))
    {
        for axis in axes
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("axis"))
        {
            if let Some(id) = optional_attr(axis, &["id"]) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
    }
    Ok(ids)
}

fn attr_any<'a>(node: Element<'a, '_>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| node.attribute(*name))
}

fn optional_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    attr_any(node, names)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn string_attr_any(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    attr_any(node, names).map(str::to_owned)
}

fn bool_attr_any(node: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    match attr_any(node, names) {
        Some(value) => xml::boolean(value).with_context(|| format!("invalid {}", names[0])),
        None => Ok(fallback),
    }
}

fn int_attr_any(node: Element<'_, '_>, names: &[&str], fallback: i32) -> Result<i32> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i32>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn int_attr_any_wide(node: Element<'_, '_>, names: &[&str], fallback: i64) -> Result<i64> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}

fn number_attr_any(node: Element<'_, '_>, names: &[&str], fallback: f64) -> Result<f64> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(value)
}

fn child_node<'a, 'input>(
    parent: Element<'a, 'input>,
    names: &[&str],
) -> Option<Element<'a, 'input>> {
    parent
        .children()
        .find(|node| node.is_element() && names.iter().any(|name| node.has_tag_name(*name)))
}

fn child_text_any(parent: Element<'_, '_>, names: &[&str]) -> Option<String> {
    child_node(parent, names)
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn parse_length_node(node: Element<'_, '_>) -> Result<Length> {
    let units = match node.attribute("units") {
        Some(raw) => LengthUnit::parse(raw).with_context(|| format!("invalid units {raw:?}"))?,
        None => LengthUnit::Millimeters,
    };
    let raw = match node.attribute("value") {
        Some(raw) => raw,
        None => node.text().map(str::trim).unwrap_or("0"),
    };
    let value = if raw.trim().is_empty() {
        0.0
    } else {
        raw.trim()
            .parse::<f64>()
            .with_context(|| format!("invalid length value {raw:?}"))?
    };
    ensure!(value.is_finite(), "non-finite length value");
    Ok(Length::new(value, units))
}

fn child_length_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<Length>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    parse_length_node(node)
        .map(Some)
        .with_context(|| format!("invalid {}", names[0]))
}

fn child_location_any(
    parent: Element<'_, '_>,
    names: &[&str],
    fallback: Location,
) -> Result<Location> {
    let Some(node) = child_node(parent, names) else {
        return Ok(fallback);
    };
    parse_location_node(node).with_context(|| format!("invalid {}", names[0]))
}
