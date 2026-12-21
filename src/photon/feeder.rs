//! Photon feeder state machine, machine properties and bus exchanges.

use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use roxmltree::Node;

use crate::feeder::{FeedOptions, PhotonFeeder as SavedPhotonFeeder};
use crate::geometry::Pose;
use crate::model::Location;
use crate::photon::protocol::{
    Command, ErrorTypes, GetFeederAddress, GetFeederId, InitializeFeeder, MoveFeedForward,
    MoveFeedStatus, PhotonBusInterface,
};
use crate::photon::slots::{PhotonFeederSlots, property_entry};
use crate::xml;

/// Name of the machine actuator used to exchange Photon packets.
pub const ACTUATOR_DATA_NAME: &str = "PhotonFeederData";

const FEEDER_COMMUNICATION_MAX_RETRY: &str = "PhotonFeeder.FeederCommunicationMaxRetry";
const MAX_FEEDER_ADDRESS: &str = "PhotonFeeder.MaxFeederAddress";

static SLOT_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(Slot: [\w+]+\)").expect("valid slot suffix regex"));

/// Feeder search state reported by `find_all_feeders`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeederSearchState {
    Unknown,
    Searching,
    Found,
    Missing,
}

/// Severity of a Photon feeder issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueSeverity {
    Error,
}

/// One issue reported for a saved Photon feeder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotonIssue {
    pub message: String,
    pub severity: IssueSeverity,
}

/// Saved machine properties used by the Photon subsystem.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotonProperties {
    max_retries: u32,
    max_feeder_address: u8,
    slots: PhotonFeederSlots,
}

impl PhotonProperties {
    pub fn from_machine(machine: Node<'_, '_>) -> Result<Self> {
        let max_retries = match property_integer(machine, FEEDER_COMMUNICATION_MAX_RETRY)? {
            Some(value) => {
                ensure!(
                    (0..=i64::from(u32::MAX)).contains(&value),
                    "{FEEDER_COMMUNICATION_MAX_RETRY} must be between 0 and {}",
                    u32::MAX
                );
                value as u32
            }
            None => 3,
        };
        let max_feeder_address = match property_integer(machine, MAX_FEEDER_ADDRESS)? {
            Some(value) => {
                ensure!(
                    (0..=255).contains(&value),
                    "{MAX_FEEDER_ADDRESS} must be between 0 and 255"
                );
                value as u8
            }
            None => 50,
        };
        Ok(Self {
            max_retries,
            max_feeder_address,
            slots: PhotonFeederSlots::from_machine(machine)?,
        })
    }

    pub fn from_machine_xml(path: &Path) -> Result<Self> {
        xml::read(path, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            Self::from_machine(machine)
        })
    }

    pub fn feeder_communication_max_retry(&self) -> u32 {
        self.max_retries
    }

    pub fn set_feeder_communication_max_retry(&mut self, max_retry: u32) {
        self.max_retries = max_retry;
    }

    pub fn max_feeder_address(&self) -> u8 {
        self.max_feeder_address
    }

    pub fn set_max_feeder_address(&mut self, max_feeder_address: u8) {
        self.max_feeder_address = max_feeder_address;
    }

    pub fn slots(&self) -> &PhotonFeederSlots {
        &self.slots
    }

    pub fn slots_mut(&mut self) -> &mut PhotonFeederSlots {
        &mut self.slots
    }
}

fn property_integer(machine: Node<'_, '_>, key: &str) -> Result<Option<i64>> {
    let Some(entry) = property_entry(machine, key)? else {
        return Ok(None);
    };
    let value_node = xml::child(entry, "object").unwrap_or(entry);
    let text = value_node
        .text()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .with_context(|| format!("machine property {key} has no value"))?;
    let value = text
        .parse::<i64>()
        .with_context(|| format!("invalid integer {text:?} for machine property {key}"))?;
    Ok(Some(value))
}

/// Runtime state of one Photon feeder.
///
/// The Java class combines the saved configuration and the runtime slot/bus
/// state. Rust keeps the saved configuration in `crate::feeder::PhotonFeeder`
/// and models the transient slot address and initialization state here.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotonFeederRuntime {
    pub hardware_id: Option<String>,
    pub part_pitch: i32,
    pub slot_address: Option<u8>,
    pub initialized: bool,
    pub offset: Option<Pose>,
    pub move_while_feeding: bool,
    pub feed_options: FeedOptions,
    pub max_retries: u32,
    pub poll_interval: Duration,
}

impl PhotonFeederRuntime {
    pub fn new(hardware_id: Option<String>) -> Self {
        Self {
            hardware_id,
            part_pitch: 4,
            slot_address: None,
            initialized: false,
            offset: None,
            move_while_feeding: true,
            feed_options: FeedOptions::Normal,
            max_retries: 3,
            poll_interval: Duration::from_millis(50),
        }
    }

