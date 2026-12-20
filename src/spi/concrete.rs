//! Concrete machine types backed by a loaded OpenPnP configuration.
//!
//! These types connect the SPI contracts in [`super`] to the read-only
//! structure parsed from `machine.xml`. Identity, configuration values and
//! simple software state are real. Hardware operations (homing, motion, image
//! capture, actuation and feeding) return clear errors because no controller
//! backend is connected to them yet.

use anyhow::{Result, bail};
use image::RgbImage;

use super::{
    Actuator, ActuatorValue, Axis, AxisType, Camera, Driver, Feeder, Head, Looking, Machine,
    Nozzle, RotationMode,
};
use crate::configuration::Configuration;
use crate::geometry::Pose;
use crate::machine::{
    ActuatorInfo, AxisInfo, CameraInfo, DriverInfo, MachineConfiguration, NozzleInfo,
};
use crate::model::{Identifiable, LengthUnit, Named};

const NO_HARDWARE: &str = "no hardware backend is connected in this configuration-backed machine";

/// A concrete machine built from a loaded configuration directory.
#[derive(Debug)]
pub struct ConfigMachine {
    id: String,
    name: String,
    class_name: Option<String>,
    drivers: Vec<ConfigDriver>,
    axes: Vec<ConfigAxis>,
    heads: Vec<ConfigHead>,
    cameras: Vec<ConfigCamera>,
    actuators: Vec<ConfigActuator>,
    feeders: Vec<ConfigFeeder>,
    enabled: bool,
    homed: bool,
}

/// A configured driver. Motion and enable commands need a real transport.
#[derive(Debug)]
pub struct ConfigDriver {
    id: String,
    name: String,
    class_name: Option<String>,
    communications: Option<String>,
}

/// A configured axis. Its coordinate is software state until a driver exists.
#[derive(Debug)]
pub struct ConfigAxis {
    id: String,
    name: String,
    class_name: Option<String>,
    axis_type: AxisType,
    driver_id: Option<String>,
    letter: Option<String>,
    input_axis_id: Option<String>,
    coordinate: f64,
}

/// A configured head with its nested nozzles, cameras and actuators.
#[derive(Debug)]
pub struct ConfigHead {
    id: String,
    name: String,
    class_name: Option<String>,
    machine_id: String,
    nozzles: Vec<ConfigNozzle>,
    cameras: Vec<ConfigCamera>,
    actuators: Vec<ConfigActuator>,
}

/// A configured nozzle attached to a head.
#[derive(Debug)]
pub struct ConfigNozzle {
    id: String,
    name: String,
    class_name: Option<String>,
    head_id: String,
    loaded_tip: Option<String>,
    compatible_tips: Vec<String>,
    changer_enabled: bool,
    part_id: Option<String>,
}

/// A configured camera, either on the machine or on a head.
#[derive(Debug)]
pub struct ConfigCamera {
    id: String,
    name: String,
    class_name: Option<String>,
    looking: Looking,
    width: u32,
    height: u32,
}

/// A configured actuator, either on the machine or on a head.
#[derive(Debug)]
pub struct ConfigActuator {
    id: String,
    name: String,
    class_name: Option<String>,
    driver_id: Option<String>,
}

/// A configured enabled feeder. Feeding needs a machine backend.
#[derive(Debug)]
pub struct ConfigFeeder {
    id: String,
    name: String,
    part_id: Option<String>,
    enabled: bool,
    feed_retry_count: u32,
    pick_retry_count: u32,
}

impl ConfigMachine {
    /// Build a concrete machine from a loaded [`Configuration`].
    pub fn from_configuration(configuration: &Configuration) -> Self {
        Self::from_machine_configuration(configuration.machine_configuration())
    }

