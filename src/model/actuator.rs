//! Actuator configuration model ported from
//! `org.openpnp.machine.reference.ReferenceActuator`,
//! `org.openpnp.spi.base.AbstractActuator` and the saved head-mountable fields
//! from `org.openpnp.spi.base.AbstractHeadMountable`.
//!
//! The model covers saved configuration, driver assignment, value types,
//! on/off defaults, coordination, interlock monitor settings, profiles,
//! machine-state actuation and head offsets. Runtime actuation stays in the
//! driver and controller modules.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::placement::parse_location_node;
use super::{Identifiable, Length, LengthUnit, Location, Named};
use crate::xml::{self, Element};

/// Primary saved value type of an actuator.
///
/// Mirrors `org.openpnp.spi.Actuator.ActuatorValueType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActuatorValueType {
    Double,
    #[default]
    Boolean,
    String,
    Profile,
}

impl ActuatorValueType {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Double" => Ok(Self::Double),
            "Boolean" => Ok(Self::Boolean),
            "String" => Ok(Self::String),
            "Profile" => Ok(Self::Profile),
            other => bail!("invalid value-type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Double => "Double",
            Self::Boolean => "Boolean",
            Self::String => "String",
            Self::Profile => "Profile",
        }
    }
}

/// Action applied to an actuator when the machine changes state.
///
/// Mirrors `ReferenceActuator.MachineStateActuation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineStateActuation {
    LeaveAsIs,
    AssumeUnknown,
    AssumeActuatedOff,
    AssumeActuatedOn,
    ActuateOff,
    ActuateOn,
}

impl MachineStateActuation {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "LeaveAsIs" => Ok(Self::LeaveAsIs),
            "AssumeUnknown" => Ok(Self::AssumeUnknown),
            "AssumeActuatedOff" => Ok(Self::AssumeActuatedOff),
            "AssumeActuatedOn" => Ok(Self::AssumeActuatedOn),
            "ActuateOff" => Ok(Self::ActuateOff),
            "ActuateOn" => Ok(Self::ActuateOn),
            other => bail!("invalid machine-state actuation {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LeaveAsIs => "LeaveAsIs",
            Self::AssumeUnknown => "AssumeUnknown",
            Self::AssumeActuatedOff => "AssumeActuatedOff",
            Self::AssumeActuatedOn => "AssumeActuatedOn",
            Self::ActuateOff => "ActuateOff",
            Self::ActuateOn => "ActuateOn",
        }
    }
}

/// Coordination mode before or after an actuator operation.
///
/// Mirrors `AbstractActuator.ActuatorCoordinationEnumType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActuatorCoordination {
    None,
    CommandStillstand,
    WaitForStillstand,
    WaitForUnconditionalCoordination,
}

impl ActuatorCoordination {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "CommandStillstand" => Ok(Self::CommandStillstand),
            "WaitForStillstand" => Ok(Self::WaitForStillstand),
            "WaitForUnconditionalCoordination" => Ok(Self::WaitForUnconditionalCoordination),
            other => bail!("invalid actuator coordination {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::CommandStillstand => "CommandStillstand",
            Self::WaitForStillstand => "WaitForStillstand",
            Self::WaitForUnconditionalCoordination => "WaitForUnconditionalCoordination",
        }
    }
}

/// Condition monitored by an interlock actuator.
///
/// Mirrors `ActuatorInterlockMonitor.InterlockType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActuatorInterlockType {
    None,
    SignalAxesMoving,
    SignalAxesStandingStill,
    SignalAxesInsideSafeZone,
    SignalAxesOutsideSafeZone,
    SignalAxesParked,
    SignalAxesUnparked,
    ConfirmInRangeBeforeAxesMove,
    ConfirmInRangeAfterAxesMove,
    ConfirmMatchBeforeAxesMove,
    ConfirmMatchAfterAxesMove,
}