    pub fn from_saved(saved: &SavedPhotonFeeder, max_retries: u32) -> Self {
        Self {
            hardware_id: saved.hardware_id.clone(),
            part_pitch: saved.part_pitch,
            slot_address: None,
            initialized: false,
            offset: saved.offset,
            move_while_feeding: saved.move_while_feeding,
            feed_options: saved.feed_options,
            max_retries,
            poll_interval: Duration::from_millis(50),
        }
    }

    /// Java `getName`: unconfigured feeders omit the name, configured feeders
    /// append the runtime slot address.
    pub fn display_name(&self, base_name: &str) -> String {
        if self.hardware_id.is_none() {
            return "Unconfigured PhotonFeeder".to_owned();
        }
        match self.slot_address {
            Some(address) => format!("{base_name} (Slot: {address})"),
            None => format!("{base_name} (Slot: None)"),
        }
    }

    /// Java `setName`: strip all `(Slot: ...)` suffixes and trim the name.
    pub fn clean_saved_name(name: &str) -> String {
        SLOT_SUFFIX.replace_all(name, "").trim().to_owned()
    }

    /// Java `isEnabled`: every runtime dependency must be configured.
    pub fn is_enabled(&self, enabled: bool, has_part: bool, slot_location: Option<&Pose>) -> bool {
        enabled
            && self.hardware_id.is_some()
            && has_part
            && self.slot_address.is_some()
            && self.offset.is_some()
            && slot_location.is_some()
    }

    /// Java `verifyFeederLocationIsFullyConfigured`.
    pub fn verify_location(&self, slots: &mut PhotonFeederSlots) -> Result<()> {
        let Some(address) = self.slot_address else {
            bail!(
                "Photon Feeder with address {:?} has no address. Is it inserted?",
                self.hardware_id
            );
        };
        if slots.get_slot(address).location.is_none() {
            bail!("The slot at address {address} has no location configured.");
        }
        if self.offset.is_none() {
            bail!(
                "Photon Feeder with address {:?} has no location offset.",
                self.hardware_id
            );
        }
        Ok(())
    }

    /// Java `getPickLocation`: apply the saved offset with rotation to the
    /// configured slot location.
    pub fn pick_location(&self, slots: &mut PhotonFeederSlots) -> Result<Pose> {
        self.verify_location(slots)?;
        let address = self
            .slot_address
            .context("PhotonFeeder has no slot address")?;
        let slot_location = slots
            .get_slot(address)
            .location
            .context("PhotonFeeder slot has no location")?;
        let offset = self.offset.context("PhotonFeeder has no offset")?;
        Location::from_pose(offset)
            .offset_with_rotation_from(Location::from_pose(slot_location))?
            .to_pose()
    }

    /// Java `canTakeBackPart`.
    pub fn can_take_back_part(&self) -> bool {
        self.feed_options == FeedOptions::Normal
    }

    /// Java `supportsFeedOptions`.
    pub fn supports_feed_options(&self) -> bool {
        true
    }

    /// Java `takeBackPart`: the returned part must be skipped on the next feed.
    pub fn take_back_part(&mut self) {
        self.feed_options = FeedOptions::SkipNext;
    }

    /// Java `findIssues`.
    pub fn find_issues(&self, slots: &mut PhotonFeederSlots) -> Vec<PhotonIssue> {
        let mut issues = Vec::new();
        if self.hardware_id.is_none() {
            return issues;
        }
        if let Some(address) = self.slot_address {
            if slots.get_slot(address).location.is_none() {
                issues.push(PhotonIssue {
                    message: "Feeder slot has no configured location".to_owned(),
                    severity: IssueSeverity::Error,
                });
            }
        }
        if self.offset.is_none() {
            issues.push(PhotonIssue {
                message: "Feeder has no configured offset".to_owned(),
                severity: IssueSeverity::Error,
            });
        }
        issues
    }
}

/// Java `PhotonFeeder.findByHardwareId`; a `None` hardware ID matches an
/// unconfigured feeder explicitly.
pub fn find_by_hardware_id(
    feeders: &[PhotonFeederRuntime],
    hardware_id: Option<&str>,
) -> Option<usize> {
    feeders
        .iter()
        .position(|feeder| match (&feeder.hardware_id, hardware_id) {
            (None, None) => true,
            (Some(existing), Some(wanted)) => existing == wanted,
            _ => false,
        })
}

/// Java `PhotonFeeder.findBySlotAddress`.
pub fn find_by_slot_address(feeders: &[PhotonFeederRuntime], slot_address: u8) -> Option<usize> {
    feeders
        .iter()
        .position(|feeder| feeder.slot_address == Some(slot_address))
}