    /// Build a concrete machine from the parsed machine configuration.
    ///
    /// Components without a saved ID receive a stable fallback ID based on
    /// their order in the structure (`driver-0`, `head-0`, `nozzle-0`, ...).
    pub fn from_machine_configuration(configuration: &MachineConfiguration) -> Self {
        let structure = configuration.structure();
        let mut heads: Vec<_> = structure
            .heads
            .iter()
            .enumerate()
            .map(|(head_index, head)| {
                let head_id = info_id(head.id.as_deref(), "head", head_index);
                ConfigHead {
                    id: head_id.clone(),
                    name: info_name(head.name.as_deref(), &head_id),
                    class_name: head.class_name.clone(),
                    machine_id: "machine".to_owned(),
                    nozzles: head
                        .nozzles
                        .iter()
                        .enumerate()
                        .map(|(index, nozzle)| ConfigNozzle::from_info(&head_id, nozzle, index))
                        .collect(),
                    cameras: head
                        .cameras
                        .iter()
                        .enumerate()
                        .map(|(index, camera)| ConfigCamera::from_info(camera, index))
                        .collect(),
                    actuators: head
                        .actuators
                        .iter()
                        .enumerate()
                        .map(|(index, actuator)| ConfigActuator::from_info(actuator, index))
                        .collect(),
                }
            })
            .collect();
        // The machine id is fixed before construction; refresh head links in
        // case a future constructor lets callers choose another machine id.
        let machine_id = "machine".to_owned();
        for head in &mut heads {
            head.machine_id = machine_id.clone();
        }

        let feeders = configuration
            .feeder_ids()
            .map(|(part_id, feeder_id)| ConfigFeeder {
                id: feeder_id.to_owned(),
                name: feeder_id.to_owned(),
                part_id: (!part_id.is_empty()).then(|| part_id.to_owned()),
                enabled: true,
                feed_retry_count: 0,
                pick_retry_count: 0,
            })
            .collect();

        Self {
            id: machine_id,
            name: "OpenPnP Machine".to_owned(),
            class_name: structure.class_name.clone(),
            drivers: structure
                .drivers
                .iter()
                .enumerate()
                .map(|(index, driver)| ConfigDriver::from_info(driver, index))
                .collect(),
            axes: structure
                .axes
                .iter()
                .enumerate()
                .map(|(index, axis)| ConfigAxis::from_info(axis, index))
                .collect(),
            heads,
            cameras: structure
                .cameras
                .iter()
                .enumerate()
                .map(|(index, camera)| ConfigCamera::from_info(camera, index))
                .collect(),
            actuators: structure
                .actuators
                .iter()
                .enumerate()
                .map(|(index, actuator)| ConfigActuator::from_info(actuator, index))
                .collect(),
            feeders,
            enabled: false,
            homed: false,
        }
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_drivers(&self) -> &[ConfigDriver] {
        &self.drivers
    }

    pub fn configured_axes(&self) -> &[ConfigAxis] {
        &self.axes
    }

    pub fn configured_heads(&self) -> &[ConfigHead] {
        &self.heads
    }

    pub fn configured_cameras(&self) -> &[ConfigCamera] {
        &self.cameras
    }

    pub fn configured_actuators(&self) -> &[ConfigActuator] {
        &self.actuators
    }

    pub fn configured_feeders(&self) -> &[ConfigFeeder] {
        &self.feeders
    }

    pub fn config_feeders(&self) -> Vec<&ConfigFeeder> {
        self.feeders.iter().collect()
    }

    pub fn head_mut(&mut self, id: &str) -> Option<&mut ConfigHead> {
        self.heads.iter_mut().find(|head| head.id == id)
    }

    pub fn feeder_mut(&mut self, id: &str) -> Option<&mut ConfigFeeder> {
        self.feeders.iter_mut().find(|feeder| feeder.id == id)
    }

    pub fn axis_mut(&mut self, id: &str) -> Option<&mut ConfigAxis> {
        self.axes.iter_mut().find(|axis| axis.id == id)
    }

    pub fn driver_mut(&mut self, id: &str) -> Option<&mut ConfigDriver> {
        self.drivers.iter_mut().find(|driver| driver.id == id)
    }

    pub fn actuator_mut(&mut self, id: &str) -> Option<&mut ConfigActuator> {
        self.actuators.iter_mut().find(|actuator| actuator.id == id)
    }

    pub fn camera_mut(&mut self, id: &str) -> Option<&mut ConfigCamera> {
        self.cameras.iter_mut().find(|camera| camera.id == id)
    }
}

impl ConfigDriver {
    fn from_info(info: &DriverInfo, index: usize) -> Self {
        let id = info_id(info.id.as_deref(), "driver", index);
        Self {
            name: info_name(info.name.as_deref(), &id),
            id,
            class_name: info.class_name.clone(),
            communications: info.communications.clone(),
        }
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn communications(&self) -> Option<&str> {
        self.communications.as_deref()
    }
}

impl ConfigAxis {
    fn from_info(info: &AxisInfo, index: usize) -> Self {
        let id = info_id(info.id.as_deref(), "axis", index);
        let axis_type = match info.axis_type.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("x") => AxisType::X,
            Some(value) if value.eq_ignore_ascii_case("y") => AxisType::Y,
            Some(value) if value.eq_ignore_ascii_case("z") => AxisType::Z,
            Some(value)
                if value.eq_ignore_ascii_case("rotation") || value.eq_ignore_ascii_case("rot") =>
            {
                AxisType::Rotation
            }
            _ => AxisType::X,
        };
        Self {
            name: info_name(info.name.as_deref(), &id),
            id,
            class_name: info.class_name.clone(),
            axis_type,
            driver_id: info.driver_id.clone(),
            letter: info.letter.clone(),
            input_axis_id: info.input_axis_id.clone(),
            coordinate: 0.0,
        }
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn driver_id(&self) -> Option<&str> {
        self.driver_id.as_deref()
    }