impl ActuatorInterlockType {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "SignalAxesMoving" => Ok(Self::SignalAxesMoving),
            "SignalAxesStandingStill" => Ok(Self::SignalAxesStandingStill),
            "SignalAxesInsideSafeZone" => Ok(Self::SignalAxesInsideSafeZone),
            "SignalAxesOutsideSafeZone" => Ok(Self::SignalAxesOutsideSafeZone),
            "SignalAxesParked" => Ok(Self::SignalAxesParked),
            "SignalAxesUnparked" => Ok(Self::SignalAxesUnparked),
            "ConfirmInRangeBeforeAxesMove" => Ok(Self::ConfirmInRangeBeforeAxesMove),
            "ConfirmInRangeAfterAxesMove" => Ok(Self::ConfirmInRangeAfterAxesMove),
            "ConfirmMatchBeforeAxesMove" => Ok(Self::ConfirmMatchBeforeAxesMove),
            "ConfirmMatchAfterAxesMove" => Ok(Self::ConfirmMatchAfterAxesMove),
            other => bail!("invalid interlock-type {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::SignalAxesMoving => "SignalAxesMoving",
            Self::SignalAxesStandingStill => "SignalAxesStandingStill",
            Self::SignalAxesInsideSafeZone => "SignalAxesInsideSafeZone",
            Self::SignalAxesOutsideSafeZone => "SignalAxesOutsideSafeZone",
            Self::SignalAxesParked => "SignalAxesParked",
            Self::SignalAxesUnparked => "SignalAxesUnparked",
            Self::ConfirmInRangeBeforeAxesMove => "ConfirmInRangeBeforeAxesMove",
            Self::ConfirmInRangeAfterAxesMove => "ConfirmInRangeAfterAxesMove",
            Self::ConfirmMatchBeforeAxesMove => "ConfirmMatchBeforeAxesMove",
            Self::ConfirmMatchAfterAxesMove => "ConfirmMatchAfterAxesMove",
        }
    }

    /// True when the confirmation value is read as a double.
    pub const fn is_reading_double(self) -> bool {
        matches!(
            self,
            Self::ConfirmInRangeBeforeAxesMove | Self::ConfirmInRangeAfterAxesMove
        )
    }

    /// True when the confirmation value is read as a string.
    pub const fn is_reading_string(self) -> bool {
        matches!(
            self,
            Self::ConfirmMatchBeforeAxesMove | Self::ConfirmMatchAfterAxesMove
        )
    }
}

/// Saved conditional actuator state.
///
/// Mirrors `ActuatorInterlockMonitor.ActuatorState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActuatorState {
    SwitchedOff,
    SwitchedJustOff,
    #[default]
    SwitchedOn,
    SwitchedJustOn,
    SwitchedOffOrUnknown,
    SwitchedJustOffOrUnknown,
    SwitchedOnOrUnknown,
    SwitchedJustOnOrUnknown,
}

impl ActuatorState {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "SwitchedOff" => Ok(Self::SwitchedOff),
            "SwitchedJustOff" => Ok(Self::SwitchedJustOff),
            "SwitchedOn" => Ok(Self::SwitchedOn),
            "SwitchedJustOn" => Ok(Self::SwitchedJustOn),
            "SwitchedOffOrUnknown" => Ok(Self::SwitchedOffOrUnknown),
            "SwitchedJustOffOrUnknown" => Ok(Self::SwitchedJustOffOrUnknown),
            "SwitchedOnOrUnknown" => Ok(Self::SwitchedOnOrUnknown),
            "SwitchedJustOnOrUnknown" => Ok(Self::SwitchedJustOnOrUnknown),
            other => bail!("invalid conditional-actuator-state {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SwitchedOff => "SwitchedOff",
            Self::SwitchedJustOff => "SwitchedJustOff",
            Self::SwitchedOn => "SwitchedOn",
            Self::SwitchedJustOn => "SwitchedJustOn",
            Self::SwitchedOffOrUnknown => "SwitchedOffOrUnknown",
            Self::SwitchedJustOffOrUnknown => "SwitchedJustOffOrUnknown",
            Self::SwitchedOnOrUnknown => "SwitchedOnOrUnknown",
            Self::SwitchedJustOnOrUnknown => "SwitchedJustOnOrUnknown",
        }
    }

    pub const fn may_be_on(self) -> bool {
        matches!(
            self,
            Self::SwitchedOn | Self::SwitchedJustOn | Self::SwitchedOnOrUnknown
        )
    }

    pub const fn must_be_known(self) -> bool {
        matches!(
            self,
            Self::SwitchedOn | Self::SwitchedJustOn | Self::SwitchedOff | Self::SwitchedJustOff
        )
    }

    pub const fn just_changed(self) -> bool {
        matches!(
            self,
            Self::SwitchedJustOn
                | Self::SwitchedJustOff
                | Self::SwitchedJustOnOrUnknown
                | Self::SwitchedJustOffOrUnknown
        )
    }
}