/// Java `PhotonFeeder.setSlotAddress`: assigning a slot clears any other feeder
/// that claims the same slot.
pub fn set_slot_address(
    feeders: &mut [PhotonFeederRuntime],
    index: usize,
    slot_address: Option<u8>,
) {
    if let Some(address) = slot_address {
        if let Some(other) = feeders
            .iter_mut()
            .enumerate()
            .find_map(|(other_index, feeder)| {
                (other_index != index && feeder.slot_address == Some(address)).then_some(feeder)
            })
        {
            other.slot_address = None;
            other.initialized = false;
        }
    }
    feeders[index].slot_address = slot_address;
}

/// Java `PhotonFeeder.findSlotAddress(true)`: broadcast the hardware ID and
/// record the responding address, or clear the address on timeout.
pub fn find_slot_address(
    feeders: &mut [PhotonFeederRuntime],
    index: usize,
    bus: &mut dyn PhotonBusInterface,
) -> Result<()> {
    let uuid = feeders[index]
        .hardware_id
        .clone()
        .context("PhotonFeeder has no hardware ID")?;
    let response = GetFeederAddress::new(uuid).send(bus)?;
    match response {
        None => {
            feeders[index].slot_address = None;
            Ok(())
        }
        Some(response) => {
            set_slot_address(feeders, index, Some(response.from_address));
            Ok(())
        }
    }
}

fn find_slot_address_if_needed(
    feeders: &mut [PhotonFeederRuntime],
    index: usize,
    bus: &mut dyn PhotonBusInterface,
) -> Result<()> {
    if feeders[index].slot_address.is_some() {
        return Ok(());
    }
    find_slot_address(feeders, index, bus)
}

/// Java `PhotonFeeder.initializeIfNeeded`.
pub fn initialize_if_needed(
    feeders: &mut Vec<PhotonFeederRuntime>,
    index: usize,
    bus: &mut dyn PhotonBusInterface,
) -> Result<()> {
    if feeders[index].initialized {
        return Ok(());
    }
    let Some(slot_address) = feeders[index].slot_address else {
        return Ok(());
    };
    let uuid = feeders[index]
        .hardware_id
        .clone()
        .context("PhotonFeeder has no hardware ID")?;
    let response = InitializeFeeder::new(slot_address, uuid).send(bus)?;
    match response {
        None => {
            feeders[index].slot_address = None;
            Ok(())
        }
        Some(response) if response.error == Some(ErrorTypes::WrongFeederUuid) => {
            let other_index = match find_by_hardware_id(feeders, response.uuid.as_deref()) {
                Some(other_index) => other_index,
                None => {
                    let max_retries = feeders
                        .first()
                        .map(|feeder| feeder.max_retries)
                        .unwrap_or(3);
                    let mut other = PhotonFeederRuntime::new(response.uuid.clone());
                    other.max_retries = max_retries;
                    feeders.push(other);
                    feeders.len() - 1
                }
            };
            set_slot_address(feeders, other_index, Some(response.from_address));
            Ok(())
        }
        Some(_) => {
            feeders[index].initialized = true;
            Ok(())
        }
    }
}

/// Java `PhotonFeeder.prepareForJob`.
pub fn prepare_for_job(
    feeders: &mut Vec<PhotonFeederRuntime>,
    index: usize,
    bus: &mut dyn PhotonBusInterface,
    slots: &mut PhotonFeederSlots,
) -> Result<()> {
    let max_retries = feeders[index].max_retries;
    for _ in 0..=max_retries {
        find_slot_address_if_needed(feeders, index, bus)?;
        initialize_if_needed(feeders, index, bus)?;
        if feeders[index].initialized {
            feeders[index].verify_location(slots)?;
            return Ok(());
        }
    }
    bail!("Failed to find and initialize the feeder")
}