    pub fn configured_axis_type(&self) -> AxisType {
        self.axis_type
    }

    pub fn configured_coordinate(&self) -> f64 {
        self.coordinate
    }

    pub fn configured_letter(&self) -> Option<&str> {
        self.letter.as_deref()
    }

    pub fn configured_input_axis_id(&self) -> Option<&str> {
        self.input_axis_id.as_deref()
    }
}

impl ConfigHead {
    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn configured_machine_id(&self) -> &str {
        &self.machine_id
    }

    pub fn configured_nozzles(&self) -> &[ConfigNozzle] {
        &self.nozzles
    }

    pub fn configured_cameras(&self) -> &[ConfigCamera] {
        &self.cameras
    }

    pub fn configured_actuators(&self) -> &[ConfigActuator] {
        &self.actuators
    }

    pub fn nozzle_mut(&mut self, id: &str) -> Option<&mut ConfigNozzle> {
        self.nozzles.iter_mut().find(|nozzle| nozzle.id == id)
    }

    pub fn camera_mut(&mut self, id: &str) -> Option<&mut ConfigCamera> {
        self.cameras.iter_mut().find(|camera| camera.id == id)
    }

    pub fn actuator_mut(&mut self, id: &str) -> Option<&mut ConfigActuator> {
        self.actuators.iter_mut().find(|actuator| actuator.id == id)
    }
}

impl ConfigNozzle {
    fn from_info(head_id: &str, info: &NozzleInfo, index: usize) -> Self {
        let id = info_id(info.id.as_deref(), "nozzle", index);
        Self {
            name: info_name(info.name.as_deref(), &id),
            id,
            class_name: info.class_name.clone(),
            head_id: head_id.to_owned(),
            loaded_tip: info.loaded_tip.clone(),
            compatible_tips: info.compatible_tips.clone(),
            changer_enabled: info.changer_enabled,
            part_id: None,
        }
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn configured_loaded_tip(&self) -> Option<&str> {
        self.loaded_tip.as_deref()
    }

    pub fn configured_part_id(&self) -> Option<&str> {
        self.part_id.as_deref()
    }

    pub fn compatible_tip_ids(&self) -> &[String] {
        &self.compatible_tips
    }

    pub fn changer_enabled(&self) -> bool {
        self.changer_enabled
    }
}

impl ConfigCamera {
    fn from_info(info: &CameraInfo, index: usize) -> Self {
        let id = info_id(info.id.as_deref(), "camera", index);
        let looking = match info.looking.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("up") => Looking::Up,
            _ => Looking::Down,
        };
        Self {
            name: info_name(info.name.as_deref(), &id),
            id,
            class_name: info.class_name.clone(),
            looking,
            width: info.width.unwrap_or(0),
            height: info.height.unwrap_or(0),
        }
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn configured_looking(&self) -> Looking {
        self.looking
    }

    pub fn configured_width(&self) -> u32 {
        self.width
    }

    pub fn configured_height(&self) -> u32 {
        self.height
    }
}

impl ConfigActuator {
    fn from_info(info: &ActuatorInfo, index: usize) -> Self {
        let id = info_id(info.id.as_deref(), "actuator", index);
        Self {
            name: info_name(info.name.as_deref(), &id),
            id,
            class_name: info.class_name.clone(),
            driver_id: None,
        }
    }

    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_class_name(&self) -> Option<&str> {
        self.class_name.as_deref()
    }