/// One saved profile value. Java stores a generic `Object`; the serialized
/// class name and text are retained so unknown profile values stay readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActuatorProfileValue {
    pub class_name: Option<String>,
    pub value: String,
}

/// One named actuator profile.
///
/// Mirrors `ReferenceActuatorProfiles.Profile`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActuatorProfile {
    pub name: String,
    pub default_on: bool,
    pub default_off: bool,
    pub value1: Option<ActuatorProfileValue>,
    pub value2: Option<ActuatorProfileValue>,
    pub value3: Option<ActuatorProfileValue>,
    pub value4: Option<ActuatorProfileValue>,
    pub value5: Option<ActuatorProfileValue>,
    pub value6: Option<ActuatorProfileValue>,
}

impl ActuatorProfile {
    /// Return the saved value for actuator column `1..=6`.
    pub fn value(&self, actuator_number: usize) -> Option<&ActuatorProfileValue> {
        match actuator_number {
            1 => self.value1.as_ref(),
            2 => self.value2.as_ref(),
            3 => self.value3.as_ref(),
            4 => self.value4.as_ref(),
            5 => self.value5.as_ref(),
            6 => self.value6.as_ref(),
            _ => None,
        }
    }
}

/// Saved `ReferenceActuatorProfiles` with optional linked actuators.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActuatorProfiles {
    pub actuator1_id: Option<String>,
    pub actuator2_id: Option<String>,
    pub actuator3_id: Option<String>,
    pub actuator4_id: Option<String>,
    pub actuator5_id: Option<String>,
    pub actuator6_id: Option<String>,
    pub profiles: Vec<ActuatorProfile>,
}

impl ActuatorProfiles {
    pub fn profile(&self, name: &str) -> Option<&ActuatorProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.name == name.trim())
    }

    pub fn default_on_profile(&self) -> Option<&ActuatorProfile> {
        self.profiles.iter().find(|profile| profile.default_on)
    }

    pub fn default_off_profile(&self) -> Option<&ActuatorProfile> {
        self.profiles.iter().find(|profile| profile.default_off)
    }

    pub fn profile_names(&self) -> Vec<&str> {
        self.profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect()
    }

    pub fn actuator_id(&self, actuator_number: usize) -> Option<&str> {
        match actuator_number {
            1 => self.actuator1_id.as_deref(),
            2 => self.actuator2_id.as_deref(),
            3 => self.actuator3_id.as_deref(),
            4 => self.actuator4_id.as_deref(),
            5 => self.actuator5_id.as_deref(),
            6 => self.actuator6_id.as_deref(),
            _ => None,
        }
    }
}

/// Saved `ActuatorInterlockMonitor` settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ActuatorInterlockMonitor {
    pub interlock_type: Option<ActuatorInterlockType>,
    pub interlock_axis1_id: Option<String>,
    pub interlock_axis2_id: Option<String>,
    pub interlock_axis3_id: Option<String>,
    pub interlock_axis4_id: Option<String>,
    pub confirmation_good_min: f64,
    pub confirmation_good_max: f64,
    pub confirmation_pattern: Option<String>,
    pub confirmation_by_regex: bool,
    pub conditional_actuator_id: Option<String>,
    pub conditional_actuator_state: ActuatorState,
    pub conditional_speed_min: f64,
    pub conditional_speed_max: f64,
}