/// Java private `PhotonFeeder.feed(Nozzle, int)`.
///
/// `on_feed_started` is called once at the first status poll when
/// `move_while_feeding` is enabled; Java uses it to move the nozzle to the pick
/// location at safe Z while the feeder is moving.
pub fn feed(
    feeders: &mut Vec<PhotonFeederRuntime>,
    index: usize,
    bus: &mut dyn PhotonBusInterface,
    slots: &mut PhotonFeederSlots,
    distance_mm: i32,
    mut on_feed_started: impl FnMut() -> Result<()>,
) -> Result<()> {
    let max_retries = feeders[index].max_retries;
    for _ in 0..=max_retries {
        find_slot_address_if_needed(feeders, index, bus)?;
        initialize_if_needed(feeders, index, bus)?;
        if !feeders[index].initialized {
            continue;
        }
        feeders[index].verify_location(slots)?;
        let slot_address = feeders[index]
            .slot_address
            .context("PhotonFeeder has no slot address")?;
        let wire_distance = distance_mm.wrapping_mul(10) as u8;
        let response = MoveFeedForward::new(slot_address, wire_distance).send(bus)?;
        let expected_time_to_feed = match response {
            None => {
                feeders[index].slot_address = None;
                feeders[index].initialized = false;
                bail!("Feed command timed out");
            }
            Some(response) if response.error == Some(ErrorTypes::UninitializedFeeder) => {
                feeders[index].slot_address = None;
                feeders[index].initialized = false;
                continue;
            }
            Some(response) => response.expected_time_to_feed,
        };
        let end_time = Instant::now()
            + Duration::from_millis(u64::from(expected_time_to_feed)).saturating_mul(3);
        let poll_interval = feeders[index].poll_interval;
        let move_while_feeding = feeders[index].move_while_feeding;
        let mut poll = 0u64;
        while poll <= u64::from(max_retries) || Instant::now() <= end_time {
            if !poll_interval.is_zero() {
                std::thread::sleep(poll_interval);
            }
            if poll == 0 && move_while_feeding {
                on_feed_started()?;
            }
            let status = MoveFeedStatus::new(slot_address).send(bus)?;
            match status {
                None => {}
                Some(status) => match status.error {
                    Some(ErrorTypes::None) => return Ok(()),
                    Some(ErrorTypes::CouldNotReach) => {
                        bail!("Feeder could not reach its destination.");
                    }
                    _ => {}
                },
            }
            poll += 1;
        }
        bail!("Feeder timed out when we requested a feed status update.");
    }
    bail!("Failed to feed for an unknown reason. Is the feeder inserted?")
}

/// Java public `PhotonFeeder.feed(Nozzle)`: honor the mutable feed option and
/// feed one part pitch.
pub fn feed_nozzle(
    feeders: &mut Vec<PhotonFeederRuntime>,
    index: usize,
    bus: &mut dyn PhotonBusInterface,
    slots: &mut PhotonFeederSlots,
    on_feed_started: impl FnMut() -> Result<()>,
) -> Result<()> {
    match feeders[index].feed_options {
        FeedOptions::Normal => {}
        FeedOptions::SkipNext => {
            feeders[index].feed_options = FeedOptions::Normal;
            return Ok(());
        }
        FeedOptions::Disable => return Ok(()),
    }
    let part_pitch = feeders[index].part_pitch;
    feed(feeders, index, bus, slots, part_pitch, on_feed_started)
}

/// Java `PhotonFeeder.feedOneMm`.
pub fn feed_one_mm(
    feeders: &mut Vec<PhotonFeederRuntime>,
    index: usize,
    bus: &mut dyn PhotonBusInterface,
    slots: &mut PhotonFeederSlots,
) -> Result<()> {
    feed(feeders, index, bus, slots, 1, || Ok(()))
}

/// Java `PhotonFeeder.findAllFeeders`.
pub fn find_all_feeders(
    feeders: &mut Vec<PhotonFeederRuntime>,
    bus: &mut dyn PhotonBusInterface,
    max_feeder_address: u8,
    mut progress: impl FnMut(u8, FeederSearchState),
) -> Result<()> {
    let default_max_retries = feeders
        .first()
        .map(|feeder| feeder.max_retries)
        .unwrap_or(3);
    let mut feeders_to_add = Vec::new();
    for address in 1..=max_feeder_address {
        progress(address, FeederSearchState::Searching);
        let response = GetFeederId::new(address).send(bus)?;
        progress(
            address,
            if response.is_some() {
                FeederSearchState::Found
            } else {
                FeederSearchState::Missing
            },
        );
        match response {
            None => {
                if let Some(other_index) = find_by_slot_address(feeders, address) {
                    feeders[other_index].slot_address = None;
                    feeders[other_index].initialized = false;
                }
            }
            Some(response) => {
                let uuid = response.uuid;
                let existing = find_by_hardware_id(feeders, uuid.as_deref())
                    .or_else(|| find_by_hardware_id(feeders, None));
                match existing {
                    Some(other_index) => {
                        feeders[other_index].hardware_id = uuid;
                        set_slot_address(feeders, other_index, Some(address));
                    }
                    None => {
                        if let Some(holder) = find_by_slot_address(feeders, address) {
                            feeders[holder].slot_address = None;
                            feeders[holder].initialized = false;
                        }
                        let mut feeder = PhotonFeederRuntime::new(uuid);
                        feeder.max_retries = default_max_retries;
                        feeder.slot_address = Some(address);
                        feeders_to_add.push(feeder);
                    }
                }
            }
        }
    }
    feeders.extend(feeders_to_add);
    Ok(())
}