    pub fn configured_driver_id(&self) -> Option<&str> {
        self.driver_id.as_deref()
    }
}

impl ConfigFeeder {
    pub fn configured_id(&self) -> &str {
        &self.id
    }

    pub fn configured_name(&self) -> &str {
        &self.name
    }

    pub fn configured_part_id(&self) -> Option<&str> {
        self.part_id.as_deref()
    }

    pub fn configured_enabled(&self) -> bool {
        self.enabled
    }

    pub fn feed_retry_count(&self) -> u32 {
        self.feed_retry_count
    }

    pub fn pick_retry_count(&self) -> u32 {
        self.pick_retry_count
    }
}

fn info_id(value: Option<&str>, prefix: &str, index: usize) -> String {
    value
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{prefix}-{index}"))
}

fn info_name(value: Option<&str>, fallback: &str) -> String {
    value.unwrap_or(fallback).to_owned()
}

impl Identifiable for ConfigMachine {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigMachine {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Machine for ConfigMachine {
    fn axes(&self) -> Vec<&dyn Axis> {
        self.axes.iter().map(|axis| axis as &dyn Axis).collect()
    }

    fn axis(&self, id: &str) -> Option<&dyn Axis> {
        self.axes
            .iter()
            .find(|axis| axis.id == id)
            .map(|axis| axis as &dyn Axis)
    }

    fn heads(&self) -> Vec<&dyn Head> {
        self.heads.iter().map(|head| head as &dyn Head).collect()
    }

    fn head(&self, id: &str) -> Option<&dyn Head> {
        self.heads
            .iter()
            .find(|head| head.id == id)
            .map(|head| head as &dyn Head)
    }

    fn feeders(&self) -> Vec<&dyn Feeder> {
        self.feeders
            .iter()
            .map(|feeder| feeder as &dyn Feeder)
            .collect()
    }

    fn feeder(&self, id: &str) -> Option<&dyn Feeder> {
        self.feeders
            .iter()
            .find(|feeder| feeder.id == id)
            .map(|feeder| feeder as &dyn Feeder)
    }

    fn cameras(&self) -> Vec<&dyn Camera> {
        self.cameras
            .iter()
            .map(|camera| camera as &dyn Camera)
            .collect()
    }

    fn camera(&self, id: &str) -> Option<&dyn Camera> {
        self.cameras
            .iter()
            .find(|camera| camera.id == id)
            .map(|camera| camera as &dyn Camera)
    }

    fn actuators(&self) -> Vec<&dyn Actuator> {
        self.actuators
            .iter()
            .map(|actuator| actuator as &dyn Actuator)
            .collect()
    }

    fn drivers(&self) -> Vec<&dyn Driver> {
        self.drivers
            .iter()
            .map(|driver| driver as &dyn Driver)
            .collect()
    }