/// Saved `<actuator>` entry from `machine.xml` or a head's `<actuators>`.
///
/// Common fields mirror `ReferenceActuator`, `AbstractActuator` and
/// `AbstractHeadMountable`. Unknown elements remain readable because parsing
/// is tolerant of future or legacy XML additions.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceActuator {
    pub id: String,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub head_id: Option<String>,
    pub version: f64,
    pub value_type: ActuatorValueType,
    pub value_type_confirmed: bool,
    pub default_on_double: f64,
    pub default_on_string: String,
    pub default_off_double: f64,
    pub default_off_string: String,
    pub interlock_actuator: bool,
    pub interlock_monitor: Option<ActuatorInterlockMonitor>,
    pub driver_id: Option<String>,
    pub coordinated_before_actuate: bool,
    pub coordinated_after_actuate: bool,
    pub coordinated_before_read: bool,
    pub coordinated_before_actuate_enum: ActuatorCoordination,
    pub coordinated_after_actuate_enum: ActuatorCoordination,
    pub coordinated_before_read_enum: ActuatorCoordination,
    pub axis_x_id: Option<String>,
    pub axis_y_id: Option<String>,
    pub axis_z_id: Option<String>,
    pub axis_rotation_id: Option<String>,
    pub head_offsets: Location,
    pub safe_z: Option<Length>,
    pub enabled_actuation: MachineStateActuation,
    pub homed_actuation: MachineStateActuation,
    pub disabled_actuation: MachineStateActuation,
    pub index: i32,
    pub actuator_profiles: Option<ActuatorProfiles>,

    // `HttpActuator` saved URLs and read expression.
    pub http_on_url: String,
    pub http_off_url: String,
    pub http_param_url: String,
    pub http_read_url: String,
    pub http_regex: String,

    // `ScriptActuator` script name.
    pub script_name: String,

    // `ThermistorToLinearSensorActuator` inversion/scaling parameters.
    pub thermistor_a: f64,
    pub thermistor_b: f64,
    pub thermistor_c: f64,
    pub thermistor_adc_max: f64,
    pub thermistor_v_ref: f64,
    pub thermistor_r1: f64,
    pub thermistor_r2: f64,
    pub thermistor_scale: f64,
    pub thermistor_offset: f64,
}

impl ReferenceActuator {
    /// Parse a standalone `<actuator>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("actuator.xml"), source, "actuator", |entry| {
            Self::parse_with_head(entry, None)
        })
    }

    pub(crate) fn parse_with_head(entry: Element<'_, '_>, head_id: Option<String>) -> Result<Self> {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "actuator requires an ID");
        let name = optional_attr(entry, &["name"]);
        let class_name = optional_attr(entry, &["class"]);

        let version = number_attr_any(entry, &["version"], 1.0)?;
        ensure!(version >= 0.0, "actuator version must not be negative");
        let value_type = match attr_any(entry, &["value-type", "valueType"]) {
            Some(value) => ActuatorValueType::parse(value)?,
            None => ActuatorValueType::default(),
        };
        let value_type_confirmed = bool_attr_any(
            entry,
            &["value-type-confirmed", "valueTypeConfirmed"],
            false,
        )?;
        let default_on_double =
            number_attr_any(entry, &["default-on-double", "defaultOnDouble"], 0.0)?;
        let default_on_string = string_attr_any(entry, &["default-on-string", "defaultOnString"]);
        let default_off_double =
            number_attr_any(entry, &["default-off-double", "defaultOffDouble"], 0.0)?;
        let default_off_string =
            string_attr_any(entry, &["default-off-string", "defaultOffString"]);
        let interlock_actuator =
            bool_attr_any(entry, &["interlock-actuator", "interlockActuator"], false)?;
        let interlock_monitor = child_node(entry, &["interlock-monitor", "interlockMonitor"])
            .map(parse_interlock_monitor)
            .transpose()
            .context("invalid interlock-monitor")?;
        let driver_id = optional_attr(entry, &["driver-id", "driverId"]);

        let coordinated_before_actuate = bool_attr_any(
            entry,
            &["coordinated-before-actuate", "coordinatedBeforeActuate"],
            true,
        )?;
        let coordinated_after_actuate = bool_attr_any(
            entry,
            &["coordinated-after-actuate", "coordinatedAfterActuate"],
            false,
        )?;
        let coordinated_before_read = bool_attr_any(
            entry,
            &["coordinated-before-read", "coordinatedBeforeRead"],
            true,
        )?;

        // Java migrates the deprecated boolean coordination flags for
        // version < 1.1; explicit enum attributes take precedence.
        let coordination = |enum_names: &[&str],
                            legacy: bool,
                            legacy_on: ActuatorCoordination,
                            default: ActuatorCoordination|
         -> Result<ActuatorCoordination> {
            if let Some(raw) = attr_any(entry, enum_names) {
                return ActuatorCoordination::parse(raw);
            }
            if version < 1.1 {
                Ok(if legacy {
                    legacy_on
                } else {
                    ActuatorCoordination::None
                })
            } else {
                Ok(default)
            }
        };
        let coordinated_before_actuate_enum = coordination(
            &[
                "coordinated-before-actuate-enum",
                "coordinatedBeforeActuateEnum",
            ],
            coordinated_before_actuate,
            ActuatorCoordination::WaitForStillstand,
            ActuatorCoordination::WaitForStillstand,
        )?;
        let coordinated_after_actuate_enum = coordination(
            &[
                "coordinated-after-actuate-enum",
                "coordinatedAfterActuateEnum",
            ],
            coordinated_after_actuate,
            ActuatorCoordination::WaitForUnconditionalCoordination,
            ActuatorCoordination::None,
        )?;
        let coordinated_before_read_enum = coordination(
            &["coordinated-before-read-enum", "coordinatedBeforeReadEnum"],
            coordinated_before_read,
            ActuatorCoordination::WaitForStillstand,
            ActuatorCoordination::WaitForStillstand,
        )?;

        let axis_x_id = optional_attr(entry, &["axis-X-id", "axis-x-id", "axisXId"]);
        let axis_y_id = optional_attr(entry, &["axis-Y-id", "axis-y-id", "axisYId"]);
        let axis_z_id = optional_attr(entry, &["axis-Z-id", "axis-z-id", "axisZId"]);
        let axis_rotation_id = optional_attr(
            entry,
            &["axis-rotation-id", "axis-Rotation-id", "axisRotationId"],
        );
        let head_offsets =
            child_location_any(entry, &["head-offsets", "headOffsets"], Location::origin())?;
        let safe_z = child_length_any(entry, &["safe-z", "safeZ"])?;

        let enabled_actuation = machine_state_attr(
            entry,
            &["enabled-actuation", "enabledActuation"],
            MachineStateActuation::AssumeUnknown,
        )?;
        let homed_actuation = machine_state_attr(
            entry,
            &["homed-actuation", "homedActuation"],
            MachineStateActuation::LeaveAsIs,
        )?;
        let disabled_actuation = machine_state_attr(
            entry,
            &["disabled-actuation", "disabledActuation"],
            MachineStateActuation::LeaveAsIs,
        )?;
        let index = int_attr_any(entry, &["index"], 0)?;

        let actuator_profiles = child_node(entry, &["actuator-profiles", "actuatorProfiles"])
            .map(parse_actuator_profiles)
            .transpose()
            .context("invalid actuator-profiles")?;

        // `HttpActuator` elements. SimpleXML hyphenates camel-case field names,
        // but both spellings appear in saved configurations.
        let http_on_url = child_string_any(entry, &["on-url", "onUrl"])?.unwrap_or_default();
        let http_off_url = child_string_any(entry, &["off-url", "offUrl"])?.unwrap_or_default();
        let http_param_url =
            child_string_any(entry, &["param-url", "paramUrl"])?.unwrap_or_default();
        let http_read_url = child_string_any(entry, &["read-url", "readUrl"])?.unwrap_or_default();
        let http_regex = child_string_any(entry, &["regex"])?.unwrap_or_default();

        // `ScriptActuator` script name. The Rust port keeps the field readable
        // but rejects script execution because no script engine is ported.
        let script_name =
            child_string_any(entry, &["script-name", "scriptName"])?.unwrap_or_default();

        // `ThermistorToLinearSensorActuator` defaults from the Java class.
        let thermistor_a = number_attr_any(entry, &["a"], 0.000722378300319346)?;
        let thermistor_b = number_attr_any(entry, &["b"], 0.000216301852054578)?;
        let thermistor_c = number_attr_any(entry, &["c"], 9.2641025635702e-08)?;
        let thermistor_adc_max = number_attr_any(entry, &["adc-max", "adcMax"], 4095.0)?;
        let thermistor_v_ref = number_attr_any(entry, &["v-ref", "vRef", "vref"], 3.3)?;
        let thermistor_r1 = number_attr_any(entry, &["r1"], 0.0)?;
        let thermistor_r2 = number_attr_any(entry, &["r2"], 4700.0)?;
        let thermistor_scale = number_attr_any(entry, &["scale"], 1.0)?;
        let thermistor_offset = number_attr_any(entry, &["offset"], 0.0)?;

        Ok(Self {
            id,
            name,
            class_name,
            head_id,
            version,
            value_type,
            value_type_confirmed,
            default_on_double,
            default_on_string,
            default_off_double,
            default_off_string,
            interlock_actuator,
            interlock_monitor,
            driver_id,
            coordinated_before_actuate,
            coordinated_after_actuate,
            coordinated_before_read,
            coordinated_before_actuate_enum,
            coordinated_after_actuate_enum,
            coordinated_before_read_enum,
            axis_x_id,
            axis_y_id,
            axis_z_id,
            axis_rotation_id,
            head_offsets,
            safe_z,
            enabled_actuation,
            homed_actuation,
            disabled_actuation,
            index,
            actuator_profiles,
            http_on_url,
            http_off_url,
            http_param_url,
            http_read_url,
            http_regex,
            script_name,
            thermistor_a,
            thermistor_b,
            thermistor_c,
            thermistor_adc_max,
            thermistor_v_ref,
            thermistor_r1,
            thermistor_r2,
            thermistor_scale,
            thermistor_offset,
        })
    }

    /// Short Java class name of the saved actuator, if present.
    pub fn short_class_name(&self) -> Option<&str> {
        self.class_name
            .as_deref()
            .and_then(|name| name.rsplit('.').next())
    }

    pub fn is_http_actuator(&self) -> bool {
        matches!(self.short_class_name(), Some("HttpActuator"))
    }

    pub fn is_script_actuator(&self) -> bool {
        matches!(self.short_class_name(), Some("ScriptActuator"))
    }

    pub fn is_thermistor_actuator(&self) -> bool {
        matches!(
            self.short_class_name(),
            Some("ThermistorToLinearSensorActuator")
        )
    }

    /// Parse `<machine><signalers>` entries from a saved machine document.
    ///
    /// Mirrors `AbstractMachine.getSignalers()`: `ActuatorSignaler` and
    /// `SoundSignaler` entries are decoded, unknown signaler classes remain
    /// readable as `SignalerKind::Unknown`.
    pub fn parse_signalers_xml(source: &str) -> Result<Vec<crate::routes::SignalerConfig>> {
        use crate::routes::{JobProcessorState, SignalerConfig, SignalerKind};

        let document = roxmltree::Document::parse(source).context("parsing machine XML")?;
        let root = document.root_element();
        let machine = if root.has_tag_name("openpnp-machine") {
            root.children()
                .find(|node| node.has_tag_name("machine"))
                .context("missing <machine> element")?
        } else if root.has_tag_name("machine") {
            root
        } else {
            bail!("expected <openpnp-machine> or <machine>")
        };
        let Some(signalers) = machine
            .children()
            .find(|node| node.has_tag_name("signalers"))
        else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for entry in signalers.children().filter(|node| node.is_element()) {
            let id = optional_attr(entry, &["id"]).unwrap_or_default();
            let name = optional_attr(entry, &["name"]);
            let class_name = optional_attr(entry, &["class"]);
            let short = class_name
                .as_deref()
                .and_then(|name| name.rsplit('.').next());
            let kind = match short {
                Some("ActuatorSignaler") => {
                    let job_state = attr_any(entry, &["job-state", "jobState"])
                        .map(JobProcessorState::parse)
                        .transpose()?;
                    SignalerKind::Actuator {
                        actuator_id: optional_attr(entry, &["actuator-id", "actuatorId"]),
                        job_state,
                    }
                }
                Some("SoundSignaler") => SignalerKind::Sound {
                    enable_error_sound: bool_attr_any(
                        entry,
                        &["enable-error-sound", "enableErrorSound"],
                        false,
                    )?,
                    enable_finished_sound: bool_attr_any(
                        entry,
                        &["enable-finished-sound", "enableFinishedSound"],
                        false,
                    )?,
                },
                _ => SignalerKind::Unknown {
                    class_name: class_name.clone().unwrap_or_default(),
                },
            };
            result.push(SignalerConfig {
                id,
                name,
                class_name,
                kind,
            });
        }
        Ok(result)
    }

    /// Java's profile-based default for the ON state, if configured.
    pub fn default_on_profile(&self) -> Option<&str> {
        self.actuator_profiles
            .as_ref()
            .and_then(ActuatorProfiles::default_on_profile)
            .map(|profile| profile.name.as_str())
    }

    /// Java's profile-based default for the OFF state, if configured.
    pub fn default_off_profile(&self) -> Option<&str> {
        self.actuator_profiles
            .as_ref()
            .and_then(ActuatorProfiles::default_off_profile)
            .map(|profile| profile.name.as_str())
    }

    /// Available profile names for a `Profile` actuator.
    pub fn profile_values(&self) -> Vec<&str> {
        if self.value_type != ActuatorValueType::Profile {
            return Vec::new();
        }
        self.actuator_profiles
            .as_ref()
            .map(ActuatorProfiles::profile_names)
            .unwrap_or_default()
    }

    /// Interpret a raw actuation value using Java's tolerant conversion rules.
    pub fn typed_boolean(&self, value: Option<&str>) -> bool {
        let Some(value) = value else {
            return false;
        };
        let value = value.trim();
        if value.is_empty() || value == "false" {
            return false;
        }
        value
            .parse::<f64>()
            .map(|number| number != 0.0)
            .unwrap_or(false)
    }

    pub fn typed_double(&self, value: Option<&str>) -> f64 {
        let Some(value) = value.map(str::trim) else {
            return self.default_off_double;
        };
        if value == "true" {
            return self.default_on_double;
        }
        value
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
            .unwrap_or(self.default_off_double)
    }
}