    fn home(&mut self) -> Result<()> {
        bail!("machine homing is not available: {NO_HARDWARE}")
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn is_homed(&self) -> bool {
        self.homed
    }

    fn set_homed(&mut self, homed: bool) {
        self.homed = homed;
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<()> {
        self.enabled = enabled;
        Ok(())
    }
}

impl Identifiable for ConfigDriver {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigDriver {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Driver for ConfigDriver {
    fn units(&self) -> LengthUnit {
        LengthUnit::Millimeters
    }

    fn home(&mut self, _machine: &mut dyn Machine) -> Result<()> {
        bail!("driver homing is not available: {NO_HARDWARE}")
    }

    fn set_enabled(&mut self, _enabled: bool) -> Result<()> {
        bail!("driver enable is not available: {NO_HARDWARE}")
    }

    fn is_motion_pending(&self) -> bool {
        false
    }
}

impl Identifiable for ConfigAxis {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigAxis {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Axis for ConfigAxis {
    fn axis_type(&self) -> AxisType {
        self.axis_type
    }

    fn coordinate(&self) -> f64 {
        self.coordinate
    }

    /// Rejects motion because no driver backend is connected. The coordinate
    /// stays unchanged so the machine never reports a fictional position.
    fn set_coordinate(&mut self, _coordinate: f64) -> Result<()> {
        bail!("axis motion is not available: {NO_HARDWARE}")
    }
}

impl Identifiable for ConfigHead {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigHead {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Head for ConfigHead {
    fn machine_id(&self) -> &str {
        &self.machine_id
    }

    fn nozzles(&self) -> Vec<&dyn Nozzle> {
        self.nozzles
            .iter()
            .map(|nozzle| nozzle as &dyn Nozzle)
            .collect()
    }

    fn nozzle(&self, id: &str) -> Option<&dyn Nozzle> {
        self.nozzles
            .iter()
            .find(|nozzle| nozzle.id == id)
            .map(|nozzle| nozzle as &dyn Nozzle)
    }

    fn cameras(&self) -> Vec<&dyn Camera> {
        self.cameras
            .iter()
            .map(|camera| camera as &dyn Camera)
            .collect()
    }

    fn actuators(&self) -> Vec<&dyn Actuator> {
        self.actuators
            .iter()
            .map(|actuator| actuator as &dyn Actuator)
            .collect()
    }

    fn move_to_safe_z(&mut self, _speed: Option<f64>) -> Result<()> {
        bail!("head motion is not available: {NO_HARDWARE}")
    }

    fn is_carrying_part(&self) -> bool {
        false
    }

    fn max_part_speed(&self) -> f64 {
        1.0
    }
}

impl Identifiable for ConfigNozzle {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigNozzle {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Nozzle for ConfigNozzle {
    fn head_id(&self) -> &str {
        &self.head_id
    }

    fn rotation_mode(&self) -> RotationMode {
        RotationMode::MinimalRotation
    }

    fn loaded_tip_id(&self) -> Option<&str> {
        self.loaded_tip.as_deref()
    }

    fn part_id(&self) -> Option<&str> {
        self.part_id.as_deref()
    }

    fn move_to_pick_location(&mut self, _feeder_id: &str) -> Result<()> {
        bail!("nozzle motion is not available: {NO_HARDWARE}")
    }

    fn pick(&mut self, _part_id: &str, _feeder_id: &str) -> Result<()> {
        bail!("nozzle pick is not available: {NO_HARDWARE}")
    }

    fn move_to_placement_location(
        &mut self,
        _location: Pose,
        _part_id: Option<&str>,
    ) -> Result<()> {
        bail!("nozzle motion is not available: {NO_HARDWARE}")
    }

    fn place(&mut self) -> Result<()> {
        bail!("nozzle place is not available: {NO_HARDWARE}")
    }

    fn load_tip(&mut self, _tip_id: &str, _with_calibration: bool) -> Result<()> {
        bail!("nozzle tip change is not available: {NO_HARDWARE}")
    }

    fn unload_tip(&mut self) -> Result<()> {
        bail!("nozzle tip change is not available: {NO_HARDWARE}")
    }
}

impl Identifiable for ConfigCamera {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigCamera {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Camera for ConfigCamera {
    fn looking(&self) -> Looking {
        self.looking
    }

    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn capture(&mut self) -> Result<RgbImage> {
        bail!("camera capture is not available: {NO_HARDWARE}")
    }
}

impl Identifiable for ConfigActuator {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigActuator {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Actuator for ConfigActuator {
    fn driver_id(&self) -> Option<&str> {
        self.driver_id.as_deref()
    }

    fn actuate(&mut self, _value: ActuatorValue) -> Result<()> {
        bail!("actuator command is not available: {NO_HARDWARE}")
    }

    fn read(&self) -> Result<String> {
        bail!("actuator read is not available: {NO_HARDWARE}")
    }
}

impl Identifiable for ConfigFeeder {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Named for ConfigFeeder {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl Feeder for ConfigFeeder {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn part_id(&self) -> Option<&str> {
        self.part_id.as_deref()
    }

    fn pick_location(&self) -> Result<Pose> {
        bail!("feeder pick location is not available: {NO_HARDWARE}")
    }

    fn feed(&mut self, _nozzle: &mut dyn Nozzle) -> Result<()> {
        bail!("feeder feed is not available: {NO_HARDWARE}")
    }

    fn post_pick(&mut self, _nozzle: &mut dyn Nozzle) -> Result<()> {
        bail!("feeder post-pick is not available: {NO_HARDWARE}")
    }

    fn can_take_back_part(&self) -> bool {
        false
    }

    fn feed_retry_count(&self) -> u32 {
        self.feed_retry_count
    }

    fn pick_retry_count(&self) -> u32 {
        self.pick_retry_count
    }
}