impl Identifiable for ReferenceActuator {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ReferenceActuator {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    fn set_name(&mut self, name: String) {
        self.name = Some(name);
    }
}

fn parse_interlock_monitor(entry: Element<'_, '_>) -> Result<ActuatorInterlockMonitor> {
    let interlock_type = match attr_any(entry, &["interlock-type", "interlockType"]) {
        Some(value) => Some(ActuatorInterlockType::parse(value)?),
        None => None,
    };
    let confirm_range = |min: f64, max: f64, label: &str| -> Result<()> {
        ensure!(
            min.is_finite() && max.is_finite(),
            "interlock-monitor {label} must be finite"
        );
        Ok(())
    };
    let confirmation_good_min = number_attr_any(
        entry,
        &["confirmation-good-min", "confirmationGoodMin"],
        0.0,
    )?;
    let confirmation_good_max = number_attr_any(
        entry,
        &["confirmation-good-max", "confirmationGoodMax"],
        0.0,
    )?;
    confirm_range(
        confirmation_good_min,
        confirmation_good_max,
        "confirmation range",
    )?;
    let conditional_speed_min = number_attr_any(
        entry,
        &["conditional-speed-min", "conditionalSpeedMin"],
        0.0,
    )?;
    let conditional_speed_max = number_attr_any(
        entry,
        &["conditional-speed-max", "conditionalSpeedMax"],
        1.0,
    )?;
    confirm_range(conditional_speed_min, conditional_speed_max, "speed range")?;
    let conditional_actuator_state = match attr_any(
        entry,
        &["conditional-actuator-state", "conditionalActuatorState"],
    ) {
        Some(value) => ActuatorState::parse(value)?,
        None => ActuatorState::default(),
    };
    Ok(ActuatorInterlockMonitor {
        interlock_type,
        interlock_axis1_id: optional_attr(
            entry,
            &[
                "interlock-axis1-id",
                "interlock-axis-1-id",
                "interlockAxis1Id",
            ],
        ),
        interlock_axis2_id: optional_attr(
            entry,
            &[
                "interlock-axis2-id",
                "interlock-axis-2-id",
                "interlockAxis2Id",
            ],
        ),
        interlock_axis3_id: optional_attr(
            entry,
            &[
                "interlock-axis3-id",
                "interlock-axis-3-id",
                "interlockAxis3Id",
            ],
        ),
        interlock_axis4_id: optional_attr(
            entry,
            &[
                "interlock-axis4-id",
                "interlock-axis-4-id",
                "interlockAxis4Id",
            ],
        ),
        confirmation_good_min,
        confirmation_good_max,
        confirmation_pattern: child_string_any(
            entry,
            &["confirmation-pattern", "confirmationPattern"],
        )?,
        confirmation_by_regex: bool_attr_any(
            entry,
            &["confirmation-by-regex", "confirmationByRegex"],
            false,
        )?,
        conditional_actuator_id: optional_attr(
            entry,
            &["conditional-actuator-id", "conditionalActuatorId"],
        ),
        conditional_actuator_state,
        conditional_speed_min,
        conditional_speed_max,
    })
}

fn parse_actuator_profiles(entry: Element<'_, '_>) -> Result<ActuatorProfiles> {
    let actuator1_id = optional_attr(entry, &["actuator1-id", "actuator-1-id", "actuator1Id"]);
    let actuator2_id = optional_attr(entry, &["actuator2-id", "actuator-2-id", "actuator2Id"]);
    let actuator3_id = optional_attr(entry, &["actuator3-id", "actuator-3-id", "actuator3Id"]);
    let actuator4_id = optional_attr(entry, &["actuator4-id", "actuator-4-id", "actuator4Id"]);
    let actuator5_id = optional_attr(entry, &["actuator5-id", "actuator-5-id", "actuator5Id"]);
    let actuator6_id = optional_attr(entry, &["actuator6-id", "actuator-6-id", "actuator6Id"]);
    let mut profiles = Vec::new();
    for child in entry.children().filter(|node| node.is_element()) {
        if child.has_tag_name("profiles") {
            for profile in child.children().filter(|node| node.is_element()) {
                profiles.push(parse_actuator_profile(profile)?);
            }
        } else if child.has_tag_name("profile") {
            profiles.push(parse_actuator_profile(child)?);
        }
    }
    Ok(ActuatorProfiles {
        actuator1_id,
        actuator2_id,
        actuator3_id,
        actuator4_id,
        actuator5_id,
        actuator6_id,
        profiles,
    })
}

fn parse_actuator_profile(entry: Element<'_, '_>) -> Result<ActuatorProfile> {
    let value = |names: &[&str]| -> Result<Option<ActuatorProfileValue>> {
        let Some(node) = child_node(entry, names) else {
            return Ok(None);
        };
        Ok(Some(parse_profile_value(node)))
    };
    Ok(ActuatorProfile {
        name: attr_any(entry, &["name"])
            .map(str::trim)
            .unwrap_or("")
            .to_owned(),
        default_on: bool_attr_any(entry, &["default-on", "defaultOn"], false)?,
        default_off: bool_attr_any(entry, &["default-off", "defaultOff"], false)?,
        value1: value(&["value1", "value-1"])?,
        value2: value(&["value2", "value-2"])?,
        value3: value(&["value3", "value-3"])?,
        value4: value(&["value4", "value-4"])?,
        value5: value(&["value5", "value-5"])?,
        value6: value(&["value6", "value-6"])?,
    })
}

fn parse_profile_value(node: Element<'_, '_>) -> ActuatorProfileValue {
    ActuatorProfileValue {
        class_name: node
            .attribute("class")
            .or_else(|| node.attribute("class-name"))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        value: node.text().unwrap_or("").trim().to_owned(),
    }
}

fn machine_state_attr(
    node: Element<'_, '_>,
    names: &[&str],
    fallback: MachineStateActuation,
) -> Result<MachineStateActuation> {
    match attr_any(node, names) {
        Some(value) => MachineStateActuation::parse(value),
        None => Ok(fallback),
    }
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

fn string_attr_any(node: Element<'_, '_>, names: &[&str]) -> String {
    attr_any(node, names).unwrap_or("").to_owned()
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

fn child_value(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    let Some(node) = child_node(parent, names) else {
        return Ok(None);
    };
    let text = node.text().map(str::trim).unwrap_or("");
    if !text.is_empty() {
        return Ok(Some(text.to_owned()));
    }
    if let Some(value) = node
        .attribute("value")
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

fn child_string_any(parent: Element<'_, '_>, names: &[&str]) -> Result<Option<String>> {
    child_value(parent, names).map(|value| value.map(|text| text.trim().to_owned()))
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
