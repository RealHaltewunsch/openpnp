//! Saved feeder geometry and in-memory pocket tracking for simulation.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::{
    gcode::GcodeConfiguration,
    geometry::Pose,
    model::{
        AxisKind, AxisType, CvPipeline, DriverCommandType, Length, LengthUnit, ReferenceActuator,
        ReferenceDriver, ReferenceHead, ReferenceMachine, ReferenceNozzle, VacuumPumpControl,
    },
    routes::{BooleanActuation, FeederActuation, NumericActuation},
    xml::{self, Element},
};

#[cfg(feature = "controller")]
pub(crate) const AUTO_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";
#[cfg(feature = "controller")]
pub(crate) const SLOT_AUTO_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder";
pub(crate) const SLOT_SCHULTZ_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.SlotSchultzFeeder";
pub(crate) const SCHULTZ_FEEDER: &str = "org.openpnp.machine.reference.feeder.SchultzFeeder";
pub(crate) const TUBE_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceTubeFeeder";
pub(crate) const TRAY_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceTrayFeeder";
pub(crate) const ROTATED_TRAY_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder";
pub(crate) const STRIP_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceStripFeeder";
pub(crate) const DRAG_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceDragFeeder";
pub(crate) const LEVER_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceLeverFeeder";
pub(crate) const PUSH_PULL_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.ReferencePushPullFeeder";
pub(crate) const BLINDS_FEEDER: &str = "org.openpnp.machine.reference.feeder.BlindsFeeder";
pub(crate) const LOOSE_PART_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder";
pub(crate) const ADVANCED_LOOSE_PART_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder";
pub(crate) const HEAP_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceHeapFeeder";
pub(crate) const RAPID_FEEDER: &str = "org.openpnp.machine.rapidplacer.RapidFeeder";
pub(crate) const PHOTON_FEEDER: &str = "org.openpnp.machine.photon.PhotonFeeder";

/// Check that a feeder location has explicit X, Y and Z attributes.
///
/// Java's move-before-feed checks presence separately from the parsed pose so
/// that omitted axes are not silently treated as zero.
pub(crate) fn require_location_axes(node: Element<'_, '_>, message: &str) -> Result<()> {
    let location = xml::child(node, "location").with_context(|| message.to_owned())?;
    for axis in ["x", "y", "z"] {
        xml::required(location, axis)?;
    }
    Ok(())
}

/// Result of validating a feeder for live job planning.
#[cfg(feature = "controller")]
#[derive(Debug)]
pub(crate) struct LiveFeeder {
    pub pockets: Option<(u64, u64)>,
    pub requires_vision: bool,
    pub photon: bool,
}

/// Validate and parse one active feeder from `machine.xml` for a live job.
///
/// Java's `ReferencePnpJobProcessor` rejects feeders that cannot expose a
/// fixed pick location, mutable feed state or an unsupported live behavior.
/// This keeps those checks next to the saved feeder model.
#[cfg(feature = "controller")]
pub(crate) fn parse_live_feeder(
    node: Element<'_, '_>,
    id: &str,
    camera_available: bool,
) -> Result<LiveFeeder> {
    let class = node.attribute("class");
    let is_photon = class == Some(PHOTON_FEEDER);
    let mode = node.attribute("feed-options").unwrap_or("Normal");
    ensure!(
        mode == "Normal"
            || (matches!(mode, "Disable" | "SkipNext")
                && (matches!(
                    class,
                    Some(AUTO_FEEDER | SLOT_AUTO_FEEDER | TRAY_FEEDER | PUSH_PULL_FEEDER)
                ) || is_photon)),
        "feeder {id} needs unsupported mutable feed state"
    );
    if is_photon {
        let saved = PhotonFeeder::parse(node, id)?;
        ensure!(
            saved
                .hardware_id
                .as_deref()
                .is_some_and(|hardware| !hardware.trim().is_empty()),
            "Photon feeder {id} requires a hardware ID"
        );
        ensure!(
            saved.offset.is_some(),
            "Photon feeder {id} has no configured offset"
        );
        let root = node.document().root_element();
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let slots = crate::photon::slots::PhotonFeederSlots::from_machine(machine)?;
        ensure!(
            slots.slots().any(|slot| slot.location.is_some()),
            "Photon feeder {id} requires a configured PhotonFeeder.FeederSlots slot location"
        );
        return Ok(LiveFeeder {
            pockets: None,
            requires_vision: false,
            photon: true,
        });
    }
    let location = xml::child(node, "location")
        .with_context(|| format!("feeder {id} has no fixed pick location"))?;
    for axis in ["x", "y", "z"] {
        xml::required(location, axis)?;
    }
    ensure!(
        matches!(
            class,
            Some(AUTO_FEEDER | SLOT_AUTO_FEEDER | SLOT_SCHULTZ_FEEDER | SCHULTZ_FEEDER)
                | Some(TUBE_FEEDER)
                | Some(TRAY_FEEDER)
                | Some(ROTATED_TRAY_FEEDER)
                | Some(STRIP_FEEDER)
                | Some(RAPID_FEEDER)
                | Some(DRAG_FEEDER)
                | Some(LEVER_FEEDER)
                | Some(PUSH_PULL_FEEDER)
                | Some(BLINDS_FEEDER)
                | Some(LOOSE_PART_FEEDER)
                | Some(ADVANCED_LOOSE_PART_FEEDER)
                | Some(HEAP_FEEDER)
        ),
        "feeder {id} requires unsupported live feeder behavior"
    );
    let definition = Feeder::parse(node, id)?;
    match &definition.geometry {
        Geometry::Drag(drag) if drag.vision_enabled => {
            ensure!(
                camera_available,
                "feeder {id} vision requires a camera device for the live job"
            );
            ensure!(
                drag.vision_template_image_name.is_some(),
                "drag feeder {id} requires a template-image-name when vision is enabled"
            );
            ensure!(
                drag.vision_area_of_interest.is_some(),
                "drag feeder {id} requires a non-empty area-of-interest when vision is enabled"
            );
        }
        Geometry::Lever(lever) if lever.vision_enabled => {
            ensure!(
                camera_available,
                "feeder {id} vision requires a camera device for the live job"
            );
            ensure!(
                lever.vision_template_image_name.is_some(),
                "lever feeder {id} requires a template-image-name when vision is enabled"
            );
            ensure!(
                lever.vision_area_of_interest.is_some(),
                "lever feeder {id} requires a non-empty area-of-interest when vision is enabled"
            );
        }
        Geometry::PushPull(push_pull) if push_pull.is_vision_enabled() => ensure!(
            camera_available,
            "feeder {id} vision requires a camera device for the live job"
        ),
        Geometry::Blinds(blinds) => {
            ensure!(
                blinds.cover_actuation != BlindsCoverActuation::CheckOpen || blinds.vision_enabled,
                "Blinds feeder {id} cover checking requires vision-enabled=true"
            );
            if blinds.vision_enabled {
                ensure!(
                    camera_available,
                    "feeder {id} vision requires a camera device for the live job"
                );
                ensure!(
                    blinds.ocr_action == BlindsOcrAction::None,
                    "Blinds feeder {id} OCR action is unsupported in live jobs; set ocr-action=None"
                );
            }
        }
        Geometry::PushPull(_) => {}
        Geometry::LoosePart(_) | Geometry::AdvancedLoosePart(_) | Geometry::Heap(_) => ensure!(
            camera_available,
            "feeder {id} vision requires a camera device for the live job"
        ),
        _ => {}
    }
    let pockets = definition.live_pockets_with_vision(camera_available)?;
    let requires_vision = definition.requires_live_vision();
    Ok(LiveFeeder {
        pockets,
        requires_vision,
        photon: false,
    })
}

/// Saved slot class, which also selects the Java property that stores its
/// bank assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotKind {
    Auto,
    Schultz,
}

impl SlotKind {
    fn from_class(class: Option<&str>) -> Option<Self> {
        match class {
            Some(SLOT_AUTO_FEEDER) => Some(Self::Auto),
            Some(SLOT_SCHULTZ_FEEDER) => Some(Self::Schultz),
            _ => None,
        }
    }

    fn from_node(node: Element<'_, '_>) -> Result<Self> {
        Self::from_class(node.attribute("class")).context("expected a slot feeder")
    }

    fn optional_from_node(node: Element<'_, '_>) -> Option<Self> {
        Self::from_class(node.attribute("class"))
    }

    fn property(self) -> &'static str {
        match self {
            Self::Auto => "ReferenceAutoFeederSlot.banks",
            Self::Schultz => "SchultzFeederSlot.banks",
        }
    }
}

/// One saved bank entry with the assigned feeder elements needed for offsets.
struct SavedSlotBank<'a, 'input> {
    id: Option<String>,
    feeders: Vec<SavedSlotFeeder<'a, 'input>>,
}

struct SavedSlotFeeder<'a, 'input> {
    id: Option<String>,
    element: Element<'a, 'input>,
}

/// Typed view of the Java bean property that stores slot banks.
struct SavedSlotBanks<'a, 'input> {
    banks: Vec<SavedSlotBank<'a, 'input>>,
}

impl<'a, 'input> SavedSlotBanks<'a, 'input> {
    fn load(machine: Element<'a, 'input>, property: &'static str) -> Result<Self> {
        let entries = xml::elements(machine, "properties")
            .filter(|entry| {
                xml::child(*entry, "string").and_then(|key| key.text()) == Some(property)
            })
            .collect::<Vec<_>>();
        ensure!(
            entries.len() == 1,
            "expected one {property}, found {}",
            entries.len()
        );
        let entry = entries[0];
        let object = xml::child(entry, "object").context("missing feeder bank data")?;
        let banks = xml::elements(object, "banks")
            .map(|bank| {
                let feeders = xml::elements(bank, "feeders")
                    .map(|feeder| SavedSlotFeeder {
                        id: feeder.attribute("id").map(str::to_owned),
                        element: feeder,
                    })
                    .collect();
                SavedSlotBank {
                    id: bank.attribute("id").map(str::to_owned),
                    feeders,
                }
            })
            .collect();
        Ok(Self { banks })
    }

    fn assigned_feeder(&self, bank_id: &str, feeder_id: &str) -> Result<Element<'a, 'input>> {
        let banks = self
            .banks
            .iter()
            .filter(|bank| bank.id.as_deref() == Some(bank_id))
            .collect::<Vec<_>>();
        ensure!(
            banks.len() == 1,
            "expected one {bank_id}, found {}",
            banks.len()
        );
        let feeders = banks[0]
            .feeders
            .iter()
            .filter(|feeder| feeder.id.as_deref() == Some(feeder_id))
            .collect::<Vec<_>>();
        ensure!(
            feeders.len() == 1,
            "expected one {feeder_id}, found {}",
            feeders.len()
        );
        Ok(feeders[0].element)
    }
}

/// Validate and return the saved mode of an auto-feeder used by skip
/// confirmation.
pub(crate) fn auto_feeder_feed_options(
    node: Element<'_, '_>,
    feeder_id: &str,
) -> Result<FeedOptions> {
    ensure!(
        matches!(
            node.attribute("class"),
            Some(AUTO_FEEDER | SLOT_AUTO_FEEDER)
        ),
        "skip confirmation requires a reference auto-feeder"
    );
    ensure!(
        node.attribute("feed-options").is_some(),
        "missing auto-feeder mode"
    );
    Ok(AutoFeeder::parse(node, feeder_id)?.feed_options)
}

pub(crate) fn slot_assignment<'a, 'input>(
    machine: Element<'a, 'input>,
    slot: Element<'a, 'input>,
) -> Result<Option<Element<'a, 'input>>> {
    let kind = SlotKind::from_node(slot)?;
    let Some(feeder_id) = slot.attribute("feeder-id").filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let bank_id = xml::required(slot, "bank-id")?;
    let banks = SavedSlotBanks::load(machine, kind.property())?;
    let feeder = banks.assigned_feeder(bank_id, feeder_id)?;
    ensure!(
        !xml::elements(machine, "feeders").any(|other| other != slot
            && SlotKind::optional_from_node(other) == Some(kind)
            && other.attribute("bank-id") == Some(bank_id)
            && other.attribute("feeder-id") == Some(feeder_id)),
        "feeder {feeder_id} in bank {bank_id} is assigned to multiple slots"
    );
    Ok(Some(feeder))
}

pub(crate) fn slot_pick_pose(slot: Element<'_, '_>, feeder: Element<'_, '_>) -> Result<Pose> {
    let location = xml::child(slot, "location").context("slot needs a saved location")?;
    for axis in ["x", "y", "z"] {
        xml::required(location, axis)?;
    }
    let base = xml::location(slot, "location")?;
    xml::child(feeder, "offsets").context("assigned feeder needs saved offsets")?;
    let offset = xml::location(feeder, "offsets")?;
    let (sin, cos) = base.rotation_deg.to_radians().sin_cos();
    let pose = Pose {
        x_mm: base.x_mm + offset.x_mm * cos - offset.y_mm * sin,
        y_mm: base.y_mm + offset.x_mm * sin + offset.y_mm * cos,
        z_mm: base.z_mm + offset.z_mm,
        rotation_deg: base.rotation_deg + offset.rotation_deg,
    };
    ensure!(
        [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
            .into_iter()
            .all(f64::is_finite),
        "non-finite slot feeder pick pose"
    );
    Ok(pose)
}

#[derive(Debug)]
pub(crate) struct Feeder {
    pub id: String,
    initial: Cursor,
    geometry: Geometry,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor {
    count: u64,
    mode: FeedOptions,
    feeded_count: u64,
}

/// Saved `feed-options` value from `ReferenceFeeder`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum FeedOptions {
    #[default]
    Normal,
    SkipNext,
    Disable,
}

impl FeedOptions {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "Normal" => Ok(Self::Normal),
            "SkipNext" => Ok(Self::SkipNext),
            "Disable" => Ok(Self::Disable),
            option => bail!("unknown feed option {option:?}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::SkipNext => "SkipNext",
            Self::Disable => "Disable",
        }
    }
}

/// Retry attributes shared by `AbstractFeeder` and its reference feeders.
///
/// Java migrates version 1.0 entries on load: `retry-count` becomes
/// `feed-retry-count` and `pick-retry-count` is reset to zero.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FeederRetries {
    pub version: f64,
    pub feed_retry_count: i32,
    pub pick_retry_count: i32,
}

impl FeederRetries {
    fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let version = node
            .attribute("version")
            .map(|value| {
                value
                    .trim()
                    .parse::<f64>()
                    .with_context(|| format!("feeder {id} invalid version {value:?}"))
            })
            .transpose()?
            .unwrap_or(1.0);
        ensure!(version.is_finite(), "feeder {id} version must be finite");
        let int = |name: &str| -> Result<Option<i32>> {
            node.attribute(name)
                .map(|value| {
                    value
                        .trim()
                        .parse::<i32>()
                        .with_context(|| format!("feeder {id} invalid {name} {value:?}"))
                })
                .transpose()
        };
        if version == 1.0 {
            Ok(Self {
                version: 1.1,
                feed_retry_count: int("retry-count")?.unwrap_or(3),
                pick_retry_count: 0,
            })
        } else {
            Ok(Self {
                version,
                feed_retry_count: int("feed-retry-count")?.unwrap_or(3),
                pick_retry_count: int("pick-retry-count")?.unwrap_or(3),
            })
        }
    }
}

/// Saved `ReferenceTubeFeeder`: always picks at the saved location and has no
/// feed action. The Java feeder deliberately keeps `supportsFeedOptions()`
/// false, but an existing `feed-options` attribute is retained when parsed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TubeFeeder {
    pub location: Option<Pose>,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl TubeFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("tube-feeder.xml"), source, "feeder", |node| {
            ensure!(
                matches!(
                    node.attribute("class")
                        .and_then(|class| class.rsplit('.').next()),
                    None | Some("ReferenceTubeFeeder")
                ),
                "expected a ReferenceTubeFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("tube"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let location = xml::child(node, "location")
            .map(|_| xml::location(node, "location"))
            .transpose()
            .with_context(|| format!("tube feeder {id} location"))?;
        if let Some(location) = location {
            ensure!(
                [
                    location.x_mm,
                    location.y_mm,
                    location.z_mm,
                    location.rotation_deg,
                ]
                .into_iter()
                .all(f64::is_finite),
                "tube feeder {id} location must be finite"
            );
        }
        Ok(Self {
            location,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    pub fn supports_feed_options(&self) -> bool {
        false
    }
}

/// Saved `RapidFeeder` configuration from `org.openpnp.machine.rapidplacer`.
///
/// The feeder always picks at its saved location and feeds through the
/// head-or-machine actuator named `RAPIDFEEDER`. Its String actuator value is
/// `"<address> <pitch>"`; a missing Java address is formatted as `null`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RapidFeeder {
    pub location: Pose,
    pub scan_start_location: Pose,
    pub scan_end_location: Pose,
    pub scan_increment_mm: f64,
    pub address: Option<String>,
    pub pitch: i32,
}

impl RapidFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("rapid-feeder.xml"), source, "feeder", |node| {
            ensure!(
                matches!(
                    node.attribute("class")
                        .and_then(|class| class.rsplit('.').next()),
                    None | Some("RapidFeeder")
                ),
                "expected a RapidFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("rapid"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let location = xml::location(node, "location")
            .with_context(|| format!("rapid feeder {id} location"))?;
        let scan_start_location = xml::location(node, "scan-start-location")
            .with_context(|| format!("rapid feeder {id} scan-start-location"))?;
        let scan_end_location = xml::location(node, "scan-end-location")
            .with_context(|| format!("rapid feeder {id} scan-end-location"))?;
        let scan_increment_mm = match xml::child(node, "scan-increment") {
            None => 4.0,
            Some(length) => {
                let units = xml::required(length, "units")
                    .with_context(|| format!("rapid feeder {id} scan-increment units"))?;
                let units = LengthUnit::parse(units)
                    .with_context(|| format!("rapid feeder {id} scan-increment units"))?;
                let raw = xml::required(length, "value")
                    .with_context(|| format!("rapid feeder {id} scan-increment"))?;
                let value = raw.trim().parse::<f64>().with_context(|| {
                    format!("rapid feeder {id} invalid scan-increment value {raw:?}")
                })?;
                ensure!(
                    value.is_finite(),
                    "rapid feeder {id} scan-increment must be finite"
                );
                Length::new(value, units)
                    .convert_to_units(LengthUnit::Millimeters)
                    .with_context(|| format!("rapid feeder {id} scan-increment"))?
                    .value()
            }
        };
        ensure!(
            scan_increment_mm.is_finite(),
            "rapid feeder {id} scan-increment must be finite"
        );
        let address = node.attribute("address").map(str::to_owned);
        let pitch = match node.attribute("pitch") {
            Some(raw) => raw
                .trim()
                .parse::<i32>()
                .with_context(|| format!("rapid feeder {id} invalid pitch {raw:?}"))?,
            None => 4,
        };
        Ok(Self {
            location,
            scan_start_location,
            scan_end_location,
            scan_increment_mm,
            address,
            pitch,
        })
    }

    /// Java `getPickLocation` returns the inherited saved location.
    pub fn pick_location(&self) -> Pose {
        self.location
    }

    /// Java `ReferenceFeeder.supportsFeedOptions` defaults to false.
    pub fn supports_feed_options(&self) -> bool {
        false
    }

    /// Java `String.format("%s %d", address, pitch)` where null is `null`.
    pub fn actuator_value(&self) -> String {
        format!(
            "{} {}",
            self.address.as_deref().unwrap_or("null"),
            self.pitch
        )
    }
}

/// Saved `ReferenceAutoFeeder` configuration.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AutoFeeder {
    pub location: Option<Pose>,
    pub actuator_name: Option<String>,
    pub actuator_value: f64,
    pub legacy_actuator_type: Option<String>,
    pub post_pick_actuator_name: Option<String>,
    pub post_pick_actuator_value: f64,
    pub legacy_post_pick_actuator_type: Option<String>,
    pub move_before_feed: bool,
    pub recycle_support: bool,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl AutoFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("auto-feeder.xml"), source, "feeder", |node| {
            ensure!(
                matches!(
                    node.attribute("class")
                        .and_then(|class| class.rsplit('.').next()),
                    None | Some("ReferenceAutoFeeder")
                ),
                "expected a ReferenceAutoFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("auto"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let location = xml::child(node, "location")
            .map(|_| xml::location(node, "location"))
            .transpose()
            .with_context(|| format!("auto feeder {id} location"))?;
        if let Some(location) = location {
            ensure!(
                [
                    location.x_mm,
                    location.y_mm,
                    location.z_mm,
                    location.rotation_deg,
                ]
                .into_iter()
                .all(f64::is_finite),
                "auto feeder {id} location must be finite"
            );
        }
        let name = |attribute: &str| -> Result<Option<String>> {
            Ok(node
                .attribute(attribute)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned))
        };
        let legacy_type = |attribute: &str| -> Result<Option<String>> {
            let Some(value) = node
                .attribute(attribute)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Ok(None);
            };
            ensure!(
                matches!(value, "Double" | "Boolean" | "String" | "Profile"),
                "auto feeder {id} invalid legacy {attribute} {value:?}"
            );
            Ok(Some(value.to_owned()))
        };
        let feed_options = FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?;
        Ok(Self {
            location,
            actuator_name: name("actuator-name")?,
            actuator_value: xml::number_attr(node, "actuator-value", 0.0)
                .with_context(|| format!("auto feeder {id} actuator-value"))?,
            legacy_actuator_type: legacy_type("actuator-type")?,
            post_pick_actuator_name: name("post-pick-actuator-name")?,
            post_pick_actuator_value: xml::number_attr(node, "post-pick-actuator-value", 0.0)
                .with_context(|| format!("auto feeder {id} post-pick-actuator-value"))?,
            legacy_post_pick_actuator_type: legacy_type("post-pick-actuator-type")?,
            move_before_feed: xml::bool_attr(node, "move-before-feed", false)
                .with_context(|| format!("auto feeder {id} move-before-feed"))?,
            recycle_support: xml::bool_attr(node, "recycle-support", false)
                .with_context(|| format!("auto feeder {id} recycle-support"))?,
            feed_options,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    /// True when the one-based feed call skips actuator movement. Java resets
    /// `SkipNext` to `Normal` after the first call; `Disable` persists.
    pub fn feed_is_skipped(&self, feed_number: u64) -> bool {
        match self.feed_options {
            FeedOptions::Normal => false,
            FeedOptions::SkipNext => feed_number == 1,
            FeedOptions::Disable => true,
        }
    }

    /// Java allows recycling a picked part back to the feeder unless the next
    /// feed is already skipped or recycling is disabled.
    pub fn can_take_back_part(&self) -> bool {
        self.recycle_support && self.feed_options != FeedOptions::SkipNext
    }

    pub fn supports_feed_options(&self) -> bool {
        true
    }
}

/// Saved `SchultzFeeder` / `SlotSchultzFeeder` configuration.
///
/// The Java class stores all actuator names and deprecated value types as
/// attributes. `SlotSchultzFeeder` adds the bank and assigned feeder IDs; the
/// slot's pick pose is computed from the slot location plus the assigned
/// feeder's saved offsets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SchultzFeeder {
    pub location: Option<Pose>,
    pub actuator_name: Option<String>,
    pub actuator_value: f64,
    pub legacy_actuator_type: Option<String>,
    pub post_pick_actuator_name: Option<String>,
    pub legacy_post_pick_actuator_type: Option<String>,
    pub feed_count_actuator_name: Option<String>,
    pub legacy_feed_count_actuator_type: Option<String>,
    pub clear_count_actuator_name: Option<String>,
    pub legacy_clear_count_actuator_type: Option<String>,
    pub pitch_actuator_name: Option<String>,
    pub legacy_pitch_actuator_type: Option<String>,
    pub toggle_pitch_actuator_name: Option<String>,
    pub legacy_toggle_pitch_actuator_type: Option<String>,
    pub status_actuator_name: Option<String>,
    pub legacy_status_actuator_type: Option<String>,
    pub id_actuator_name: Option<String>,
    pub legacy_id_actuator_type: Option<String>,
    pub fiducial_part: Option<String>,
    pub bank_id: Option<String>,
    pub feeder_id: Option<String>,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl SchultzFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("schultz-feeder.xml"), source, "feeder", |node| {
            let class = node
                .attribute("class")
                .and_then(|class| class.rsplit('.').next());
            ensure!(
                matches!(class, None | Some("SchultzFeeder" | "SlotSchultzFeeder")),
                "expected a SchultzFeeder or SlotSchultzFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("schultz"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let location = xml::child(node, "location")
            .map(|_| xml::location(node, "location"))
            .transpose()
            .with_context(|| format!("Schultz feeder {id} location"))?;
        if let Some(location) = location {
            ensure!(
                [
                    location.x_mm,
                    location.y_mm,
                    location.z_mm,
                    location.rotation_deg,
                ]
                .into_iter()
                .all(f64::is_finite),
                "Schultz feeder {id} has non-finite location coordinates"
            );
        }
        let name = |attribute: &str| -> Option<String> {
            node.attribute(attribute)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let legacy_type = |attribute: &str| -> Result<Option<String>> {
            let Some(value) = node
                .attribute(attribute)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Ok(None);
            };
            ensure!(
                matches!(value, "Double" | "Boolean" | "String" | "Profile"),
                "Schultz feeder {id} invalid legacy {attribute} {value:?}"
            );
            Ok(Some(value.to_owned()))
        };
        let actuator_value = xml::number_attr(node, "actuator-value", 0.0)
            .with_context(|| format!("Schultz feeder {id} actuator-value"))?;
        ensure!(
            actuator_value.is_finite(),
            "Schultz feeder {id} actuator-value must be finite"
        );
        Ok(Self {
            location,
            actuator_name: name("actuator-name"),
            actuator_value,
            legacy_actuator_type: legacy_type("actuator-type")?,
            post_pick_actuator_name: name("post-pick-actuator-name"),
            legacy_post_pick_actuator_type: legacy_type("post-pick-actuator-type")?,
            feed_count_actuator_name: name("feed-count-actuator-name"),
            legacy_feed_count_actuator_type: legacy_type("feed-count-actuator-type")?,
            clear_count_actuator_name: name("clear-count-actuator-name"),
            legacy_clear_count_actuator_type: legacy_type("clear-count-actuator-type")?,
            pitch_actuator_name: name("pitch-actuator-name"),
            legacy_pitch_actuator_type: legacy_type("pitch-actuator-type")?,
            toggle_pitch_actuator_name: name("toggle-pitch-actuator-name"),
            legacy_toggle_pitch_actuator_type: legacy_type("toggle-pitch-actuator-type")?,
            status_actuator_name: name("status-actuator-name"),
            legacy_status_actuator_type: legacy_type("status-actuator-type")?,
            id_actuator_name: name("id-actuator-name"),
            legacy_id_actuator_type: legacy_type("id-actuator-type")?,
            fiducial_part: name("fiducial-part"),
            bank_id: name("bank-id"),
            feeder_id: name("feeder-id"),
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    /// SchultzFeeder inherits the default `ReferenceFeeder` support flag.
    pub fn supports_feed_options(&self) -> bool {
        false
    }

    /// Java `postPick` reuses `actuatorValue` for the post-pick actuator.
    pub fn post_pick_actuator_value(&self) -> f64 {
        self.actuator_value
    }
}

/// Java `BlindsFeeder.CoverType`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum BlindsCoverType {
    NoCover,
    #[default]
    BlindsCover,
    PushCover,
}

impl BlindsCoverType {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "NoCover" => Ok(Self::NoCover),
            "BlindsCover" => Ok(Self::BlindsCover),
            "PushCover" => Ok(Self::PushCover),
            other => bail!("invalid cover-type {other:?}"),
        }
    }
}

/// Java `BlindsFeeder.CoverActuation`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum BlindsCoverActuation {
    Manual,
    CheckOpen,
    OpenOnFirstUse,
    #[default]
    OpenOnJobStart,
}

impl BlindsCoverActuation {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Manual" => Ok(Self::Manual),
            "CheckOpen" => Ok(Self::CheckOpen),
            "OpenOnFirstUse" => Ok(Self::OpenOnFirstUse),
            "OpenOnJobStart" => Ok(Self::OpenOnJobStart),
            other => bail!("invalid cover-actuation {other:?}"),
        }
    }
}

/// Java `BlindsFeeder.OcrAction`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum BlindsOcrAction {
    #[default]
    None,
    CheckCorrect,
    ChangePart,
}

impl BlindsOcrAction {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "CheckCorrect" => Ok(Self::CheckCorrect),
            "ChangePart" => Ok(Self::ChangePart),
            other => bail!("invalid ocr-action {other:?}"),
        }
    }
}

/// Java `BlindsFeeder.OcrTextOrientation`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum BlindsOcrTextOrientation {
    #[default]
    AwayFromTape,
    TowardsTape,
}

impl BlindsOcrTextOrientation {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "AwayFromTape" => Ok(Self::AwayFromTape),
            "TowardsTape" => Ok(Self::TowardsTape),
            other => bail!("invalid ocr-text-orientation {other:?}"),
        }
    }
}

/// Derived BlindsFeeder geometry from tape, pitch and cover settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BlindsGeometry {
    pub pocket_count: i32,
    pub pocket_distance_mm: f64,
}

/// Saved `BlindsFeeder` configuration.
///
/// Mirrors the Java fields for fiducial geometry, pocket layout, cover and OCR
/// settings. The camera pipeline is parsed structurally; Vision cover
/// calibration and cover pushing are not executed by this model.
#[derive(Clone, Debug, PartialEq)]
pub struct BlindsFeeder {
    pub location: Pose,
    pub fiducial1_location: Pose,
    pub fiducial2_location: Pose,
    pub fiducial3_location: Pose,
    pub normalize: bool,
    pub tape_length_mm: f64,
    pub feeder_extent_mm: f64,
    pub pocket_centerline_mm: f64,
    pub pocket_pitch_mm: f64,
    pub pocket_size_mm: f64,
    pub pipeline: Option<CvPipeline>,
    pub vision_enabled: bool,
    pub feed_count: u64,
    pub feeder_no: i32,
    pub feeders_total: i32,
    pub feeder_group_name: String,
    pub pocket_count: i32,
    pub first_pocket: i32,
    pub last_pocket: i32,
    pub sprocket_pitch_mm: f64,
    pub edge_open_distance_mm: f64,
    pub edge_closed_distance_mm: f64,
    pub push_z_offset_mm: f64,
    pub push_speed: f64,
    pub cover_type: BlindsCoverType,
    pub cover_actuation: BlindsCoverActuation,
    pub ocr_action: BlindsOcrAction,
    pub ocr_margin_mm: f64,
    pub ocr_font_name: String,
    pub ocr_font_size_pt: f64,
    pub ocr_text_orientation: BlindsOcrTextOrientation,
    pub fid_loc_max_passes: i32,
    pub fid_loc_tolerance_mm: f64,
    pub pocket_pos_tolerance_mm: f64,
    pub max_label_size_mm: f64,
    pub tape_center_offset_mm: f64,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl BlindsFeeder {
    pub const DEFAULT_GROUP_NAME: &'static str = "Default";

    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("blinds-feeder.xml"), source, "feeder", |node| {
            let class = node
                .attribute("class")
                .and_then(|class| class.rsplit('.').next());
            ensure!(
                matches!(class, None | Some("BlindsFeeder")),
                "expected a BlindsFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("blinds"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let coordinates = |name: &str, default: Pose| -> Result<Pose> {
            let pose = if xml::child(node, name).is_some() {
                xml::location(node, name).with_context(|| format!("Blinds feeder {id} {name}"))?
            } else {
                default
            };
            ensure!(
                [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                    .into_iter()
                    .all(f64::is_finite),
                "Blinds feeder {id} has non-finite {name} coordinates"
            );
            Ok(pose)
        };
        let location = coordinates("location", Pose::default())?;
        let fiducial1_location = coordinates("fiducial-1-location", Pose::default())?;
        let fiducial2_location = coordinates("fiducial-2-location", Pose::default())?;
        let fiducial3_location = coordinates("fiducial-3-location", Pose::default())?;
        let length = |name: &str, default: f64| -> Result<f64> {
            let value = xml::length_mm_or(node, name, default)
                .with_context(|| format!("Blinds feeder {id} {name}"))?;
            ensure!(
                value.is_finite(),
                "Blinds feeder {id} {name} must be finite"
            );
            Ok(value)
        };
        let nonnegative = |name: &str, value: f64| -> Result<f64> {
            ensure!(
                value >= 0.0,
                "Blinds feeder {id} {name} must not be negative"
            );
            Ok(value)
        };
        let int_attr = |name: &str, default: i32| -> Result<i32> {
            match node.attribute(name) {
                Some(raw) => raw
                    .trim()
                    .parse::<i32>()
                    .with_context(|| format!("Blinds feeder {id} invalid {name} {raw:?}")),
                None => Ok(default),
            }
        };
        let number_attr = |name: &str, default: f64| -> Result<f64> {
            let value = xml::number_attr(node, name, default)
                .with_context(|| format!("Blinds feeder {id} {name}"))?;
            ensure!(
                value.is_finite(),
                "Blinds feeder {id} {name} must be finite"
            );
            Ok(value)
        };
        let tape_length_mm = nonnegative("tape-length", length("tape-length", 0.0)?)?;
        let feeder_extent_mm = nonnegative("feeder-extent", length("feeder-extent", 0.0)?)?;
        let pocket_centerline_mm = length("pocket-centerline", 0.0)?;
        let pocket_pitch_mm = nonnegative("pocket-pitch", length("pocket-pitch", 0.0)?)?;
        let pocket_size_mm = nonnegative("pocket-size", length("pocket-size", 0.0)?)?;
        let sprocket_pitch_mm = nonnegative("sprocket-pitch", length("sprocket-pitch", 4.0)?)?;
        ensure!(
            sprocket_pitch_mm > 0.0,
            "Blinds feeder {id} sprocket-pitch must be positive"
        );
        let edge_open_distance_mm =
            nonnegative("edge-open-distance", length("edge-open-distance", 2.0)?)?;
        let edge_closed_distance_mm =
            nonnegative("edge-closed-distance", length("edge-closed-distance", 2.0)?)?;
        let push_z_offset_mm = length("push-z-offset", 0.25)?;
        let ocr_margin_mm = nonnegative("ocr-margin", length("ocr-margin", 20.0)?)?;
        let push_speed = number_attr("push-speed", 0.1)?;
        ensure!(
            push_speed > 0.0,
            "Blinds feeder {id} push-speed must be positive"
        );
        let ocr_font_size_pt = number_attr("ocr-font-size-pt", 7.0)?;
        ensure!(
            ocr_font_size_pt > 0.0,
            "Blinds feeder {id} ocr-font-size-pt must be positive"
        );
        let feed_count = match node.attribute("feed-count") {
            Some(raw) => raw
                .trim()
                .parse::<i64>()
                .with_context(|| format!("Blinds feeder {id} invalid feed-count {raw:?}"))?,
            None => 0,
        };
        ensure!(
            feed_count >= 0,
            "Blinds feeder {id} feed-count must not be negative"
        );
        let feeder_no = int_attr("feeder-no", 0)?;
        let feeders_total = int_attr("feeders-total", 0)?;
        ensure!(
            feeder_no >= 0 && feeders_total >= 0,
            "Blinds feeder {id} feeder numbering must not be negative"
        );
        let pocket_count = int_attr("pocket-count", 0)?;
        ensure!(
            pocket_count >= 0,
            "Blinds feeder {id} pocket-count must not be negative"
        );
        let first_pocket = int_attr("first-pocket", 1)?;
        let last_pocket = int_attr("last-pocket", 0)?;
        ensure!(
            first_pocket >= 1 && last_pocket >= 0,
            "Blinds feeder {id} pocket range is invalid"
        );
        let fid_loc_max_passes = int_attr("fid-loc-max-passes", 3)?;
        ensure!(
            fid_loc_max_passes >= 0,
            "Blinds feeder {id} fid-loc-max-passes must not be negative"
        );
        let fid_loc_tolerance_mm = number_attr("fid-loc-tolerance-mm", 0.5)?;
        let pocket_pos_tolerance_mm = number_attr("pocket-pos-tolerance-mm", 0.1)?;
        let max_label_size_mm = number_attr("max-label-size-mm", 10.0)?;
        let tape_center_offset_mm = number_attr("tape-center-offset-mm", -1.0625)?;
        ensure!(
            fid_loc_tolerance_mm >= 0.0
                && pocket_pos_tolerance_mm >= 0.0
                && max_label_size_mm >= 0.0,
            "Blinds feeder {id} tolerances and label size must not be negative"
        );
        let pipeline = match xml::child(node, "pipeline") {
            Some(pipeline) => Some(
                CvPipeline::parse_node(pipeline)
                    .with_context(|| format!("Blinds feeder {id} pipeline"))?,
            ),
            None => Some(
                CvPipeline::from_xml_str(include_str!(
                    "main/resources/org/openpnp/machine/reference/feeder/BlindsFeeder-DefaultPipeline.xml"
                ))
                .with_context(|| format!("Blinds feeder {id} default pipeline"))?,
            ),
        };
        let cover_type = match node.attribute("cover-type") {
            Some(value) => BlindsCoverType::parse(value)?,
            None => BlindsCoverType::default(),
        };
        let cover_actuation = match node.attribute("cover-actuation") {
            Some(value) => BlindsCoverActuation::parse(value)?,
            None => BlindsCoverActuation::default(),
        };
        let ocr_action = match node.attribute("ocr-action") {
            Some(value) => BlindsOcrAction::parse(value)?,
            None => BlindsOcrAction::default(),
        };
        let ocr_text_orientation = match node.attribute("ocr-text-orientation") {
            Some(value) => BlindsOcrTextOrientation::parse(value)?,
            None => BlindsOcrTextOrientation::default(),
        };
        let feeder_group_name = node
            .attribute("feeder-group-name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(Self::DEFAULT_GROUP_NAME)
            .to_owned();
        let ocr_font_name = node
            .attribute("ocr-font-name")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Liberation Mono")
            .to_owned();
        Ok(Self {
            location,
            fiducial1_location,
            fiducial2_location,
            fiducial3_location,
            normalize: xml::bool_attr(node, "normalize", true)?,
            tape_length_mm,
            feeder_extent_mm,
            pocket_centerline_mm,
            pocket_pitch_mm,
            pocket_size_mm,
            pipeline,
            vision_enabled: xml::bool_attr(node, "vision-enabled", true)?,
            feed_count: feed_count as u64,
            feeder_no,
            feeders_total,
            feeder_group_name,
            pocket_count,
            first_pocket,
            last_pocket,
            sprocket_pitch_mm,
            edge_open_distance_mm,
            edge_closed_distance_mm,
            push_z_offset_mm,
            push_speed,
            cover_type,
            cover_actuation,
            ocr_action,
            ocr_margin_mm,
            ocr_font_name,
            ocr_font_size_pt,
            ocr_text_orientation,
            fid_loc_max_passes,
            fid_loc_tolerance_mm,
            pocket_pos_tolerance_mm,
            max_label_size_mm,
            tape_center_offset_mm,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    pub fn supports_feed_options(&self) -> bool {
        false
    }

    pub fn is_small_pitch(&self) -> bool {
        self.pocket_pitch_mm > 0.0 && (self.sprocket_pitch_mm / self.pocket_pitch_mm).round() == 2.0
    }

    /// Java `recalculateGeometry`: derive pocket count and the offset from the
    /// feeder origin to the first pocket center. Returns zero/NaN when the
    /// pocket pitch is not configured yet.
    pub fn recalculate_geometry(&self) -> BlindsGeometry {
        if self.pocket_pitch_mm <= 0.0 {
            return BlindsGeometry {
                pocket_count: 0,
                pocket_distance_mm: f64::NAN,
            };
        }
        let small = self.is_small_pitch();
        let pocket_count =
            (self.tape_length_mm / self.pocket_pitch_mm).floor() + if small { 1.0 } else { 0.0 };
        let pitch_relative = if self.cover_type == BlindsCoverType::BlindsCover {
            0.25
        } else {
            0.5
        };
        let pocket_align = self.sprocket_pitch_mm
            * (self.pocket_pitch_mm * pitch_relative / self.sprocket_pitch_mm - 0.001).round();
        let pocket_distance_mm =
            self.sprocket_pitch_mm * if small { 0.0 } else { 0.5 } + pocket_align;
        BlindsGeometry {
            pocket_count: pocket_count.clamp(0.0, i32::MAX as f64) as i32,
            pocket_distance_mm,
        }
    }

    fn is_initialized(pose: Pose) -> bool {
        pose.x_mm != 0.0 || pose.y_mm != 0.0 || pose.z_mm != 0.0 || pose.rotation_deg != 0.0
    }

    /// Transform a feeder-local XY position to machine coordinates using the
    /// saved fiducials. Mirrors Java's `getFeederToMachineTransform` including
    /// the unity fallback when the first two fiducials are not initialized.
    pub fn feeder_to_machine(&self, local: Pose) -> Result<Pose> {
        let origin = self.fiducial1_location;
        let dx = self.fiducial2_location.x_mm - origin.x_mm;
        let dy = self.fiducial2_location.y_mm - origin.y_mm;
        let raw_distance = dx.hypot(dy);
        let (m00, m01, m10, m11, rotation) = if !Self::is_initialized(self.fiducial1_location)
            || !Self::is_initialized(self.fiducial2_location)
            || raw_distance <= 1.0
        {
            (1.0, 0.0, 0.0, 1.0, 0.0)
        } else {
            let distance = if self.normalize {
                raw_distance
            } else {
                (raw_distance / 2.0).round() * 2.0
            };
            ensure!(
                distance.is_finite() && distance > 1.0,
                "Blinds feeder fiducial distance is invalid"
            );
            let axis_x = (dx / distance, dy / distance);
            let f3 = self.fiducial3_location;
            let nearer_f2 = (f3.x_mm - self.fiducial2_location.x_mm)
                .hypot(f3.y_mm - self.fiducial2_location.y_mm);
            let nearer_f1 = (f3.x_mm - origin.x_mm).hypot(f3.y_mm - origin.y_mm);
            let reference = if nearer_f2 < nearer_f1 {
                self.fiducial2_location
            } else {
                origin
            };
            let f3_distance = if Self::is_initialized(f3) {
                (f3.x_mm - reference.x_mm).hypot(f3.y_mm - reference.y_mm)
            } else {
                0.0
            };
            let axis_y = if self.normalize || f3_distance < 1.0 {
                (-axis_x.1, axis_x.0)
            } else {
                let rounded = f3_distance.round();
                ensure!(
                    rounded.is_finite() && rounded >= 1.0,
                    "Blinds feeder fiducial 3 distance is invalid"
                );
                (
                    (f3.x_mm - reference.x_mm) / rounded,
                    (f3.y_mm - reference.y_mm) / rounded,
                )
            };
            let rotation = axis_x.1.atan2(axis_x.0).to_degrees();
            (axis_x.0, axis_y.0, axis_x.1, axis_y.1, rotation)
        };
        let pose = Pose {
            x_mm: m00 * local.x_mm + m01 * local.y_mm + origin.x_mm,
            y_mm: m10 * local.x_mm + m11 * local.y_mm + origin.y_mm,
            z_mm: local.z_mm,
            rotation_deg: local.rotation_deg + rotation,
        };
        ensure!(
            [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                .into_iter()
                .all(f64::is_finite),
            "Blinds feeder machine transform is not finite"
        );
        Ok(pose)
    }

    /// Java `getPickRotationInTape`.
    pub fn pick_rotation_in_tape(&self) -> f64 {
        self.location.rotation_deg + 180.0
    }

    /// Java `getPickLocation(double pocketNumber)` using a 1-based pocket
    /// number in the tape's local coordinates.
    pub fn pick_location_for_pocket(&self, pocket_number: f64) -> Result<Pose> {
        ensure!(
            pocket_number.is_finite(),
            "Blinds feeder pocket number must be finite"
        );
        let geometry = self.recalculate_geometry();
        let local = Pose {
            x_mm: self.pocket_pitch_mm * (pocket_number - 1.0) + geometry.pocket_distance_mm,
            y_mm: self.pocket_centerline_mm,
            z_mm: self.location.z_mm,
            rotation_deg: self.pick_rotation_in_tape(),
        };
        ensure!(
            [local.x_mm, local.y_mm, local.z_mm, local.rotation_deg]
                .into_iter()
                .all(f64::is_finite),
            "Blinds feeder pick location is not finite; check pocket pitch and geometry"
        );
        self.feeder_to_machine(local)
    }

    /// Java `getPickLocation()`: pocket number is
    /// `feedCount + firstPocket - 1`.
    pub fn pick_location_for_feed_count(&self, feed_count: u64) -> Result<Pose> {
        let pocket_number = feed_count as f64 + self.first_pocket as f64 - 1.0;
        self.pick_location_for_pocket(pocket_number)
    }

    pub fn pick_location(&self) -> Result<Pose> {
        self.pick_location_for_feed_count(self.feed_count)
    }

    pub fn effective_last_pocket(&self) -> i32 {
        if self.last_pocket > 0 {
            self.last_pocket
        } else {
            self.recalculate_geometry().pocket_count
        }
    }

    /// Java `feed` rejects a pick when the pocket range is exhausted.
    pub fn is_empty_at_feed_count(&self, feed_count: u64) -> bool {
        self.first_pocket as i64 + feed_count as i64 > self.effective_last_pocket() as i64
    }

    /// Java `isCoverOpenState` using a measured cover position in millimeters.
    /// `None` represents the saved NaN/unknown cover position.
    pub fn is_cover_open_state(
        &self,
        cover_position_mm: Option<f64>,
        open_state: bool,
    ) -> Result<bool> {
        match self.cover_type {
            BlindsCoverType::NoCover => Ok(open_state),
            BlindsCoverType::BlindsCover => {
                let Some(position) = cover_position_mm else {
                    return Ok(false);
                };
                ensure!(
                    position.is_finite(),
                    "Blinds feeder cover position must be finite"
                );
                let geometry = self.recalculate_geometry();
                let error = (position - geometry.pocket_distance_mm).abs();
                Ok((error < self.pocket_pos_tolerance_mm) == open_state)
            }
            BlindsCoverType::PushCover => {
                let Some(position) = cover_position_mm else {
                    return Ok(false);
                };
                ensure!(
                    position.is_finite(),
                    "Blinds feeder cover position must be finite"
                );
                Ok((position > 0.0) == open_state)
            }
        }
    }

    /// Java `canTakeBackPart` requires at least one fed pocket.
    pub fn can_take_back_part(&self) -> bool {
        self.feed_count > 0
    }
}

const LOOSE_PART_DEFAULT_PIPELINE: &str = include_str!(
    "main/resources/org/openpnp/machine/reference/feeder/ReferenceLoosePartFeeder-DefaultPipeline.xml"
);
const ADVANCED_LOOSE_PART_DEFAULT_PIPELINE: &str = include_str!(
    "main/resources/org/openpnp/machine/reference/feeder/AdvancedLoosePartFeeder-DefaultPipeline.xml"
);
const ADVANCED_LOOSE_PART_DEFAULT_TRAINING_PIPELINE: &str = include_str!(
    "main/resources/org/openpnp/machine/reference/feeder/AdvancedLoosePartFeeder-DefaultTrainingPipeline.xml"
);
const HEAP_DEFAULT_PART_PIPELINE: &str = include_str!(
    "main/resources/org/openpnp/machine/reference/feeder/HeapFeeder-Part-GREEN-Pipeline.xml"
);
const HEAP_DEFAULT_TRAINING_PIPELINE: &str = include_str!(
    "main/resources/org/openpnp/machine/reference/feeder/HeapFeeder-Training-GREEN-Pipeline.xml"
);

/// Saved `ReferenceLoosePartFeeder` configuration.
///
/// The Java feeder detects parts from a camera pipeline during feed and falls
/// back to the saved location for the initial pick. `pipeline` always holds a
/// parsed pipeline: a saved one when present, otherwise the Java default
/// pipeline resource.
#[derive(Clone, Debug, PartialEq)]
pub struct LoosePartFeeder {
    pub location: Option<Pose>,
    pub pipeline: CvPipeline,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl LoosePartFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("loose-part-feeder.xml"),
            source,
            "feeder",
            |node| {
                let class = node
                    .attribute("class")
                    .and_then(|class| class.rsplit('.').next());
                ensure!(
                    matches!(class, None | Some("ReferenceLoosePartFeeder")),
                    "expected a ReferenceLoosePartFeeder"
                );
                Self::parse(node, node.attribute("id").unwrap_or("loose-part"))
            },
        )
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let kind = "ReferenceLoosePartFeeder";
        let location = optional_vision_feeder_location(node, id, kind, &["location"])?;
        let pipeline =
            vision_feeder_pipeline(node, id, kind, &["pipeline"], LOOSE_PART_DEFAULT_PIPELINE)?;
        Ok(Self {
            location,
            pipeline,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    /// Initial pick location before a vision feed has found a part.
    pub fn pick_location(&self) -> Option<Pose> {
        self.location
    }

    pub fn supports_feed_options(&self) -> bool {
        false
    }

    /// Java `isPartHeightAbovePickLocation`: loose parts sit above the saved Z.
    pub fn part_height_above_pick_location(&self) -> bool {
        true
    }

    /// Java `canTakeBackPart` depends on runtime pick state: only after a
    /// vision feed found a part location can a part be returned.
    pub fn can_take_back_part(&self, has_vision_pick_location: bool) -> bool {
        has_vision_pick_location
    }
}

/// Saved `AdvancedLoosePartFeeder` configuration.
///
/// Extends the loose-part feeder with a training pipeline and repeated vision
/// centering passes. No pipeline execution is done by this model.
#[derive(Clone, Debug, PartialEq)]
pub struct AdvancedLoosePartFeeder {
    pub location: Option<Pose>,
    pub pipeline: CvPipeline,
    pub training_pipeline: CvPipeline,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl AdvancedLoosePartFeeder {
    pub const MAX_FEED_PASSES: usize = 3;

    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("advanced-loose-part-feeder.xml"),
            source,
            "feeder",
            |node| {
                let class = node
                    .attribute("class")
                    .and_then(|class| class.rsplit('.').next());
                ensure!(
                    matches!(class, None | Some("AdvancedLoosePartFeeder")),
                    "expected an AdvancedLoosePartFeeder"
                );
                Self::parse(node, node.attribute("id").unwrap_or("advanced-loose-part"))
            },
        )
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let kind = "AdvancedLoosePartFeeder";
        let location = optional_vision_feeder_location(node, id, kind, &["location"])?;
        let pipeline = vision_feeder_pipeline(
            node,
            id,
            kind,
            &["pipeline"],
            ADVANCED_LOOSE_PART_DEFAULT_PIPELINE,
        )?;
        let training_pipeline = vision_feeder_pipeline(
            node,
            id,
            kind,
            &["training-pipeline", "trainingPipeline"],
            ADVANCED_LOOSE_PART_DEFAULT_TRAINING_PIPELINE,
        )?;
        Ok(Self {
            location,
            pipeline,
            training_pipeline,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    pub fn pick_location(&self) -> Option<Pose> {
        self.location
    }

    pub fn supports_feed_options(&self) -> bool {
        false
    }

    pub fn part_height_above_pick_location(&self) -> bool {
        true
    }

    pub fn can_take_back_part(&self, has_vision_pick_location: bool) -> bool {
        has_vision_pick_location
    }

    /// Java `checkIfInInitialView`: reject a vision result that moved more than
    /// half a camera field of view away from the saved feeder location.
    pub fn check_if_in_initial_view(
        &self,
        test_location: Pose,
        units_per_pixel_x_mm: f64,
        units_per_pixel_y_mm: f64,
        camera_width: u32,
        camera_height: u32,
    ) -> Result<Option<Pose>> {
        let location = self
            .location
            .context("AdvancedLoosePartFeeder requires location")?;
        ensure!(
            [
                test_location.x_mm,
                test_location.y_mm,
                test_location.z_mm,
                test_location.rotation_deg,
                units_per_pixel_x_mm,
                units_per_pixel_y_mm,
            ]
            .into_iter()
            .all(f64::is_finite),
            "AdvancedLoosePartFeeder initial-view inputs must be finite"
        );
        ensure!(
            units_per_pixel_x_mm > 0.0
                && units_per_pixel_y_mm > 0.0
                && camera_width > 0
                && camera_height > 0,
            "AdvancedLoosePartFeeder requires positive camera geometry"
        );
        let dx = (location.x_mm - test_location.x_mm).abs();
        let dy = (location.y_mm - test_location.y_mm).abs();
        if dx > units_per_pixel_x_mm * f64::from(camera_width) / 2.0
            || dy > units_per_pixel_y_mm * f64::from(camera_height) / 2.0
        {
            Ok(None)
        } else {
            Ok(Some(test_location))
        }
    }
}

/// Saved `ReferenceHeapFeeder` configuration.
///
/// A heap feeder stores its drop-box association, scoop/waypoint geometry,
/// retry limits and vision pipelines. Sorting, flipping and drop-box handling
/// remain runtime behavior and are not executed offline.
#[derive(Clone, Debug, PartialEq)]
pub struct HeapFeeder {
    pub location: Option<Pose>,
    pub drop_box_id: Option<String>,
    pub box_depth_mm: f64,
    pub last_feed_depth_mm: f64,
    pub way1: Pose,
    pub way2: Pose,
    pub way3: Pose,
    pub throw_away_drop_box_content_after_failed_feeds: i32,
    pub required_vacuum_difference: i32,
    pub feeder_pipeline: CvPipeline,
    pub training_pipeline: CvPipeline,
    pub poke_for_parts: bool,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl HeapFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("heap-feeder.xml"), source, "feeder", |node| {
            let class = node
                .attribute("class")
                .and_then(|class| class.rsplit('.').next());
            ensure!(
                matches!(class, None | Some("ReferenceHeapFeeder")),
                "expected a ReferenceHeapFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("heap"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let kind = "ReferenceHeapFeeder";
        let location = optional_vision_feeder_location(node, id, kind, &["location"])?;
        let way1 = optional_vision_feeder_location(node, id, kind, &["way1"])?.unwrap_or_default();
        let way2 = optional_vision_feeder_location(node, id, kind, &["way2"])?.unwrap_or_default();
        let way3 = optional_vision_feeder_location(node, id, kind, &["way3"])?.unwrap_or_default();
        let drop_box_id = vision_feeder_optional_string(node, &["drop-box-id", "dropBoxId"]);
        let box_depth_mm = alias_number_attr(
            node,
            &["box-depth", "boxDepth"],
            -25.0,
            id,
            kind,
            "box-depth",
        )?;
        let last_feed_depth_mm = alias_number_attr(
            node,
            &["last-feed-depth", "lastFeedDepth"],
            0.0,
            id,
            kind,
            "last-feed-depth",
        )?;
        let throw_away_drop_box_content_after_failed_feeds = alias_int_attr(
            node,
            &[
                "throw-away-drop-box-content-after-failed-feeds",
                "throwAwayDropBoxContentAfterFailedFeeds",
            ],
            9,
            kind,
            "throw-away-drop-box-content-after-failed-feeds",
        )?;
        ensure!(
            throw_away_drop_box_content_after_failed_feeds >= 0,
            "{kind} {id} throw-away-drop-box-content-after-failed-feeds must not be negative"
        );
        let required_vacuum_difference = alias_int_attr(
            node,
            &["required-vacuum-difference", "requiredVacuumDifference"],
            150,
            kind,
            "required-vacuum-difference",
        )?;
        ensure!(
            required_vacuum_difference >= 0,
            "{kind} {id} required-vacuum-difference must not be negative"
        );
        let feeder_pipeline = vision_feeder_pipeline(
            node,
            id,
            kind,
            &["feeder-pipeline", "feederPipeline"],
            HEAP_DEFAULT_PART_PIPELINE,
        )?;
        let training_pipeline = vision_feeder_pipeline(
            node,
            id,
            kind,
            &["training-pipeline", "trainingPipeline"],
            HEAP_DEFAULT_TRAINING_PIPELINE,
        )?;
        let poke_for_parts = vision_feeder_bool_element(
            node,
            &["poke-for-parts", "pokeForParts"],
            &["poke-for-parts"],
            false,
            kind,
            id,
        )?;
        Ok(Self {
            location,
            drop_box_id,
            box_depth_mm,
            last_feed_depth_mm,
            way1,
            way2,
            way3,
            throw_away_drop_box_content_after_failed_feeds,
            required_vacuum_difference,
            feeder_pipeline,
            training_pipeline,
            poke_for_parts,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    pub fn pick_location(&self) -> Option<Pose> {
        self.location
    }

    pub fn supports_feed_options(&self) -> bool {
        false
    }

    /// Java `canTakeBackPart`: a heap can always accept a returned part.
    pub fn can_take_back_part(&self) -> bool {
        true
    }
}

/// Saved `PhotonFeeder` configuration.
///
/// The runtime slot address and bus state are not saved in the feeder entry.
/// The saved offset is applied to the runtime slot location by
/// [`Self::pick_location_from_slot`].
#[derive(Clone, Debug, PartialEq)]
pub struct PhotonFeeder {
    pub location: Option<Pose>,
    pub hardware_id: Option<String>,
    pub part_pitch: i32,
    pub offset: Option<Pose>,
    pub move_while_feeding: bool,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl PhotonFeeder {
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("photon-feeder.xml"), source, "feeder", |node| {
            let class = node
                .attribute("class")
                .and_then(|class| class.rsplit('.').next());
            ensure!(
                matches!(class, None | Some("PhotonFeeder")),
                "expected a PhotonFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("photon"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let kind = "PhotonFeeder";
        let location = optional_vision_feeder_location(node, id, kind, &["location"])?;
        let offset = optional_vision_feeder_location(node, id, kind, &["offset"])?;
        let hardware_id = vision_feeder_optional_string(node, &["hardware-id", "hardwareId"]);
        let part_pitch = alias_int_attr(node, &["part-pitch", "partPitch"], 4, kind, "part-pitch")?;
        ensure!(part_pitch > 0, "{kind} {id} part-pitch must be positive");
        let move_while_feeding = vision_feeder_bool_element(
            node,
            &["move-while-feeding", "moveWhileFeeding"],
            &["move-while-feeding", "moveWhileFeeding"],
            true,
            kind,
            id,
        )?;
        Ok(Self {
            location,
            hardware_id,
            part_pitch,
            offset,
            move_while_feeding,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        })
    }

    pub fn supports_feed_options(&self) -> bool {
        true
    }

    /// Java `getPickLocation`: apply the saved feeder offset to the runtime slot
    /// location with rotation. Offline simulation falls back to the saved
    /// location/offset because the slot table is runtime state.
    pub fn pick_location_from_slot(&self, slot_location: Pose) -> Result<Pose> {
        let offset = self
            .offset
            .context("PhotonFeeder has no saved location offset")?;
        ensure!(
            [
                slot_location.x_mm,
                slot_location.y_mm,
                slot_location.z_mm,
                slot_location.rotation_deg,
            ]
            .into_iter()
            .all(f64::is_finite),
            "PhotonFeeder slot location must be finite"
        );
        let base = crate::model::Location::from_pose(slot_location);
        let offset = crate::model::Location::from_pose(offset);
        offset.offset_with_rotation_from(base)?.to_pose()
    }
}

fn optional_vision_feeder_location(
    node: Element<'_, '_>,
    id: &str,
    kind: &str,
    names: &[&str],
) -> Result<Option<Pose>> {
    let Some(name) = names
        .iter()
        .find(|name| xml::child(node, name).is_some())
        .copied()
    else {
        return Ok(None);
    };
    let pose = xml::location(node, name).with_context(|| format!("{kind} {id} {name}"))?;
    ensure!(
        [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg,]
            .into_iter()
            .all(f64::is_finite),
        "{kind} {id} {name} must be finite"
    );
    Ok(Some(pose))
}

fn vision_feeder_pipeline(
    node: Element<'_, '_>,
    id: &str,
    kind: &str,
    names: &[&str],
    default: &str,
) -> Result<CvPipeline> {
    if let Some(child) = names.iter().find_map(|name| xml::child(node, name)) {
        // SimpleXML names the pipeline element after the Java field
        // (`pipeline`, `trainingPipeline`, `feederPipeline`, ...). Re-root the
        // same element slice as `<cv-pipeline>` so attributes and nested
        // stages are preserved while using the canonical parser.
        let source = child.document().input_text();
        let raw = &source[child.range()];
        let name_end = raw[1..]
            .find(|character: char| {
                character.is_whitespace() || character == '>' || character == '/'
            })
            .map_or(raw.len(), |offset| offset + 1);
        let open_end = raw
            .find('>')
            .with_context(|| format!("{kind} {id} {} has no closing bracket", names[0]))?;
        let self_closing = open_end > 1 && raw.as_bytes()[open_end - 1] == b'/';
        let attributes = &raw[name_end..open_end - usize::from(self_closing)];
        let rewritten = if self_closing {
            format!("<cv-pipeline{attributes}/>")
        } else {
            let close_start = raw
                .rfind("</")
                .with_context(|| format!("{kind} {id} {} has no closing tag", names[0]))?;
            format!(
                "<cv-pipeline{attributes}>{}</cv-pipeline>",
                &raw[open_end + 1..close_start]
            )
        };
        CvPipeline::from_xml_str(&rewritten).with_context(|| format!("{kind} {id} {}", names[0]))
    } else {
        CvPipeline::from_xml_str(default).with_context(|| format!("{kind} {id} default pipeline"))
    }
}

fn vision_feeder_optional_string(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        node.attribute(*name)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

fn alias_number_attr(
    node: Element<'_, '_>,
    names: &[&str],
    fallback: f64,
    id: &str,
    kind: &str,
    label: &str,
) -> Result<f64> {
    let Some(name) = names.iter().find(|name| node.attribute(**name).is_some()) else {
        return Ok(fallback);
    };
    let value =
        xml::number_attr(node, name, fallback).with_context(|| format!("{kind} {id} {label}"))?;
    ensure!(value.is_finite(), "{kind} {id} {label} must be finite");
    Ok(value)
}

fn alias_int_attr(
    node: Element<'_, '_>,
    names: &[&str],
    fallback: i32,
    kind: &str,
    label: &str,
) -> Result<i32> {
    let Some(raw) = names.iter().find_map(|name| node.attribute(*name)) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i32>()
        .with_context(|| format!("{kind} invalid {label} {raw:?}"))
}

fn vision_feeder_bool_element(
    node: Element<'_, '_>,
    names: &[&str],
    attr_names: &[&str],
    fallback: bool,
    kind: &str,
    id: &str,
) -> Result<bool> {
    if let Some(child) = names.iter().find_map(|name| xml::child(node, name)) {
        let text = child.text().map(str::trim).unwrap_or("");
        return xml::boolean(text).with_context(|| format!("{kind} {id} {}", names[0]));
    }
    if let Some(raw) = attr_names.iter().find_map(|name| node.attribute(*name)) {
        return xml::boolean(raw).with_context(|| format!("{kind} {id} {}", attr_names[0]));
    }
    Ok(fallback)
}

/// Java `FeederVisionHelper.PipelineType` used by the push-pull feeder.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum PushPullPipelineType {
    #[default]
    ColorKeyed,
    CircularSymmetry,
}

impl PushPullPipelineType {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "ColorKeyed" => Ok(Self::ColorKeyed),
            "CircularSymmetry" => Ok(Self::CircularSymmetry),
            other => bail!("invalid pipeline-type {other:?}"),
        }
    }
}

/// Java `ReferencePushPullFeeder.CalibrationTrigger`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum PushPullCalibrationTrigger {
    None,
    OnFirstUse,
    #[default]
    UntilConfident,
    OnEachTapeFeed,
}

impl PushPullCalibrationTrigger {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "OnFirstUse" => Ok(Self::OnFirstUse),
            "UntilConfident" => Ok(Self::UntilConfident),
            "OnEachTapeFeed" => Ok(Self::OnEachTapeFeed),
            other => bail!("unsupported calibration-trigger {other:?}"),
        }
    }
}

/// Java `ReferencePushPullFeeder.OcrWrongPartAction`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum PushPullOcrWrongPartAction {
    None,
    SwapFeeders,
    #[default]
    SwapOrCreate,
    ChangePart,
    ChangePartAndClone,
}

impl PushPullOcrWrongPartAction {
    fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "None" => Ok(Self::None),
            "SwapFeeders" => Ok(Self::SwapFeeders),
            "SwapOrCreate" => Ok(Self::SwapOrCreate),
            "ChangePart" => Ok(Self::ChangePart),
            "ChangePartAndClone" => Ok(Self::ChangePartAndClone),
            other => bail!("invalid ocr-wrong-part-action {other:?}"),
        }
    }
}

/// Saved `RegionOfInterest` for OCR on a push-pull feeder.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PushPullRegionOfInterest {
    pub upper_left_corner: Pose,
    pub upper_right_corner: Pose,
    pub lower_left_corner: Pose,
    pub rectify: bool,
    pub offsets: Option<Pose>,
}

/// Saved `ReferencePushPullFeeder` configuration.
///
/// Mirrors the Java fields used for pick-location calculation, tape pump/pull
/// motion, vision calibration settings and OCR. OpenCV execution and actuator
/// calibration are not part of this model.
#[derive(Clone, Debug, PartialEq)]
pub struct PushPullFeeder {
    pub location: Pose,
    pub rotation_in_feeder: f64,
    pub normalize_pick_location: bool,
    pub snap_to_axis: bool,
    pub hole1_location: Pose,
    pub hole2_location: Pose,
    pub used_as_template: bool,
    pub calibrate_motion_x: bool,
    pub calibrate_motion_y: bool,
    pub feed_start_location: Pose,
    pub feed_mid1_location: Pose,
    pub feed_mid2_location: Pose,
    pub feed_mid3_location: Pose,
    pub feed_end_location: Pose,
    pub part_pitch_mm: f64,
    pub feed_pitch_mm: f64,
    pub feed_multiplier: u64,
    pub feed_speed_push1: f64,
    pub feed_speed_push2: f64,
    pub feed_speed_push3: f64,
    pub feed_speed_push_end: f64,
    pub feed_speed_pull3: f64,
    pub feed_speed_pull2: f64,
    pub feed_speed_pull1: f64,
    pub feed_speed_pull0: f64,
    pub included_push1: bool,
    pub included_push2: bool,
    pub included_push3: bool,
    pub included_push_end: bool,
    pub included_multi0: bool,
    pub included_multi1: bool,
    pub included_multi2: bool,
    pub included_multi3: bool,
    pub included_multi_end: bool,
    pub included_pull0: bool,
    pub included_pull1: bool,
    pub included_pull2: bool,
    pub included_pull3: bool,
    pub delay0: i32,
    pub delay1: i32,
    pub delay2: i32,
    pub delay3: i32,
    pub delay4: i32,
    pub additive_rotation: bool,
    pub actuator_name: Option<String>,
    pub peel_off_actuator_name: Option<String>,
    pub feed_count: u64,
    pub pipeline: Option<CvPipeline>,
    pub pipeline_type: PushPullPipelineType,
    pub ocr_font_name: String,
    pub ocr_font_size_pt: f64,
    pub ocr_region: Option<PushPullRegionOfInterest>,
    pub ocr_wrong_part_action: PushPullOcrWrongPartAction,
    pub ocr_discover_on_job_start: bool,
    pub ocr_stop_after_wrong_part: bool,
    pub precision_wanted_mm: f64,
    pub calibration_count: i32,
    pub sum_of_errors_mm: f64,
    pub sum_of_error_squares_mm: f64,
    pub calibration_tolerance_mm: f64,
    pub sprocket_hole_tolerance_mm: f64,
    pub row_location_tolerance_mm: f64,
    pub row_z_location_tolerance_mm: f64,
    pub calibrate_max_passes: i32,
    pub calibrate_tolerance_mm: f64,
    pub calibrate_min_statistic: i32,
    pub calibration_trigger: PushPullCalibrationTrigger,
    pub feed_options: FeedOptions,
    pub retries: FeederRetries,
}

impl PushPullFeeder {
    /// Parse a standalone `<feeder>` entry with the push-pull class name.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(Path::new("pushpull-feeder.xml"), source, "feeder", |node| {
            let class = node
                .attribute("class")
                .and_then(|class| class.rsplit('.').next());
            ensure!(
                matches!(class, None | Some("ReferencePushPullFeeder")),
                "expected a ReferencePushPullFeeder"
            );
            Self::parse(node, node.attribute("id").unwrap_or("pushpull"))
        })
    }

    pub(crate) fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let coordinates = |name: &str| -> Result<Pose> {
            let pose = xml::location(node, name)
                .with_context(|| format!("push-pull feeder {id} {name}"))?;
            ensure!(
                [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                    .into_iter()
                    .all(f64::is_finite),
                "push-pull feeder {id} has non-finite {name} coordinates"
            );
            Ok(pose)
        };
        let location = coordinates("location")?;
        let hole1_location = coordinates("hole-1-location")?;
        let hole2_location = coordinates("hole-2-location")?;
        let feed_start_location = coordinates("feed-start-location")?;
        let feed_mid1_location = coordinates("feed-mid-1-location")?;
        let feed_mid2_location = coordinates("feed-mid-2-location")?;
        let feed_mid3_location = coordinates("feed-mid-3-location")?;
        let feed_end_location = coordinates("feed-end-location")?;
        let part_pitch_mm = xml::length_mm_or(node, "part-pitch", 4.0)
            .with_context(|| format!("push-pull feeder {id} part-pitch"))?;
        let feed_pitch_mm = xml::length_mm_or(node, "feed-pitch", 4.0)
            .with_context(|| format!("push-pull feeder {id} feed-pitch"))?;
        ensure!(
            part_pitch_mm.is_finite() && part_pitch_mm > 0.0,
            "push-pull feeder {id} part-pitch must be finite and positive"
        );
        ensure!(
            feed_pitch_mm.is_finite() && feed_pitch_mm > 0.0,
            "push-pull feeder {id} feed-pitch must be finite and positive"
        );
        let feed_multiplier = match node.attribute("feed-multiplier") {
            Some(raw) => raw.trim().parse::<u64>().with_context(|| {
                format!("push-pull feeder {id} invalid feed-multiplier {raw:?}")
            })?,
            None => 1,
        };
        ensure!(
            feed_multiplier > 0,
            "push-pull feeder {id} feed-multiplier must be positive"
        );
        let rotation_in_feeder = xml::number_attr(node, "rotation-in-feeder", 0.0)
            .with_context(|| format!("push-pull feeder {id} rotation-in-feeder"))?;
        let speed = |name: &str| -> Result<f64> {
            let value = if let Some(child) = xml::child(node, name) {
                let text = child
                    .text()
                    .with_context(|| format!("empty push-pull feeder {id} {name}"))?
                    .trim();
                text.parse::<f64>()
                    .with_context(|| format!("invalid push-pull feeder {id} {name} {text:?}"))?
            } else {
                xml::number_attr(node, name, 1.0)?
            };
            ensure!(
                value.is_finite() && value > 0.0,
                "push-pull feeder {id} {name} must be finite and positive"
            );
            Ok(value)
        };
        let feed_count = match node.attribute("feed-count") {
            Some(raw) => raw
                .trim()
                .parse::<u64>()
                .with_context(|| format!("push-pull feeder {id} invalid feed-count {raw:?}"))?,
            None => 0,
        };
        let int_attr = |name: &str, default: i32| -> Result<i32> {
            match node.attribute(name) {
                Some(raw) => raw
                    .trim()
                    .parse::<i32>()
                    .with_context(|| format!("push-pull feeder {id} invalid {name} {raw:?}")),
                None => Ok(default),
            }
        };
        let calibration_count = int_attr("calibration-count", 0)?;
        ensure!(
            calibration_count >= 0,
            "push-pull feeder {id} calibration-count must not be negative"
        );
        let calibrate_max_passes = int_attr("calibrate-max-passes", 3)?;
        let calibrate_min_statistic = int_attr("calibrate-min-statistic", 2)?;
        ensure!(
            calibrate_max_passes >= 0 && calibrate_min_statistic >= 0,
            "push-pull feeder {id} calibration limits must not be negative"
        );
        let number_attr = |name: &str, default: f64| -> Result<f64> {
            xml::number_attr(node, name, default)
                .with_context(|| format!("push-pull feeder {id} {name}"))
        };
        let precision_wanted_mm = xml::length_mm_or(node, "precision-wanted", 0.1)
            .with_context(|| format!("push-pull feeder {id} precision-wanted"))?;
        ensure!(
            precision_wanted_mm.is_finite() && precision_wanted_mm > 0.0,
            "push-pull feeder {id} precision-wanted must be finite and positive"
        );
        let sum_of_errors_mm = xml::length_mm_or(node, "sum-of-errors", 0.0)
            .with_context(|| format!("push-pull feeder {id} sum-of-errors"))?;
        let sum_of_error_squares_mm = xml::length_mm_or(node, "sum-of-error-squares", 0.0)
            .with_context(|| format!("push-pull feeder {id} sum-of-error-squares"))?;
        ensure!(
            sum_of_errors_mm.is_finite() && sum_of_error_squares_mm.is_finite(),
            "push-pull feeder {id} calibration sums must be finite"
        );
        for (name, value) in [
            (
                "calibration-tolerance-mm",
                number_attr("calibration-tolerance-mm", 1.95)?,
            ),
            (
                "sprocket-hole-tolerance-mm",
                number_attr("sprocket-hole-tolerance-mm", 0.6)?,
            ),
            (
                "row-location-tolerance-mm",
                number_attr("row-location-tolerance-mm", 4.0)?,
            ),
            (
                "row-Z-location-tolerance-mm",
                number_attr("row-Z-location-tolerance-mm", 1.0)?,
            ),
            (
                "calibrate-tolerance-mm",
                number_attr("calibrate-tolerance-mm", 0.3)?,
            ),
            ("ocr-font-size-pt", number_attr("ocr-font-size-pt", 7.0)?),
        ] {
            ensure!(
                value.is_finite() && value >= 0.0,
                "push-pull feeder {id} {name} must be finite and not negative"
            );
        }
        let pipeline = xml::child(node, "pipeline")
            .map(CvPipeline::parse_node)
            .transpose()
            .with_context(|| format!("push-pull feeder {id} pipeline"))?;
        let ocr_region = match xml::child(node, "ocr-region") {
            Some(region) => Some(PushPullRegionOfInterest {
                upper_left_corner: ocr_corner(region, "upper-left-corner", id)?,
                upper_right_corner: ocr_corner(region, "upper-right-corner", id)?,
                lower_left_corner: ocr_corner(region, "lower-left-corner", id)?,
                rectify: xml::bool_attr(region, "rectify", false)?,
                offsets: if xml::child(region, "offsets").is_some() {
                    Some(xml::location(region, "offsets")?)
                } else {
                    None
                },
            }),
            None => None,
        };
        let pipeline_type = match node.attribute("pipeline-type") {
            Some(value) => PushPullPipelineType::parse(value)?,
            None => PushPullPipelineType::default(),
        };
        let calibration_trigger = match node.attribute("calibration-trigger") {
            Some(value) => PushPullCalibrationTrigger::parse(value)?,
            None => PushPullCalibrationTrigger::default(),
        };
        let ocr_wrong_part_action = match node.attribute("ocr-wrong-part-action") {
            Some(value) => PushPullOcrWrongPartAction::parse(value)?,
            None => PushPullOcrWrongPartAction::default(),
        };
        let optional_name = |name: &str| -> Option<String> {
            node.attribute(name)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let model = Self {
            location,
            rotation_in_feeder,
            normalize_pick_location: xml::bool_attr(node, "normalize-pick-location", true)?,
            snap_to_axis: xml::bool_attr(node, "snap-to-axis", true)?,
            hole1_location,
            hole2_location,
            used_as_template: xml::bool_attr(node, "used-as-template", false)?,
            calibrate_motion_x: xml::bool_attr(node, "calibrate-motion-x", true)?,
            calibrate_motion_y: xml::bool_attr(node, "calibrate-motion-y", true)?,
            feed_start_location,
            feed_mid1_location,
            feed_mid2_location,
            feed_mid3_location,
            feed_end_location,
            part_pitch_mm,
            feed_pitch_mm,
            feed_multiplier,
            feed_speed_push1: speed("feed-speed-push-1")?,
            feed_speed_push2: speed("feed-speed-push-2")?,
            feed_speed_push3: speed("feed-speed-push-3")?,
            feed_speed_push_end: speed("feed-speed-push-end")?,
            feed_speed_pull3: speed("feed-speed-pull-3")?,
            feed_speed_pull2: speed("feed-speed-pull-2")?,
            feed_speed_pull1: speed("feed-speed-pull-1")?,
            feed_speed_pull0: speed("feed-speed-pull-0")?,
            included_push1: xml::bool_attr(node, "included-push-1", false)?,
            included_push2: xml::bool_attr(node, "included-push-2", false)?,
            included_push3: xml::bool_attr(node, "included-push-3", false)?,
            included_push_end: xml::bool_attr(node, "included-push-end", true)?,
            included_multi0: xml::bool_attr(node, "included-multi-0", true)?,
            included_multi1: xml::bool_attr(node, "included-multi-1", false)?,
            included_multi2: xml::bool_attr(node, "included-multi-2", false)?,
            included_multi3: xml::bool_attr(node, "included-multi-3", false)?,
            included_multi_end: xml::bool_attr(node, "included-multi-end", true)?,
            included_pull0: xml::bool_attr(node, "included-pull-0", true)?,
            included_pull1: xml::bool_attr(node, "included-pull-1", false)?,
            included_pull2: xml::bool_attr(node, "included-pull-2", false)?,
            included_pull3: xml::bool_attr(node, "included-pull-3", false)?,
            delay0: int_attr("delay-0", 0)?,
            delay1: int_attr("delay-1", 0)?,
            delay2: int_attr("delay-2", 0)?,
            delay3: int_attr("delay-3", 0)?,
            delay4: int_attr("delay-4", 0)?,
            additive_rotation: xml::bool_attr(node, "additive-rotation", true)?,
            actuator_name: optional_name("actuator-name"),
            peel_off_actuator_name: optional_name("peel-off-actuator-name"),
            feed_count,
            pipeline,
            pipeline_type,
            ocr_font_name: node
                .attribute("ocr-font-name")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("Liberation Mono")
                .to_owned(),
            ocr_font_size_pt: number_attr("ocr-font-size-pt", 7.0)?,
            ocr_region,
            ocr_wrong_part_action,
            ocr_discover_on_job_start: xml::bool_attr(node, "ocr-discover-on-job-start", true)?,
            ocr_stop_after_wrong_part: xml::bool_attr(node, "ocr-stop-after-wrong-part", false)?,
            precision_wanted_mm,
            calibration_count,
            sum_of_errors_mm,
            sum_of_error_squares_mm,
            calibration_tolerance_mm: number_attr("calibration-tolerance-mm", 1.95)?,
            sprocket_hole_tolerance_mm: number_attr("sprocket-hole-tolerance-mm", 0.6)?,
            row_location_tolerance_mm: number_attr("row-location-tolerance-mm", 4.0)?,
            row_z_location_tolerance_mm: number_attr("row-Z-location-tolerance-mm", 1.0)?,
            calibrate_max_passes,
            calibrate_tolerance_mm: number_attr("calibrate-tolerance-mm", 0.3)?,
            calibrate_min_statistic,
            calibration_trigger,
            feed_options: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
            retries: FeederRetries::parse(node, id)?,
        };
        Ok(model)
    }

    pub fn is_vision_enabled(&self) -> bool {
        self.calibration_trigger != PushPullCalibrationTrigger::None
    }

    pub fn supports_feed_options(&self) -> bool {
        true
    }

    /// Java push-pull allows taking a part back unless the next feed is skipped.
    pub fn can_take_back_part(&self) -> bool {
        self.feed_options != FeedOptions::SkipNext
    }

    /// Number of parts produced by one tape feed cycle.
    /// Mirrors `FeederVisionHelper.getPartsPerFeedCycle`.
    pub fn parts_per_feed_cycle(&self) -> Result<u64> {
        ensure!(
            self.part_pitch_mm.is_finite()
                && self.part_pitch_mm > 0.0
                && self.feed_pitch_mm.is_finite()
                && self.feed_pitch_mm > 0.0,
            "push-pull feeder pitches must be finite and positive"
        );
        ensure!(
            self.feed_multiplier > 0,
            "push-pull feeder feed-multiplier must be positive"
        );
        let feeds_per_part = (self.part_pitch_mm / self.feed_pitch_mm).ceil();
        let parts_per_cycle = (feeds_per_part * self.feed_pitch_mm / self.part_pitch_mm).ceil();
        let scaled = parts_per_cycle * self.feed_multiplier as f64;
        ensure!(
            scaled.is_finite() && scaled >= 1.0 && scaled <= u64::MAX as f64,
            "push-pull feeder parts-per-feed-cycle is out of range"
        );
        Ok((scaled + 0.5).floor() as u64)
    }

    /// Number of physical tape actuations for one feed call.
    pub fn feeds_per_cycle(&self) -> Result<u64> {
        let feeds_per_part = (self.part_pitch_mm / self.feed_pitch_mm).ceil();
        ensure!(
            feeds_per_part.is_finite() && feeds_per_part >= 0.0,
            "push-pull feeder feeds-per-part is out of range"
        );
        (feeds_per_part as u64)
            .checked_mul(self.feed_multiplier)
            .context("push-pull feeder feed multiplier overflow")
    }

    /// Java `isPrecisionSufficient`.
    pub fn is_precision_sufficient(&self) -> bool {
        if self.calibration_count < self.calibrate_min_statistic {
            return false;
        }
        let confidence = self.precision_confidence_limit_mm();
        confidence / self.precision_wanted_mm <= 1.0
    }

    pub fn precision_average_mm(&self) -> f64 {
        if self.calibration_count > 0 {
            self.sum_of_errors_mm / self.calibration_count as f64
        } else {
            0.0
        }
    }

    /// Mirrors Java `getPrecisionConfidenceLimit` including its scatter formula.
    pub fn precision_confidence_limit_mm(&self) -> f64 {
        if self.calibration_count >= 2 {
            let count = self.calibration_count as f64;
            let variance = self.sum_of_error_squares_mm / (count - 1.0);
            let scatter = (variance / count.sqrt()).max(0.0).sqrt();
            scatter * 1.64
        } else {
            0.0
        }
    }

    pub fn add_calibration_error_mm(&mut self, error_mm: f64) {
        self.sum_of_errors_mm += error_mm;
        self.sum_of_error_squares_mm += error_mm * error_mm;
        self.calibration_count += 1;
    }

    pub fn reset_calibration_statistics(&mut self) {
        self.sum_of_errors_mm = 0.0;
        self.sum_of_error_squares_mm = 0.0;
        self.calibration_count = 0;
    }

    /// Java `getPickLocation(partInCycle, visionOffset)` using the EIA-481
    /// sprocket-hole orientation and feeder-local part pitch offsets.
    pub fn pick_location_for_feed_count(
        &self,
        feed_count: u64,
        vision_offset: Option<Pose>,
    ) -> Result<Pose> {
        let parts = self.parts_per_feed_cycle()?;
        ensure!(parts > 0, "push-pull feeder has no parts per feed cycle");
        let part_in_cycle = ((feed_count % parts + parts - 1) % parts) + 1;
        let offset_pitches = (parts - part_in_cycle) % parts;
        let (hx, hy) = (
            self.hole2_location.x_mm - self.hole1_location.x_mm,
            self.hole2_location.y_mm - self.hole1_location.y_mm,
        );
        let distance = hx.hypot(hy);
        let (ux, uy) = if distance.is_finite() && distance > 0.0 {
            (hx / distance, hy / distance)
        } else {
            (0.0, 1.0)
        };
        let rotation_tape = uy.atan2(ux).to_degrees();
        let mut transform = self.location;
        transform.rotation_deg = rotation_tape;
        if let Some(offset) = vision_offset {
            transform.x_mm -= offset.x_mm;
            transform.y_mm -= offset.y_mm;
            transform.z_mm -= offset.z_mm;
            transform.rotation_deg -= offset.rotation_deg;
        }
        let local = Pose {
            x_mm: self.part_pitch_mm * offset_pitches as f64,
            y_mm: 0.0,
            z_mm: 0.0,
            rotation_deg: self.rotation_in_feeder,
        };
        let (sin, cos) = transform.rotation_deg.to_radians().sin_cos();
        let rotated = Pose {
            x_mm: local.x_mm * cos - local.y_mm * sin,
            y_mm: local.x_mm * sin + local.y_mm * cos,
            ..local
        };
        let pose = Pose {
            x_mm: rotated.x_mm + transform.x_mm,
            y_mm: rotated.y_mm + transform.y_mm,
            z_mm: rotated.z_mm + transform.z_mm,
            rotation_deg: rotated.rotation_deg + transform.rotation_deg,
        };
        ensure!(
            [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                .into_iter()
                .all(f64::is_finite),
            "push-pull feeder pick location is not finite"
        );
        Ok(pose)
    }

    pub fn pick_location(&self) -> Result<Pose> {
        self.pick_location_for_feed_count(self.feed_count, None)
    }
}

fn ocr_corner(region: Element<'_, '_>, name: &str, id: &str) -> Result<Pose> {
    let pose = xml::location(region, name)
        .with_context(|| format!("push-pull feeder {id} ocr-region {name}"))?;
    ensure!(
        [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
            .into_iter()
            .all(f64::is_finite),
        "push-pull feeder {id} has non-finite ocr-region {name} coordinates"
    );
    Ok(pose)
}

#[derive(Debug)]
enum Geometry {
    Fixed(Option<Pose>),
    Rapid(RapidFeeder),
    Tube(TubeFeeder),
    Auto(AutoFeeder),
    Schultz(Box<SchultzFeeder>),
    Blinds(Box<BlindsFeeder>),
    LoosePart(Box<LoosePartFeeder>),
    AdvancedLoosePart(Box<AdvancedLoosePartFeeder>),
    Heap(Box<HeapFeeder>),
    Photon(Box<PhotonFeeder>),
    PushPull(Box<PushPullFeeder>),
    Drag(Drag),
    Lever(Lever),
    Tray(Tray),
    Strip(Strip),
    Unmodeled,
}

#[derive(Debug)]
pub(crate) struct Drag {
    pub(crate) location: Pose,
    feed_start: Pose,
    feed_end: Pose,
    part_pitch_mm: f64,
    feed_speed: f64,
    actuator_name: String,
    peel_off_actuator_name: Option<String>,
    backoff_distance_mm: f64,
    pub(crate) vision_enabled: bool,
    pub(crate) vision_template_image_name: Option<String>,
    pub(crate) vision_area_of_interest: Option<[u32; 4]>,
}

#[derive(Debug)]
pub(crate) struct Lever {
    pub(crate) location: Pose,
    feed_start: Pose,
    feed_end: Pose,
    part_pitch_mm: f64,
    feed_speed: f64,
    actuator_name: String,
    peel_off_actuator_name: Option<String>,
    pub(crate) vision_enabled: bool,
    pub(crate) vision_template_image_name: Option<String>,
    pub(crate) vision_area_of_interest: Option<[u32; 4]>,
}

/// Legacy rotated-tray fields that Java migrates on load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LegacyTrayRotation {
    pub tray_rotation_deg: f64,
    pub component_rotation_deg: f64,
    pub legacy_order: bool,
}

#[derive(Debug)]
struct Tray {
    origin: Pose,
    offsets_mm: [f64; 2],
    tray_rotation_deg: f64,
    columns: u64,
    rows: u64,
    column_major: bool,
    rotated: bool,
    capacity: u64,
    legacy_rotation_migration: Option<LegacyTrayRotation>,
}

#[derive(Clone, Debug)]
pub(crate) struct Strip {
    pub(crate) reference: Pose,
    pub(crate) last: Pose,
    pub(crate) part_pitch: f64,
    pub(crate) class_name: Option<String>,
    pub(crate) parallax_diameter_mm: f64,
    pub(crate) parallax_angle_deg: f64,
    pub(crate) extrapolation_mm: f64,
    pub(crate) has_reference_hole: bool,
    pub(crate) has_reference_hole_z: bool,
    width: f64,
    reference_hole_to_part_linear_mm: f64,
    rotation: f64,
    eia: bool,
    capacity: Option<u64>,
    pub(crate) vision_enabled: bool,
    #[cfg(feature = "controller")]
    has_saved_hole_coordinates: bool,
}

#[derive(Default)]
pub(crate) struct FeedSlot {
    pub pocket: Option<u64>,
    pub pick_pose: Option<Pose>,
}

impl Feeder {
    pub fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let class = node
            .attribute("class")
            .and_then(|name| name.rsplit('.').next());
        let mut initial = Cursor {
            count: 0,
            feeded_count: 0,
            mode: FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))?,
        };
        let geometry = match class {
            Some("RapidFeeder") => Geometry::Rapid(RapidFeeder::parse(node, id)?),
            Some("ReferenceAutoFeeder") => {
                let auto = AutoFeeder::parse(node, id)?;
                initial.mode = auto.feed_options;
                Geometry::Auto(auto)
            }
            Some("ReferenceTubeFeeder") => {
                let tube = TubeFeeder::parse(node, id)?;
                initial.mode = tube.feed_options;
                Geometry::Tube(tube)
            }
            Some("SchultzFeeder" | "SlotSchultzFeeder") => {
                let schultz = SchultzFeeder::parse(node, id)?;
                initial.mode = schultz.feed_options;
                Geometry::Schultz(Box::new(schultz))
            }
            Some("BlindsFeeder") => {
                let blinds = BlindsFeeder::parse(node, id)?;
                initial.count = blinds.feed_count;
                initial.mode = blinds.feed_options;
                Geometry::Blinds(Box::new(blinds))
            }
            Some("ReferenceLoosePartFeeder") => {
                let loose = LoosePartFeeder::parse(node, id)?;
                initial.mode = loose.feed_options;
                Geometry::LoosePart(Box::new(loose))
            }
            Some("AdvancedLoosePartFeeder") => {
                let loose = AdvancedLoosePartFeeder::parse(node, id)?;
                initial.mode = loose.feed_options;
                Geometry::AdvancedLoosePart(Box::new(loose))
            }
            Some("ReferenceHeapFeeder") => {
                let heap = HeapFeeder::parse(node, id)?;
                initial.mode = heap.feed_options;
                Geometry::Heap(Box::new(heap))
            }
            Some("PhotonFeeder") => {
                let photon = PhotonFeeder::parse(node, id)?;
                initial.mode = photon.feed_options;
                Geometry::Photon(Box::new(photon))
            }
            Some("ReferenceTrayFeeder" | "ReferenceRotatedTrayFeeder") => {
                let rotated = class == Some("ReferenceRotatedTrayFeeder");
                initial.count = count(node, "feed-count", 0)?;
                if rotated {
                    initial.mode = FeedOptions::Normal; // The rotated tray always advances.
                }
                Geometry::Tray(Tray::parse(node, rotated, &mut initial.count)?)
            }
            Some("ReferenceStripFeeder") => {
                initial.count = count(node, "feed-count", 0)?;
                Geometry::Strip(Strip::parse(node)?)
            }
            Some("ReferenceDragFeeder") => Geometry::Drag(Drag::parse(node, id)?),
            Some("ReferenceLeverFeeder") => Geometry::Lever(Lever::parse(node, id)?),
            Some("ReferencePushPullFeeder") => {
                let push_pull = PushPullFeeder::parse(node, id)?;
                initial.count = push_pull.feed_count;
                initial.mode = push_pull.feed_options;
                Geometry::PushPull(Box::new(push_pull))
            }
            _ => Geometry::Unmodeled,
        };
        Ok(Self {
            id: id.into(),
            initial,
            geometry,
        })
    }

    pub fn parse_slot(slot: Element<'_, '_>, id: &str, feeder: Element<'_, '_>) -> Result<Self> {
        let mut definition = Self::parse(slot, id)?;
        let pose = slot_pick_pose(slot, feeder)?;
        match SlotKind::optional_from_node(slot) {
            Some(SlotKind::Auto) => {
                let mut auto = AutoFeeder::parse(slot, id)?;
                auto.location = Some(pose);
                definition.initial.mode = auto.feed_options;
                definition.geometry = Geometry::Auto(auto);
            }
            Some(SlotKind::Schultz) => {
                let mut schultz = SchultzFeeder::parse(slot, id)?;
                schultz.location = Some(pose);
                definition.initial.mode = schultz.feed_options;
                definition.geometry = Geometry::Schultz(Box::new(schultz));
            }
            None => definition.geometry = Geometry::Fixed(Some(pose)),
        }
        Ok(definition)
    }

    pub fn cursor(&self) -> Cursor {
        self.initial
    }

    /// True for `ReferenceRotatedTrayFeeder` entries.
    pub(crate) fn is_rotated_tray(&self) -> bool {
        matches!(&self.geometry, Geometry::Tray(tray) if tray.rotated)
    }

    /// Saved `feed-options` from the feeder definition.
    pub(crate) fn feed_options(&self) -> FeedOptions {
        self.initial.mode
    }

    /// Legacy rotated-tray migration data captured while parsing the model.
    pub(crate) fn legacy_tray_rotation(&self) -> Option<LegacyTrayRotation> {
        match &self.geometry {
            Geometry::Tray(tray) => tray.legacy_rotation_migration,
            _ => None,
        }
    }

    pub(crate) fn strip(&self) -> Option<&Strip> {
        match &self.geometry {
            Geometry::Strip(strip) => Some(strip),
            _ => None,
        }
    }

    pub(crate) fn loose_part(&self) -> Option<&LoosePartFeeder> {
        match &self.geometry {
            Geometry::LoosePart(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn advanced_loose_part(&self) -> Option<&AdvancedLoosePartFeeder> {
        match &self.geometry {
            Geometry::AdvancedLoosePart(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn heap(&self) -> Option<&HeapFeeder> {
        match &self.geometry {
            Geometry::Heap(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn push_pull(&self) -> Option<&PushPullFeeder> {
        match &self.geometry {
            Geometry::PushPull(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn drag(&self) -> Option<&Drag> {
        match &self.geometry {
            Geometry::Drag(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn lever(&self) -> Option<&Lever> {
        match &self.geometry {
            Geometry::Lever(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn blinds(&self) -> Option<&BlindsFeeder> {
        match &self.geometry {
            Geometry::Blinds(model) => Some(model),
            _ => None,
        }
    }

    #[cfg(feature = "controller")]
    pub fn requires_live_vision(&self) -> bool {
        match &self.geometry {
            Geometry::Strip(strip) => strip.vision_enabled,
            Geometry::LoosePart(_) | Geometry::AdvancedLoosePart(_) | Geometry::Heap(_) => true,
            Geometry::Drag(drag) => drag.vision_enabled,
            Geometry::Lever(lever) => lever.vision_enabled,
            Geometry::PushPull(push_pull) => push_pull.is_vision_enabled(),
            Geometry::Blinds(blinds) => blinds.vision_enabled,
            _ => false,
        }
    }

    /// Saved starting pocket and cursor limit for feeders that advance pockets in live jobs.
    #[cfg(feature = "controller")]
    pub fn live_pockets(&self) -> Result<Option<(u64, u64)>> {
        self.live_pockets_with_vision(false)
    }

    #[cfg(feature = "controller")]
    pub fn live_pockets_with_vision(&self, allow: bool) -> Result<Option<(u64, u64)>> {
        let capacity = match &self.geometry {
            Geometry::Tray(tray) => tray.capacity,
            Geometry::PushPull(_) => u64::MAX,
            Geometry::Blinds(blinds) => {
                let last = blinds.effective_last_pocket();
                let capacity = i64::from(last) - i64::from(blinds.first_pocket) + 1;
                ensure!(
                    capacity >= 0,
                    "Blinds feeder {} has an invalid pocket range",
                    self.id
                );
                let capacity = capacity as u64;
                ensure!(
                    self.initial.count <= capacity,
                    "Blinds feeder {} feed-count exceeds its pocket range",
                    self.id
                );
                capacity
            }
            Geometry::Strip(strip) => {
                ensure!(
                    allow || !strip.vision_enabled,
                    "strip feeder {} requires camera alignment; live jobs require vision-enabled=false for a static strip",
                    self.id
                );
                ensure!(
                    strip.has_saved_hole_coordinates,
                    "strip feeder {} requires saved reference hole X/Y/Z and last hole X/Y",
                    self.id
                );
                // Java uses a signed int cursor. A zero max-feed-count leaves the
                // physical strip length to the operator.
                let java_limit = i32::MAX as u64;
                let capacity = strip.capacity.unwrap_or(java_limit);
                ensure!(
                    self.initial.count <= java_limit && capacity <= java_limit,
                    "strip feeder {} feed-count or max-feed-count exceeds the OpenPnP cursor range",
                    self.id
                );
                capacity
            }
            _ => return Ok(None),
        };
        Ok(Some((self.initial.count, capacity)))
    }

    pub fn feed(&self, cursor: &mut Cursor) -> Result<Option<FeedSlot>> {
        let (pocket, pick_pose) = match &self.geometry {
            Geometry::Unmodeled => return Ok(Some(FeedSlot::default())),
            Geometry::Fixed(pose) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: *pose,
                }));
            }
            Geometry::Rapid(rapid) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: Some(rapid.pick_location()),
                }));
            }
            Geometry::Tube(tube) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: tube.location,
                }));
            }
            Geometry::Auto(auto) => {
                // The physical feed can be skipped, but the fixed pick
                // location stays the same and Java still lets the pick run.
                if cursor.mode == FeedOptions::SkipNext {
                    cursor.mode = FeedOptions::Normal;
                }
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: auto.location,
                }));
            }
            Geometry::Schultz(schultz) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: schultz.location,
                }));
            }
            Geometry::Blinds(blinds) => {
                if blinds.is_empty_at_feed_count(cursor.count) {
                    return Ok(None);
                }
                let pocket = cursor
                    .count
                    .checked_add(1)
                    .context("Blinds feeder feed count overflow")?;
                let pick_pose = blinds
                    .pick_location_for_feed_count(pocket)
                    .with_context(|| format!("Blinds feeder {}", self.id))?;
                cursor.count = pocket;
                return Ok(Some(FeedSlot {
                    pocket: Some(pocket),
                    pick_pose: Some(pick_pose),
                }));
            }
            Geometry::LoosePart(loose) => {
                if cursor.mode == FeedOptions::SkipNext {
                    cursor.mode = FeedOptions::Normal;
                }
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: loose.pick_location(),
                }));
            }
            Geometry::AdvancedLoosePart(loose) => {
                if cursor.mode == FeedOptions::SkipNext {
                    cursor.mode = FeedOptions::Normal;
                }
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: loose.pick_location(),
                }));
            }
            Geometry::Heap(heap) => {
                if cursor.mode == FeedOptions::SkipNext {
                    cursor.mode = FeedOptions::Normal;
                }
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: heap.pick_location(),
                }));
            }
            Geometry::Photon(photon) => {
                if cursor.mode == FeedOptions::SkipNext {
                    cursor.mode = FeedOptions::Normal;
                }
                // The Photon slot table is runtime state; use the saved
                // location, or the saved slot offset as an offline fallback.
                let pick_pose = photon.location.or(photon.offset).with_context(|| {
                    format!("Photon feeder {} has no configured offset", self.id)
                })?;
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: Some(pick_pose),
                }));
            }
            Geometry::PushPull(push_pull) => {
                // Java advances the feed count after a normal feed and keeps
                // the current count for SkipNext/Disable feeds.
                match cursor.mode {
                    FeedOptions::Normal => {
                        cursor.count = cursor
                            .count
                            .checked_add(1)
                            .context("push-pull feed count overflow")?;
                    }
                    FeedOptions::SkipNext => cursor.mode = FeedOptions::Normal,
                    FeedOptions::Disable => {}
                }
                let pick_pose = push_pull
                    .pick_location_for_feed_count(cursor.count, None)
                    .with_context(|| format!("push-pull feeder {}", self.id))?;
                return Ok(Some(FeedSlot {
                    pocket: Some(cursor.count),
                    pick_pose: Some(pick_pose),
                }));
            }
            Geometry::Drag(drag) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: Some(apply_part_pitch(
                        cursor,
                        drag.location,
                        drag.part_pitch_mm,
                        true,
                    )),
                }));
            }
            Geometry::Lever(lever) => {
                // Java applies the two-part offset only when vision is enabled
                // and returns the saved pick location otherwise. The two-part
                // cycle still advances so every second feed is skipped.
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: Some(apply_part_pitch(
                        cursor,
                        lever.location,
                        lever.part_pitch_mm,
                        lever.vision_enabled,
                    )),
                }));
            }
            Geometry::Tray(tray) => {
                if cursor.count >= tray.capacity {
                    return Ok(None);
                }
                let pocket = cursor.next_pocket()?;
                (pocket, tray.pick_pose_for_count(pocket))
            }
            Geometry::Strip(strip) => {
                let pocket = cursor.next_pocket()?;
                if strip.capacity.is_some_and(|capacity| pocket > capacity) {
                    return Ok(None);
                }
                (pocket, strip.pose(pocket))
            }
        };
        ensure!(
            [
                pick_pose.x_mm,
                pick_pose.y_mm,
                pick_pose.z_mm,
                pick_pose.rotation_deg
            ]
            .iter()
            .all(|coordinate| coordinate.is_finite()),
            "non-finite pocket coordinates for {}",
            self.id
        );
        cursor.count = pocket;
        if cursor.mode == FeedOptions::SkipNext {
            cursor.mode = FeedOptions::Normal;
        }
        Ok(Some(FeedSlot {
            pocket: Some(pocket),
            pick_pose: Some(pick_pose),
        }))
    }
}

impl Cursor {
    fn next_pocket(self) -> Result<u64> {
        if self.count == 0 || self.mode == FeedOptions::Normal {
            self.count.checked_add(1).context("feed count overflow")
        } else {
            Ok(self.count)
        }
    }
}

fn apply_part_pitch(
    cursor: &mut Cursor,
    location: Pose,
    part_pitch_mm: f64,
    apply_offset: bool,
) -> Pose {
    let mut pick_pose = location;
    if cursor.feeded_count == 0 && part_pitch_mm == 2.0 {
        cursor.feeded_count = 2;
    }
    if cursor.feeded_count > 0 {
        cursor.feeded_count -= 1;
        if apply_offset && cursor.feeded_count > 0 {
            // Java's 2 mm pitch feeds two parts at once. Offset the first pick by
            // one 2 mm pitch, then pick the next part at the saved location.
            pick_pose.x_mm -= 2.0 * cursor.feeded_count as f64;
        }
    }
    pick_pose
}

struct ActuatorBasics {
    location: Pose,
    feed_start: Pose,
    feed_end: Pose,
    part_pitch_mm: f64,
    feed_speed: f64,
    actuator_name: String,
    peel_off_actuator_name: Option<String>,
    vision_enabled: bool,
    vision_template_image_name: Option<String>,
    vision_area_of_interest: Option<[u32; 4]>,
}

impl ActuatorBasics {
    fn parse(node: Element<'_, '_>, id: &str, kind: &str) -> Result<Self> {
        let required_location = |name: &str| -> Result<Pose> {
            xml::child(node, name)
                .with_context(|| format!("{kind} feeder {id} requires {name}"))?;
            xml::location(node, name).with_context(|| format!("{kind} feeder {id} {name}"))
        };
        let location = required_location("location")?;
        let feed_start = required_location("feed-start-location")?;
        let feed_end = required_location("feed-end-location")?;
        for (name, pose) in [
            ("location", location),
            ("feed-start-location", feed_start),
            ("feed-end-location", feed_end),
        ] {
            ensure!(
                [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                    .into_iter()
                    .all(f64::is_finite),
                "{kind} feeder {id} has non-finite {name} coordinates"
            );
        }
        let part_pitch_mm = xml::length_mm_or(node, "part-pitch", 4.0)
            .with_context(|| format!("{kind} feeder {id} part-pitch"))?;
        ensure!(
            part_pitch_mm.is_finite() && part_pitch_mm > 0.0,
            "{kind} feeder {id} part-pitch must be finite and positive"
        );
        let feed_speed = if let Some(element) = xml::child(node, "feed-speed") {
            let text = element
                .text()
                .with_context(|| format!("empty {kind} feeder {id} feed-speed"))?
                .trim();
            text.parse::<f64>()
                .with_context(|| format!("invalid {kind} feeder {id} feed-speed {text:?}"))?
        } else {
            xml::number_attr(node, "feed-speed", 1.0)?
        };
        ensure!(
            feed_speed.is_finite() && feed_speed > 0.0,
            "{kind} feeder {id} feed-speed must be finite and positive"
        );
        let actuator_name = node
            .attribute("actuator-name")
            .filter(|name| !name.trim().is_empty())
            .with_context(|| format!("{kind} feeder {id} requires actuator-name"))?
            .trim()
            .to_owned();
        let peel_off_actuator_name = node
            .attribute("peel-off-actuator-name")
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let (vision_enabled, vision_template_image_name, vision_area_of_interest) = if let Some(
            vision,
        ) =
            xml::child(node, "vision")
        {
            let enabled = xml::bool_attr(vision, "enabled", false)?;
            let template = vision
                .attribute("template-image-name")
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
            let area = match xml::child(vision, "area-of-interest") {
                Some(rect) => {
                    let number = |name: &str| -> Result<i64> {
                        let raw = rect.attribute(name).with_context(|| {
                            format!("{kind} feeder {id} area-of-interest requires {name}")
                        })?;
                        raw.trim().parse::<i64>().with_context(|| {
                            format!("{kind} feeder {id} invalid area-of-interest {name} {raw:?}")
                        })
                    };
                    let x = number("x")?;
                    let y = number("y")?;
                    let width = number("width")?;
                    let height = number("height")?;
                    ensure!(
                        x >= 0 && y >= 0 && width > 0 && height > 0,
                        "{kind} feeder {id} area-of-interest must have non-negative x/y and positive width/height"
                    );
                    Some([
                        u32::try_from(x).context("area-of-interest x overflow")?,
                        u32::try_from(y).context("area-of-interest y overflow")?,
                        u32::try_from(width).context("area-of-interest width overflow")?,
                        u32::try_from(height).context("area-of-interest height overflow")?,
                    ])
                }
                None => None,
            };
            (enabled, template, area)
        } else {
            (false, None, None)
        };
        Ok(Self {
            location,
            feed_start,
            feed_end,
            part_pitch_mm,
            feed_speed,
            actuator_name,
            peel_off_actuator_name,
            vision_enabled,
            vision_template_image_name,
            vision_area_of_interest,
        })
    }
}

impl Drag {
    fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let ActuatorBasics {
            location,
            feed_start,
            feed_end,
            part_pitch_mm,
            feed_speed,
            actuator_name,
            peel_off_actuator_name,
            vision_enabled,
            vision_template_image_name,
            vision_area_of_interest,
        } = ActuatorBasics::parse(node, id, "drag")?;
        let backoff_distance_mm = xml::length_mm_or(node, "backoff-distance", 0.0)
            .with_context(|| format!("drag feeder {id} backoff-distance"))?;
        ensure!(
            backoff_distance_mm.is_finite() && backoff_distance_mm >= 0.0,
            "drag feeder {id} backoff-distance must be finite and not negative"
        );
        Ok(Self {
            location,
            feed_start,
            feed_end,
            part_pitch_mm,
            feed_speed,
            actuator_name,
            peel_off_actuator_name,
            backoff_distance_mm,
            vision_enabled,
            vision_template_image_name,
            vision_area_of_interest,
        })
    }
}

impl Lever {
    fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let ActuatorBasics {
            location,
            feed_start,
            feed_end,
            part_pitch_mm,
            feed_speed,
            actuator_name,
            peel_off_actuator_name,
            vision_enabled,
            vision_template_image_name,
            vision_area_of_interest,
        } = ActuatorBasics::parse(node, id, "lever")?;
        Ok(Self {
            location,
            feed_start,
            feed_end,
            part_pitch_mm,
            feed_speed,
            actuator_name,
            peel_off_actuator_name,
            vision_enabled,
            vision_template_image_name,
            vision_area_of_interest,
        })
    }
}

impl Tray {
    fn parse(node: Element<'_, '_>, rotated: bool, feed_count: &mut u64) -> Result<Self> {
        let (col_attribute, row_attribute) = if rotated {
            ("tray-count-cols", "tray-count-rows")
        } else {
            ("tray-count-x", "tray-count-y")
        };
        let columns = size(node, col_attribute)?;
        let rows = size(node, row_attribute)?;
        let capacity = columns
            .checked_mul(rows)
            .context("tray capacity overflow")?;
        let mut origin = xml::location(node, "location")?;
        let offsets = xml::location(node, "offsets")?;
        let mut column_major = !rotated && columns >= rows;
        let mut component_rotation = 0.0;
        let mut legacy_rotation_migration = None;
        if rotated {
            let mut legacy_order = xml::bool_attr(node, "legacy-picking-in-progress", false)?;
            component_rotation = xml::number_attr(node, "component-rotation-in-tray", 0.0)?;
            if node.attribute("tray-rotation").is_some() {
                let legacy_rotation = xml::number_attr(node, "tray-rotation", 0.0)?;
                component_rotation = origin.rotation_deg - legacy_rotation;
                origin.rotation_deg = legacy_rotation;
                if (1..capacity).contains(feed_count) {
                    *feed_count += 1;
                    legacy_order = true;
                }
                legacy_rotation_migration = Some(LegacyTrayRotation {
                    tray_rotation_deg: legacy_rotation,
                    component_rotation_deg: component_rotation,
                    legacy_order,
                });
            }
            column_major = legacy_order && columns >= rows;
        }
        let tray_rotation_deg = origin.rotation_deg;
        origin.rotation_deg += component_rotation;
        Ok(Self {
            origin,
            offsets_mm: [offsets.x_mm, offsets.y_mm],
            tray_rotation_deg,
            columns,
            rows,
            capacity,
            column_major,
            rotated,
            legacy_rotation_migration,
        })
    }

    /// Java `getPickLocation` treats feed count zero as the first pocket and
    /// clamps a count above the tray capacity to the last pocket.
    fn pick_pose_for_count(&self, feed_count: u64) -> Pose {
        let pocket = if feed_count == 0 {
            1
        } else {
            feed_count.min(self.capacity)
        };
        self.pose(pocket)
    }

    fn pose(&self, pocket: u64) -> Pose {
        let index = pocket - 1;
        let (col, row) = if self.column_major {
            (index / self.rows, index % self.rows)
        } else {
            (index % self.columns, index / self.columns)
        };
        let x = self.offsets_mm[0] * col as f64;
        let y = self.offsets_mm[1] * row as f64;
        let [dx, dy] = if self.rotated {
            rotate(x, -y, self.tray_rotation_deg)
        } else {
            [x, y]
        };
        Pose {
            x_mm: self.origin.x_mm + dx,
            y_mm: self.origin.y_mm + dy,
            ..self.origin
        }
    }
}

impl Strip {
    pub(crate) fn parse(node: Element<'_, '_>) -> Result<Self> {
        let class_name = node
            .attribute("class")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let reference = xml::location(node, "reference-hole-location")?;
        let last = xml::location(node, "last-hole-location")?;
        let has_reference_hole = xml::child(node, "reference-hole-location").is_some();
        let has_reference_hole_z = xml::child(node, "reference-hole-location")
            .and_then(|hole| hole.attribute("z"))
            .is_some();
        let parallax_diameter_mm = xml::length_mm(node, "parallax-diameter")?;
        let parallax_angle_deg = match xml::child(node, "parallax-angle") {
            Some(element) => element
                .text()
                .context("empty strip parallax-angle")?
                .trim()
                .parse::<f64>()
                .context("invalid strip parallax-angle")?,
            None => xml::number_attr(node, "parallax-angle", 0.0)?,
        };
        ensure!(
            parallax_diameter_mm.is_finite()
                && parallax_diameter_mm >= 0.0
                && parallax_angle_deg.is_finite(),
            "strip parallax diameter or angle is invalid"
        );
        let extrapolation_mm = xml::length_mm(node, "extrapolation-distance")?;
        let dx = last.x_mm - reference.x_mm;
        let dy = last.y_mm - reference.y_mm;
        let distance = dx.hypot(dy);
        let width = xml::length_mm_or(node, "tape-width", 8.0)?;
        let part_pitch = xml::length_mm_or(node, "part-pitch", 4.0)?;
        let reference_hole_to_part_linear_mm =
            xml::length_mm_or(node, "reference-hole-to-part-linear", 2.0)?;
        ensure!(
            width > 1.0 && part_pitch > 0.0 && reference_hole_to_part_linear_mm.is_finite(),
            "strip tape width, part pitch or reference-hole-to-part-linear is invalid"
        );
        ensure!(
            distance.is_finite() && distance > 0.0,
            "strip feeder requires two distinct sprocket hole positions"
        );
        let eia = node
            .attribute("standard-eia-481")
            .map(xml::boolean)
            .transpose()?;
        let alternate_eia = node
            .attribute("standard-eia481")
            .map(xml::boolean)
            .transpose()?;
        ensure!(
            eia.zip(alternate_eia)
                .is_none_or(|(saved, alternate)| saved == alternate),
            "strip feeder has conflicting standard-eia-481 and standard-eia481 values"
        );
        let eia = eia.or(alternate_eia);
        let mut rotation = xml::location(node, "location")?.rotation_deg;
        if eia.is_none() {
            rotation = (rotation + 90.0).rem_euclid(360.0) - 180.0;
        }
        let eia = eia.unwrap_or(true);
        let maximum = count(node, "max-feed-count", 0)?;
        #[cfg(feature = "controller")]
        let has_hole_coordinates = |name, axes: &[&str]| {
            xml::child(node, name)
                .is_some_and(|hole| axes.iter().all(|axis| hole.attribute(*axis).is_some()))
        };
        Ok(Self {
            reference,
            last,
            part_pitch,
            class_name,
            parallax_diameter_mm,
            parallax_angle_deg,
            extrapolation_mm,
            has_reference_hole,
            has_reference_hole_z,
            width,
            reference_hole_to_part_linear_mm,
            rotation,
            eia,
            capacity: (maximum > 0).then_some(maximum),
            vision_enabled: xml::bool_attr(node, "vision-enabled", true)?,
            #[cfg(feature = "controller")]
            has_saved_hole_coordinates: has_hole_coordinates(
                "reference-hole-location",
                &["x", "y", "z"],
            ) && has_hole_coordinates(
                "last-hole-location",
                &["x", "y"],
            ),
        })
    }

    #[cfg(feature = "controller")]
    pub(crate) fn with_holes(&self, reference: Pose, last: Pose) -> Result<Self> {
        let span = (last.x_mm - reference.x_mm).hypot(last.y_mm - reference.y_mm);
        ensure!(
            span.is_finite() && span > 0.0,
            "strip vision produced coincident or invalid sprocket references"
        );
        Ok(Self {
            reference,
            last,
            ..self.clone()
        })
    }

    pub(crate) fn pose(&self, pocket: u64) -> Pose {
        let dx = self.last.x_mm - self.reference.x_mm;
        let dy = self.last.y_mm - self.reference.y_mm;
        let span = dx.hypot(dy);
        let holes = (span / 4.0).round();
        let pitch = if holes > 0.0 {
            self.part_pitch / 4.0 * span / holes
        } else {
            4.0
        };
        let orientation = (self.reference.y_mm - self.last.y_mm)
            .atan2(self.reference.x_mm - self.last.x_mm)
            .to_degrees()
            - 90.0;
        // The reference hole viewed from the last hole defines the lateral direction.
        let offset = rotate(
            self.width / 2.0 - 0.5,
            self.reference_hole_to_part_linear_mm,
            orientation,
        );
        let distance = (pocket - 1) as f64 * pitch;
        Pose {
            x_mm: self.reference.x_mm + offset[0] + distance * (dx / span),
            y_mm: self.reference.y_mm + offset[1] + distance * (dy / span),
            z_mm: self.reference.z_mm,
            rotation_deg: orientation + if self.eia { 90.0 } else { 0.0 } + self.rotation,
        }
    }

    /// Port of Java `ReferenceStripFeeder.findOccupiedPocket` for strip auto
    /// setup. The callback reports whether a probe found a part at `pick`.
    #[allow(dead_code)]
    pub(crate) fn find_occupied_pocket(
        &self,
        holes: &[Pose],
        lateral_mm: f64,
        pitch_mm: f64,
        rotation_deg: f64,
        mut probe: impl FnMut(Pose) -> Result<bool>,
    ) -> Result<StripAutoSetupResult> {
        ensure!(holes.len() >= 2, "strip setup needs visible sprocket holes");
        ensure!(
            holes.iter().all(|hole| [hole.x_mm, hole.y_mm, hole.z_mm]
                .into_iter()
                .all(f64::is_finite)),
            "strip setup holes must be finite"
        );
        let last = holes[holes.len() - 1];
        for index in 1..holes.len() {
            let previous = holes[index - 1];
            let reference = holes[index];
            let forward = if index + 1 < holes.len() {
                holes[index + 1]
            } else {
                Pose {
                    x_mm: reference.x_mm + (reference.x_mm - previous.x_mm),
                    y_mm: reference.y_mm + (reference.y_mm - previous.y_mm),
                    z_mm: reference.z_mm,
                    rotation_deg: reference.rotation_deg,
                }
            };
            let offsets: &[f64] = if pitch_mm == 2.0 { &[2.0, 0.0] } else { &[2.0] };
            for &offset in offsets {
                let pick = strip_offset_from_hole(
                    reference,
                    forward,
                    reference,
                    lateral_mm,
                    offset,
                    rotation_deg,
                    self.eia,
                    self.rotation,
                )?;
                if probe(pick)? {
                    return Ok(StripAutoSetupResult {
                        reference,
                        last: if index + 1 < holes.len() {
                            last
                        } else {
                            forward
                        },
                        linear_offset_mm: offset,
                    });
                }
            }
        }
        bail!("No occupied pocket confirmed by vacuum within the visible sprocket row.")
    }

    #[allow(dead_code)]
    pub(crate) fn with_auto_setup(
        &self,
        result: &StripAutoSetupResult,
        tape_width_mm: f64,
        part_pitch_mm: f64,
    ) -> Result<Self> {
        ensure!(
            tape_width_mm > 1.0 && part_pitch_mm > 0.0,
            "invalid strip tape width or part pitch"
        );
        Ok(Self {
            reference: result.reference,
            last: result.last,
            part_pitch: part_pitch_mm,
            width: tape_width_mm,
            reference_hole_to_part_linear_mm: result.linear_offset_mm,
            has_reference_hole: true,
            has_reference_hole_z: true,
            ..self.clone()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripAutoSetupResult {
    pub reference: Pose,
    pub last: Pose,
    pub linear_offset_mm: f64,
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn strip_offset_from_hole(
    hole: Pose,
    forward: Pose,
    reference: Pose,
    lateral_mm: f64,
    linear_mm: f64,
    rotation_deg: f64,
    eia: bool,
    feeder_rotation_deg: f64,
) -> Result<Pose> {
    let angle = (reference.y_mm - forward.y_mm)
        .atan2(reference.x_mm - forward.x_mm)
        .to_degrees()
        - 90.0;
    let offset = rotate(lateral_mm, linear_mm, angle);
    let pose = Pose {
        x_mm: hole.x_mm + offset[0],
        y_mm: hole.y_mm + offset[1],
        z_mm: hole.z_mm,
        rotation_deg: angle + if eia { 90.0 } else { 0.0 } + feeder_rotation_deg + rotation_deg,
    };
    ensure!(
        [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
            .into_iter()
            .all(f64::is_finite),
        "strip setup produced a non-finite pocket pose"
    );
    Ok(pose)
}

/// Port of Java `ReferenceStripFeeder.orientSetupHoles`.
pub fn strip_orient_setup_holes(
    holes: &mut [Pose],
    center: Pose,
    saved_first: Pose,
    saved_last: Pose,
    lateral_mm: f64,
) -> Result<()> {
    ensure!(holes.len() >= 2, "strip setup needs visible sprocket holes");
    let first = holes[0];
    let last = holes[holes.len() - 1];
    let dx_raw = last.x_mm - first.x_mm;
    let dy_raw = last.y_mm - first.y_mm;
    let length = dx_raw.hypot(dy_raw);
    ensure!(
        length.is_finite() && length > 0.0,
        "strip setup holes are coincident"
    );
    let dx = dx_raw / length;
    let dy = dy_raw / length;
    let relative_x = center.x_mm - first.x_mm;
    let relative_y = center.y_mm - first.y_mm;
    let mut side = dx * relative_y - dy * relative_x;
    if side.abs() < lateral_mm / 2.0 {
        let saved_start_x = saved_first.x_mm - first.x_mm;
        let saved_start_y = saved_first.y_mm - first.y_mm;
        let saved_end_x = saved_last.x_mm - first.x_mm;
        let saved_end_y = saved_last.y_mm - first.y_mm;
        let saved_dx = saved_end_x - saved_start_x;
        let saved_dy = saved_end_y - saved_start_y;
        let along = dx * saved_dx + dy * saved_dy;
        let saved_start_along = dx * saved_start_x + dy * saved_start_y;
        let saved_end_along = dx * saved_end_x + dy * saved_end_y;
        if (dx * saved_start_y - dy * saved_start_x).abs() > 0.75
            || (dx * saved_end_y - dy * saved_end_x).abs() > 0.75
            || along.abs() < 3.5
            || saved_start_along.min(saved_end_along) > length + 4.0
            || saved_start_along.max(saved_end_along) < -4.0
        {
            bail!(
                "Found the sprocket row. Aim the camera over the pockets to confirm which side of the row is safe to probe."
            );
        }
        side = along;
    }
    if side < 0.0 {
        holes.reverse();
    }
    Ok(())
}

/// Deterministic offline actuator sequence for one `ReferenceDragFeeder` feed.
#[derive(Clone, Debug, Serialize)]
pub struct DragFeedPreview {
    pub feeder_id: String,
    pub actuator_id: String,
    pub skipped: bool,
    pub steps: Vec<DragFeedStep>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DragFeedStep {
    Move {
        target: String,
        actuator_id: String,
        driver_id: String,
        feed_mm_per_min: f64,
        axes: Vec<DragAxis>,
        commands: Vec<String>,
    },
    Actuate {
        role: String,
        actuator_id: String,
        driver_id: String,
        on: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
        commands: Vec<String>,
    },
    Dwell {
        milliseconds: u64,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct DragAxis {
    pub id: String,
    pub name: String,
    pub axis: String,
    pub letter: String,
    pub coordinate: f64,
    pub unit: String,
}

pub type LeverFeedPreview = DragFeedPreview;
pub type LeverFeedStep = DragFeedStep;
pub type LeverFeedAxis = DragAxis;

/// Deterministic offline preview for one `ReferenceAutoFeeder` feed cycle.
/// `feed_number` is one-based and drives the legacy `SkipNext` state.
#[derive(Clone, Debug, Serialize)]
pub struct AutoFeederPreview {
    pub feeder_id: String,
    pub location: Option<Pose>,
    pub feed_options: FeedOptions,
    pub skipped: bool,
    pub move_before_feed: bool,
    pub recycle_support: bool,
    pub feed: Option<FeederActuation>,
    pub post_pick: Option<FeederActuation>,
}

/// Saved pick data for one `ReferenceTubeFeeder`.
#[derive(Clone, Debug, Serialize)]
pub struct TubeFeederPreview {
    pub feeder_id: String,
    pub location: Option<Pose>,
    pub feed_options: FeedOptions,
}

/// Deterministic offline data for one `ReferencePushPullFeeder` feed call.
///
/// No vision offset is available offline. `vision_calibration_required` is
/// true when Java would call the camera pipeline before feeding.
#[derive(Clone, Debug, Serialize)]
pub struct PushPullFeederPreview {
    pub feeder_id: String,
    pub feed_number: u64,
    pub feed_options: FeedOptions,
    pub parts_per_feed_cycle: u64,
    pub feeds_per_cycle: u64,
    pub feed_count_before: u64,
    pub feed_count_after: u64,
    pub skipped: bool,
    pub physical_feed: bool,
    pub vision_calibration_required: bool,
    pub precision_sufficient: bool,
    pub pick_location_before: Pose,
    pub pick_location: Pose,
    pub hole1_location: Pose,
    pub hole2_location: Pose,
    pub feed_start_location: Pose,
    pub feed_end_location: Pose,
}

/// Saved pick data for one `SchultzFeeder` / `SlotSchultzFeeder`.
#[derive(Clone, Debug, Serialize)]
pub struct SchultzFeederPreview {
    pub feeder_id: String,
    pub pick_location: Option<Pose>,
    pub model: SchultzFeeder,
}

/// Deterministic offline data for one `BlindsFeeder` feed call.
#[derive(Clone, Debug, Serialize)]
pub struct BlindsFeederPreview {
    pub feeder_id: String,
    pub feed_number: u64,
    pub feed_count_before: u64,
    pub feed_count_after: u64,
    pub pocket_count: i32,
    pub first_pocket: i32,
    pub last_pocket: i32,
    pub geometry: BlindsGeometry,
    pub pick_location: Pose,
    pub pick_rotation_in_tape: f64,
    pub vision_calibration_required: bool,
    pub pipeline_stages: usize,
}

/// Offline pick preview for vision-based loose-part and heap feeders. Vision
/// execution is not run offline; only the saved initial pick location and
/// pipeline shape are reported.
#[derive(Clone, Debug, Serialize)]
pub struct VisionFeederPreview {
    pub feeder_id: String,
    pub class_name: String,
    pub pick_location: Option<Pose>,
    pub feed_options: FeedOptions,
    pub vision_required: bool,
    pub pipeline_stages: usize,
    pub training_pipeline_stages: Option<usize>,
}

/// Offline configuration preview for a `PhotonFeeder`. The runtime slot
/// location is not available without a connected machine.
#[derive(Clone, Debug, Serialize)]
pub struct PhotonFeederPreview {
    pub feeder_id: String,
    pub hardware_id: Option<String>,
    pub part_pitch: i32,
    pub location: Option<Pose>,
    pub offset: Option<Pose>,
    pub move_while_feeding: bool,
    pub feed_options: FeedOptions,
}

/// Preview one saved `ReferenceLoosePartFeeder`.
pub fn preview_loose_part_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<VisionFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder",
            "ReferenceLoosePartFeeder",
        )?;
        let loose = LoosePartFeeder::parse(feeder, feeder_id)?;
        Ok(VisionFeederPreview {
            feeder_id: feeder_id.to_owned(),
            class_name: "ReferenceLoosePartFeeder".to_owned(),
            pick_location: loose.pick_location(),
            feed_options: loose.feed_options,
            vision_required: true,
            pipeline_stages: loose.pipeline.stages.len(),
            training_pipeline_stages: None,
        })
    })
}

/// Preview one saved `AdvancedLoosePartFeeder`.
pub fn preview_advanced_loose_part_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<VisionFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder",
            "AdvancedLoosePartFeeder",
        )?;
        let loose = AdvancedLoosePartFeeder::parse(feeder, feeder_id)?;
        Ok(VisionFeederPreview {
            feeder_id: feeder_id.to_owned(),
            class_name: "AdvancedLoosePartFeeder".to_owned(),
            pick_location: loose.pick_location(),
            feed_options: loose.feed_options,
            vision_required: true,
            pipeline_stages: loose.pipeline.stages.len(),
            training_pipeline_stages: Some(loose.training_pipeline.stages.len()),
        })
    })
}

/// Preview one saved `ReferenceHeapFeeder`.
pub fn preview_heap_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<VisionFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.reference.feeder.ReferenceHeapFeeder",
            "ReferenceHeapFeeder",
        )?;
        let heap = HeapFeeder::parse(feeder, feeder_id)?;
        Ok(VisionFeederPreview {
            feeder_id: feeder_id.to_owned(),
            class_name: "ReferenceHeapFeeder".to_owned(),
            pick_location: heap.pick_location(),
            feed_options: heap.feed_options,
            vision_required: true,
            pipeline_stages: heap.feeder_pipeline.stages.len(),
            training_pipeline_stages: Some(heap.training_pipeline.stages.len()),
        })
    })
}

/// Preview one saved `PhotonFeeder` configuration.
pub fn preview_photon_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<PhotonFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.photon.PhotonFeeder",
            "PhotonFeeder",
        )?;
        let photon = PhotonFeeder::parse(feeder, feeder_id)?;
        Ok(PhotonFeederPreview {
            feeder_id: feeder_id.to_owned(),
            hardware_id: photon.hardware_id.clone(),
            part_pitch: photon.part_pitch,
            location: photon.location,
            offset: photon.offset,
            move_while_feeding: photon.move_while_feeding,
            feed_options: photon.feed_options,
        })
    })
}

/// Preview one saved `SchultzFeeder` or `SlotSchultzFeeder`. The slot pick
/// pose includes the assigned feeder's saved offset when the bank assignment
/// is available.
pub fn preview_schultz_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<SchultzFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let mut feeders = xml::elements(machine, "feeders")
            .filter(|node| node.attribute("id") == Some(feeder_id));
        let node = feeders
            .next()
            .with_context(|| format!("missing feeder entry with id {feeder_id:?}"))?;
        ensure!(
            feeders.next().is_none(),
            "duplicate feeder ID {feeder_id:?}"
        );
        let class = node.attribute("class");
        ensure!(
            matches!(
                class,
                Some(
                    "org.openpnp.machine.reference.feeder.SchultzFeeder"
                        | "org.openpnp.machine.reference.feeder.SlotSchultzFeeder"
                )
            ),
            "feeder {feeder_id:?} is not a SchultzFeeder or SlotSchultzFeeder"
        );
        let model = SchultzFeeder::parse(node, feeder_id)?;
        let pick_location =
            if class == Some("org.openpnp.machine.reference.feeder.SlotSchultzFeeder") {
                slot_assignment(machine, node)?
                    .map(|assignment| slot_pick_pose(node, assignment))
                    .transpose()?
            } else {
                model.location
            };
        Ok(SchultzFeederPreview {
            feeder_id: feeder_id.to_owned(),
            pick_location,
            model,
        })
    })
}

/// Preview one saved `BlindsFeeder` feed call. `feed_number` is one-based and
/// accounts for the saved `feed-count`. Vision fiducial calibration is not run
/// offline; `vision_calibration_required` reports when Java would calibrate.
pub fn preview_blinds_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
    feed_number: u64,
) -> Result<BlindsFeederPreview> {
    ensure!(feed_number >= 1, "feed number must be one-based");
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.reference.feeder.BlindsFeeder",
            "BlindsFeeder",
        )?;
        let blinds = BlindsFeeder::parse(feeder, feeder_id)?;
        let before = blinds
            .feed_count
            .checked_add(feed_number - 1)
            .context("Blinds feeder feed count overflow")?;
        ensure!(
            !blinds.is_empty_at_feed_count(before),
            "Blinds feeder {feeder_id} is empty at feed count {before}"
        );
        let after = before
            .checked_add(1)
            .context("Blinds feeder feed count overflow")?;
        let pick_location = blinds.pick_location_for_feed_count(after)?;
        let geometry = blinds.recalculate_geometry();
        Ok(BlindsFeederPreview {
            feeder_id: feeder_id.to_owned(),
            feed_number,
            feed_count_before: before,
            feed_count_after: after,
            pocket_count: geometry.pocket_count,
            first_pocket: blinds.first_pocket,
            last_pocket: blinds.effective_last_pocket(),
            geometry,
            pick_location,
            pick_rotation_in_tape: blinds.pick_rotation_in_tape(),
            vision_calibration_required: blinds.vision_enabled,
            pipeline_stages: blinds
                .pipeline
                .as_ref()
                .map_or(0, |pipeline| pipeline.stages.len()),
        })
    })
}

/// Preview one `ReferencePushPullFeeder` feed call. `feed_number` is one-based
/// and accounts for the saved `feed-count` and `SkipNext` state transition.
///
/// Actuator command generation is not part of this preview yet.
pub fn preview_push_pull_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
    feed_number: u64,
) -> Result<PushPullFeederPreview> {
    ensure!(feed_number >= 1, "feed number must be one-based");
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            PUSH_PULL_FEEDER,
            "ReferencePushPullFeeder",
        )?;
        let push_pull = PushPullFeeder::parse(feeder, feeder_id)?;
        let parts = push_pull.parts_per_feed_cycle()?;
        let feeds = push_pull.feeds_per_cycle()?;
        let saved = push_pull.feed_count;
        let (before, after, skipped, physical_feed) = match push_pull.feed_options {
            FeedOptions::Normal => {
                let before = saved
                    .checked_add(feed_number - 1)
                    .context("push-pull feed count overflow")?;
                let after = before
                    .checked_add(1)
                    .context("push-pull feed count overflow")?;
                (before, after, false, before % parts == 0)
            }
            FeedOptions::SkipNext if feed_number == 1 => (saved, saved, true, false),
            FeedOptions::SkipNext => {
                let before = saved
                    .checked_add(feed_number - 2)
                    .context("push-pull feed count overflow")?;
                let after = before
                    .checked_add(1)
                    .context("push-pull feed count overflow")?;
                (before, after, false, before % parts == 0)
            }
            FeedOptions::Disable => (saved, saved, true, false),
        };
        let pick_location_before = push_pull.pick_location_for_feed_count(before, None)?;
        let pick_location = push_pull.pick_location_for_feed_count(after, None)?;
        Ok(PushPullFeederPreview {
            feeder_id: feeder_id.to_owned(),
            feed_number,
            feed_options: push_pull.feed_options,
            parts_per_feed_cycle: parts,
            feeds_per_cycle: feeds,
            feed_count_before: before,
            feed_count_after: after,
            skipped,
            physical_feed,
            vision_calibration_required: push_pull.is_vision_enabled(),
            precision_sufficient: push_pull.is_precision_sufficient(),
            pick_location_before,
            pick_location,
            hole1_location: push_pull.hole1_location,
            hole2_location: push_pull.hole2_location,
            feed_start_location: push_pull.feed_start_location,
            feed_end_location: push_pull.feed_end_location,
        })
    })
}

/// Generate the live actuator step sequence for one physical
/// `ReferencePushPullFeeder` tape feed cycle. The caller passes the feed count
/// before the call and whether this call skips physical motion (`SkipNext`,
/// `Disable`, or a multi-part feed that does not advance the tape).
#[cfg(feature = "controller")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn preview_push_pull_feed_for_node(
    feeder_id: &str,
    node: Element<'_, '_>,
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
    feed_mm_per_min: f64,
    physical_feed: bool,
    skipped: bool,
) -> Result<DragFeedPreview> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "feed rate must be finite and positive"
    );
    let push_pull = PushPullFeeder::parse(node, feeder_id)?;
    let actuator_name = push_pull
        .actuator_name
        .as_deref()
        .context(format!("No feed actuator assigned to feeder {feeder_id}"))?;
    let actuator = resolve_actuator(
        "push-pull",
        feeder_id,
        machine,
        head,
        gcode,
        actuator_name,
        "actuator",
    )?;
    if skipped || !physical_feed {
        return Ok(DragFeedPreview {
            feeder_id: feeder_id.to_owned(),
            actuator_id: actuator.id.clone(),
            skipped,
            steps: Vec::new(),
        });
    }
    let actuator2 = push_pull
        .peel_off_actuator_name
        .as_deref()
        .map(|name| {
            resolve_actuator(
                "push-pull",
                feeder_id,
                machine,
                head,
                gcode,
                name,
                "take-up actuator",
            )
        })
        .transpose()?;
    ensure!(
        push_pull.feed_multiplier > 0,
        "push-pull feeder {feeder_id} feed-multiplier must be positive"
    );
    let n = push_pull.feeds_per_cycle()?;
    let machine_speed = machine_speed(machine)?;
    let normal_rate = feed_mm_per_min * machine_speed;
    let template = load_move_template(machine, &actuator.id, &actuator.driver_id)?;
    let start = push_pull.feed_start_location;
    let mid1 = push_pull.feed_mid1_location;
    let mid2 = push_pull.feed_mid2_location;
    let mid3 = push_pull.feed_mid3_location;
    let end = push_pull.feed_end_location;
    let mut steps = vec![
        render_actuator_move(
            &template,
            &actuator,
            "feed-start-xy",
            start,
            &[0, 1],
            normal_rate,
        )?,
        render_actuator_move(
            &template,
            &actuator,
            "feed-start",
            start,
            &[0, 1, 2, 3],
            normal_rate,
        )?,
    ];
    for i in 0..n {
        let is_first = i == 0;
        let is_last = i + 1 == n;
        steps.push(actuate_step(
            &actuator,
            "actuator",
            true,
            actuator.on_commands.clone(),
            actuator.on_value,
        ));
        if push_pull.included_push1 && (is_first || push_pull.included_multi1) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-1",
                mid1,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_push1,
            )?);
            push_dwell_step(&mut steps, push_pull.delay1);
        }
        if push_pull.included_push2 && (is_first || push_pull.included_multi2) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-2",
                mid2,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_push2,
            )?);
            push_dwell_step(&mut steps, push_pull.delay2);
        }
        if push_pull.included_push3 && (is_first || push_pull.included_multi3) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-3",
                mid3,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_push3,
            )?);
            push_dwell_step(&mut steps, push_pull.delay3);
        }
        if push_pull.included_push_end && (is_first || push_pull.included_multi_end) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-end",
                end,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_push_end,
            )?);
            push_dwell_step(&mut steps, push_pull.delay4);
        }
        if let Some(actuator2) = &actuator2 {
            steps.push(actuate_step(
                actuator2,
                "take-up",
                true,
                actuator2.on_commands.clone(),
                actuator2.on_value,
            ));
        }
        if push_pull.included_pull3 && (is_last || push_pull.included_multi3) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-3-pull",
                mid3,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_pull3,
            )?);
        }
        if push_pull.included_pull2 && (is_last || push_pull.included_multi2) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-2-pull",
                mid2,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_pull2,
            )?);
        }
        if push_pull.included_pull1 && (is_last || push_pull.included_multi1) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-mid-1-pull",
                mid1,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_pull1,
            )?);
        }
        if push_pull.included_pull0 && (is_last || push_pull.included_multi0) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-start-pull",
                start,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_pull0,
            )?);
        }
        if let Some(actuator2) = &actuator2 {
            steps.push(actuate_step(
                actuator2,
                "take-up",
                false,
                actuator2.off_commands.clone(),
                actuator2.off_value,
            ));
        }
        steps.push(actuate_step(
            &actuator,
            "actuator",
            false,
            actuator.off_commands.clone(),
            actuator.off_value,
        ));
        if push_pull.included_multi0 && !(is_last || push_pull.included_pull0) {
            steps.push(render_actuator_move(
                &template,
                &actuator,
                "feed-start-multi",
                start,
                &[0, 1, 2, 3],
                normal_rate * push_pull.feed_speed_pull0,
            )?);
        }
    }
    Ok(DragFeedPreview {
        feeder_id: feeder_id.to_owned(),
        actuator_id: actuator.id,
        skipped: false,
        steps,
    })
}

#[cfg(feature = "controller")]
fn push_dwell_step(steps: &mut Vec<DragFeedStep>, milliseconds: i32) {
    if milliseconds > 0 {
        steps.push(DragFeedStep::Dwell {
            milliseconds: milliseconds.min(5000) as u64,
        });
    }
}

/// Preview one saved `ReferenceAutoFeeder` feed without opening a controller.
///
/// Feed and post-pick actuations resolve the same head-then-machine actuator
/// lookup as the Java feeder. `feed-options`, `move-before-feed` and
/// `recycle-support` are returned as saved state; the nozzle approach belongs
/// to the caller's route preview.
pub fn preview_auto_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
    feed_number: u64,
) -> Result<AutoFeederPreview> {
    ensure!(feed_number >= 1, "feed number must be one-based");
    let path = machine_xml.as_ref();
    let gcode = GcodeConfiguration::load(path)?;
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        let feeder = unique_feeder_node(machine, feeder_id, AUTO_FEEDER, "ReferenceAutoFeeder")?;
        let auto = AutoFeeder::parse(feeder, feeder_id)?;
        let skipped = auto.feed_is_skipped(feed_number);
        let feed = if skipped {
            None
        } else {
            let name = auto
                .actuator_name
                .as_deref()
                .context("requires actuator-name")?;
            Some(resolve_auto_actuator(
                feeder_id,
                machine,
                head,
                &gcode,
                name,
                auto.actuator_value,
                auto.legacy_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "actuator-type")),
            )?)
        };
        let post_pick = if let Some(name) = auto.post_pick_actuator_name.as_deref() {
            Some(resolve_auto_actuator(
                feeder_id,
                machine,
                head,
                &gcode,
                name,
                auto.post_pick_actuator_value,
                auto.legacy_post_pick_actuator_type
                    .as_deref()
                    .map(|legacy| (legacy, "post-pick-actuator-type")),
            )?)
        } else {
            ensure!(
                auto.post_pick_actuator_value == 0.0,
                "missing post-pick-actuator-name"
            );
            None
        };
        Ok(AutoFeederPreview {
            feeder_id: feeder_id.to_owned(),
            location: auto.location,
            feed_options: auto.feed_options,
            skipped,
            move_before_feed: auto.move_before_feed,
            recycle_support: auto.recycle_support,
            feed,
            post_pick,
        })
    })
}

/// Load one saved `ReferenceTubeFeeder` for an offline pick preview.
pub fn preview_tube_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
) -> Result<TubeFeederPreview> {
    let path = machine_xml.as_ref();
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeder = unique_feeder_node(
            machine,
            feeder_id,
            "org.openpnp.machine.reference.feeder.ReferenceTubeFeeder",
            "ReferenceTubeFeeder",
        )?;
        let tube = TubeFeeder::parse(feeder, feeder_id)?;
        Ok(TubeFeederPreview {
            feeder_id: feeder_id.to_owned(),
            location: tube.location,
            feed_options: tube.feed_options,
        })
    })
}

fn unique_feeder_node<'a, 'input>(
    machine: Element<'a, 'input>,
    feeder_id: &str,
    class: &str,
    class_name: &str,
) -> Result<Element<'a, 'input>> {
    let mut feeders =
        xml::elements(machine, "feeders").filter(|node| node.attribute("id") == Some(feeder_id));
    let node = feeders
        .next()
        .with_context(|| format!("missing feeder entry with id {feeder_id:?}"))?;
    ensure!(
        feeders.next().is_none(),
        "duplicate feeder ID {feeder_id:?}"
    );
    ensure!(
        node.attribute("class") == Some(class),
        "feeder {feeder_id:?} is not a {class_name}"
    );
    Ok(node)
}

fn check_actuator_conflicts(head: Element<'_, '_>, name: &str) -> Result<()> {
    let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
    ensure!(
        head_model.pump_actuator_name.as_deref() != Some(name)
            || head_model.vacuum_pump_control == VacuumPumpControl::None,
        "actuator {name} assigned to both feeder and pump"
    );
    for nozzle_node in xml::elements(head, "nozzles") {
        let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, Some(head_model.id.clone()))?;
        ensure!(
            nozzle.vacuum_actuator_name.as_deref() != Some(name),
            "actuator {name} assigned to both feeder and vacuum valve"
        );
        ensure!(
            nozzle.blow_off_actuator_name.as_deref() != Some(name)
                && nozzle.vacuum_sense_actuator_name.as_deref() != Some(name),
            "actuator {name} assigned to both feeder and nozzle"
        );
    }
    Ok(())
}

fn model_length_mm(length: Length) -> Result<f64> {
    match length.units() {
        Some(_) => Ok(length.convert_to_units(LengthUnit::Millimeters)?.value()),
        None => Ok(length.value()),
    }
}

fn resolve_auto_actuator(
    feeder_id: &str,
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
    name: &str,
    value: f64,
    legacy: Option<(&str, &str)>,
) -> Result<FeederActuation> {
    let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
    let head_actuators = xml::elements(head, "actuators")
        .map(|node| ReferenceActuator::parse_with_head(node, Some(head_model.id.clone())))
        .collect::<Result<Vec<_>>>()?;
    let owner = if head_actuators
        .iter()
        .any(|actuator| actuator.name.as_deref() == Some(name))
    {
        check_actuator_conflicts(head, name)?;
        head
    } else {
        machine
    };
    let actuator_node = unique_by_name(owner, "actuators", name)?;
    let actuator = ReferenceActuator::parse_with_head(actuator_node, None)?;
    ensure!(
        actuator.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator"),
        "auto feeder {feeder_id} actuator {name:?} must be a ReferenceActuator"
    );
    ensure!(
        !actuator.interlock_actuator,
        "auto feeder {feeder_id} actuator {name:?} uses unsupported interlock"
    );
    let id = actuator.id.clone();
    let actuator_name = actuator
        .name
        .as_deref()
        .context("<actuator> requires name")?;
    let occurrences = ReferenceMachine::saved_actuators(machine)?
        .iter()
        .filter(|candidate| candidate.id == id)
        .count();
    ensure!(
        occurrences == 1,
        "auto feeder {feeder_id} has ambiguous actuator ID {id:?} across machine and heads"
    );
    let value_type = actuator.value_type.as_str();
    if let Some((legacy_type, legacy_key)) = legacy {
        ensure!(
            legacy_type == value_type,
            "unsupported legacy {legacy_key} would change the saved value type of actuator {name}"
        );
    }
    let driver_id = actuator
        .driver_id
        .as_deref()
        .context("<actuator> requires driver-id")?;
    let index = actuator.index;
    match value_type {
        "Boolean" => {
            let [off, on] = gcode.boolean_commands(driver_id, &id, actuator_name, index)?;
            let (on, commands) = if value != 0.0 {
                (true, on)
            } else {
                (false, off)
            };
            Ok(FeederActuation::Boolean(BooleanActuation {
                driver_id: driver_id.to_owned(),
                actuator_id: id,
                on,
                commands,
                dwell_ms: 0,
            }))
        }
        "Double" => Ok(FeederActuation::Numeric(NumericActuation {
            driver_id: driver_id.to_owned(),
            actuator_id: id.clone(),
            value,
            commands: gcode.numeric_actuator_commands(
                driver_id,
                &id,
                actuator_name,
                index,
                value,
            )?,
        })),
        _ => bail!("unsupported feeder actuator value type {value_type}"),
    }
}

fn unique_by_name<'a, 'input>(
    parent: Element<'a, 'input>,
    group: &str,
    name: &str,
) -> Result<Element<'a, 'input>> {
    let mut matches =
        xml::elements(parent, group).filter(|node| node.attribute("name") == Some(name));
    let node = matches
        .next()
        .with_context(|| format!("missing {group} entry with name {name:?}"))?;
    ensure!(
        matches.next().is_none(),
        "ambiguous {group} entry with name {name:?}"
    );
    Ok(node)
}

#[derive(Clone, Debug)]
struct ActuatorAxis {
    id: String,
    name: String,
    axis: &'static str,
    letter: String,
    low: Option<f64>,
    high: Option<f64>,
}

#[derive(Clone, Debug)]
struct ResolvedActuator {
    id: String,
    name: String,
    driver_id: String,
    head_offsets: Pose,
    axes: [Option<ActuatorAxis>; 4],
    off_commands: Vec<String>,
    on_commands: Vec<String>,
    off_value: Option<f64>,
    on_value: Option<f64>,
}

struct MoveTemplate {
    driver_id: String,
    unit_mm: f64,
    using_letter_variables: bool,
    max_feed_rate: f64,
    remove_comments: bool,
    lines: Vec<String>,
}

/// Preview one saved `ReferenceDragFeeder` feed without opening a controller.
/// `feed_number` is one-based and drives the legacy 2 mm two-part pitch cycle.
pub fn preview_drag_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
    feed_mm_per_min: f64,
    feed_number: u64,
) -> Result<DragFeedPreview> {
    let path = machine_xml.as_ref();
    ensure!(feed_number >= 1, "feed number must be one-based");
    let gcode = GcodeConfiguration::load(path)?;
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let mut feeders = xml::elements(machine, "feeders")
            .filter(|node| node.attribute("id") == Some(feeder_id));
        let node = feeders
            .next()
            .with_context(|| format!("missing feeder entry with id {feeder_id:?}"))?;
        ensure!(
            feeders.next().is_none(),
            "duplicate feeder ID {feeder_id:?}"
        );
        ensure!(
            node.attribute("class") == Some(DRAG_FEEDER),
            "feeder {feeder_id:?} is not a ReferenceDragFeeder"
        );
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        preview_drag_feed_for_node(
            feeder_id,
            node,
            machine,
            head,
            &gcode,
            feed_mm_per_min,
            feed_number,
        )
    })
}

pub(crate) fn preview_drag_feed_for_node(
    feeder_id: &str,
    node: Element<'_, '_>,
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
    feed_mm_per_min: f64,
    feed_number: u64,
) -> Result<DragFeedPreview> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "feed rate must be finite and positive"
    );
    ensure!(feed_number >= 1, "feed number must be one-based");
    let drag = Drag::parse(node, feeder_id)?;
    if drag.vision_enabled {
        ensure!(
            drag.vision_template_image_name.is_some(),
            "drag feeder {feeder_id} requires a template-image-name when vision is enabled"
        );
        ensure!(
            drag.vision_area_of_interest.is_some(),
            "drag feeder {feeder_id} requires a non-empty area-of-interest when vision is enabled"
        );
    }
    let actuator = resolve_actuator(
        "drag",
        feeder_id,
        machine,
        head,
        gcode,
        &drag.actuator_name,
        "actuator",
    )?;
    let peel_off = drag
        .peel_off_actuator_name
        .as_deref()
        .map(|name| {
            resolve_actuator(
                "drag",
                feeder_id,
                machine,
                head,
                gcode,
                name,
                "peel-off actuator",
            )
        })
        .transpose()?;
    let skipped = drag.part_pitch_mm == 2.0 && feed_number % 2 == 0;
    if skipped {
        return Ok(DragFeedPreview {
            feeder_id: feeder_id.to_owned(),
            actuator_id: actuator.id.clone(),
            skipped: true,
            steps: Vec::new(),
        });
    }
    let machine_speed = machine_speed(machine)?;
    let normal_rate = feed_mm_per_min * machine_speed;
    let drag_rate = normal_rate * drag.feed_speed;
    let template = load_move_template(machine, &actuator.id, &actuator.driver_id)?;
    let mut steps = vec![
        render_actuator_move(
            &template,
            &actuator,
            "feed-start-xy",
            drag.feed_start,
            &[0, 1],
            normal_rate,
        )?,
        actuate_step(
            &actuator,
            "actuator",
            true,
            actuator.on_commands.clone(),
            actuator.on_value,
        ),
        render_actuator_move(
            &template,
            &actuator,
            "feed-start",
            drag.feed_start,
            &[0, 1, 2, 3],
            normal_rate,
        )?,
        render_actuator_move(
            &template,
            &actuator,
            "feed-end",
            drag.feed_end,
            &[0, 1, 2, 3],
            drag_rate,
        )?,
    ];
    if let Some(peel_off) = &peel_off {
        steps.push(actuate_step(
            peel_off,
            "peel-off",
            true,
            peel_off.on_commands.clone(),
            peel_off.on_value,
        ));
        steps.push(actuate_step(
            peel_off,
            "peel-off",
            false,
            peel_off.off_commands.clone(),
            peel_off.off_value,
        ));
    }
    if drag.backoff_distance_mm != 0.0 {
        let dx = drag.feed_start.x_mm - drag.feed_end.x_mm;
        let dy = drag.feed_start.y_mm - drag.feed_end.y_mm;
        let length = dx.hypot(dy);
        ensure!(
            length.is_finite() && length > 0.0,
            "drag feeder {feeder_id} backoff requires distinct feed start and end X/Y"
        );
        let factor = drag.backoff_distance_mm / length;
        let backoff = Pose {
            x_mm: drag.feed_end.x_mm + dx * factor,
            y_mm: drag.feed_end.y_mm + dy * factor,
            ..drag.feed_end
        };
        steps.push(render_actuator_move(
            &template,
            &actuator,
            "backoff",
            backoff,
            &[0, 1, 2, 3],
            drag_rate,
        )?);
    }
    steps.push(actuate_step(
        &actuator,
        "actuator",
        false,
        actuator.off_commands.clone(),
        actuator.off_value,
    ));
    Ok(DragFeedPreview {
        feeder_id: feeder_id.to_owned(),
        actuator_id: actuator.id,
        skipped: false,
        steps,
    })
}

/// Preview one saved `ReferenceLeverFeeder` feed without opening a controller.
/// `feed_number` is one-based and drives the legacy 2 mm two-part pitch cycle.
pub fn preview_lever_feeder(
    machine_xml: impl AsRef<Path>,
    feeder_id: &str,
    feed_mm_per_min: f64,
    feed_number: u64,
) -> Result<LeverFeedPreview> {
    let path = machine_xml.as_ref();
    ensure!(feed_number >= 1, "feed number must be one-based");
    let gcode = GcodeConfiguration::load(path)?;
    xml::read(path, "openpnp-machine", |root| {
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let mut feeders = xml::elements(machine, "feeders")
            .filter(|node| node.attribute("id") == Some(feeder_id));
        let node = feeders
            .next()
            .with_context(|| format!("missing feeder entry with id {feeder_id:?}"))?;
        ensure!(
            feeders.next().is_none(),
            "duplicate feeder ID {feeder_id:?}"
        );
        ensure!(
            node.attribute("class") == Some(LEVER_FEEDER),
            "feeder {feeder_id:?} is not a ReferenceLeverFeeder"
        );
        let head = xml::elements(machine, "heads")
            .next()
            .context("missing default head")?;
        preview_lever_feed_for_node(
            feeder_id,
            node,
            machine,
            head,
            &gcode,
            feed_mm_per_min,
            feed_number,
        )
    })
}

pub(crate) fn preview_lever_feed_for_node(
    feeder_id: &str,
    node: Element<'_, '_>,
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
    feed_mm_per_min: f64,
    feed_number: u64,
) -> Result<LeverFeedPreview> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "feed rate must be finite and positive"
    );
    ensure!(feed_number >= 1, "feed number must be one-based");
    let lever = Lever::parse(node, feeder_id)?;
    if lever.vision_enabled {
        ensure!(
            lever.vision_template_image_name.is_some(),
            "lever feeder {feeder_id} requires a template-image-name when vision is enabled"
        );
        ensure!(
            lever.vision_area_of_interest.is_some(),
            "lever feeder {feeder_id} requires a non-empty area-of-interest when vision is enabled"
        );
    }
    let actuator = resolve_actuator(
        "lever",
        feeder_id,
        machine,
        head,
        gcode,
        &lever.actuator_name,
        "actuator",
    )?;
    let peel_off = match lever.peel_off_actuator_name.as_deref() {
        None => None,
        Some(name) => match resolve_actuator(
            "lever",
            feeder_id,
            machine,
            head,
            gcode,
            name,
            "peel-off actuator",
        ) {
            Ok(actuator) => Some(actuator),
            // Java's ReferenceLeverFeeder ignores a missing peel-off actuator.
            Err(error) if error.to_string().contains("missing head peel-off actuator") => None,
            Err(error) => return Err(error),
        },
    };
    let skipped = lever.part_pitch_mm == 2.0 && feed_number % 2 == 0;
    if skipped {
        return Ok(DragFeedPreview {
            feeder_id: feeder_id.to_owned(),
            actuator_id: actuator.id.clone(),
            skipped: true,
            steps: Vec::new(),
        });
    }
    let machine_speed = machine_speed(machine)?;
    let normal_rate = feed_mm_per_min * machine_speed;
    let lever_rate = normal_rate * lever.feed_speed;
    let template = load_move_template(machine, &actuator.id, &actuator.driver_id)?;
    let mut steps = Vec::new();
    // Java repeats one push/return cycle for every started 4 mm of part pitch.
    let mut remaining = lever.part_pitch_mm;
    let mut cycles = 0u32;
    while remaining > 0.0 {
        cycles += 1;
        ensure!(
            cycles <= 10_000,
            "lever feeder {feeder_id} part-pitch requires too many feed cycles"
        );
        steps.push(render_actuator_move(
            &template,
            &actuator,
            "feed-start-xy",
            lever.feed_start,
            &[0, 1],
            normal_rate,
        )?);
        steps.push(actuate_step(
            &actuator,
            "actuator",
            true,
            actuator.on_commands.clone(),
            actuator.on_value,
        ));
        steps.push(render_actuator_move(
            &template,
            &actuator,
            "feed-end",
            lever.feed_end,
            &[0, 1, 2, 3],
            lever_rate,
        )?);
        if let Some(peel_off) = &peel_off {
            steps.push(actuate_step(
                peel_off,
                "peel-off",
                true,
                peel_off.on_commands.clone(),
                peel_off.on_value,
            ));
        }
        steps.push(render_actuator_move(
            &template,
            &actuator,
            "feed-start-return",
            lever.feed_start,
            &[0, 1],
            normal_rate,
        )?);
        if let Some(peel_off) = &peel_off {
            steps.push(actuate_step(
                peel_off,
                "peel-off",
                false,
                peel_off.off_commands.clone(),
                peel_off.off_value,
            ));
        }
        steps.push(actuate_step(
            &actuator,
            "actuator",
            false,
            actuator.off_commands.clone(),
            actuator.off_value,
        ));
        remaining -= 4.0;
    }
    Ok(DragFeedPreview {
        feeder_id: feeder_id.to_owned(),
        actuator_id: actuator.id,
        skipped: false,
        steps,
    })
}

fn machine_speed(machine: Element<'_, '_>) -> Result<f64> {
    Ok(ReferenceMachine::parse(machine)?.speed)
}

fn resolve_actuator(
    feeder_kind: &str,
    feeder_id: &str,
    machine: Element<'_, '_>,
    head: Element<'_, '_>,
    gcode: &GcodeConfiguration,
    name: &str,
    role: &str,
) -> Result<ResolvedActuator> {
    let needs_axes = role == "actuator";
    let actuator_node = {
        let mut actuators = xml::elements(head, "actuators")
            .filter(|actuator| actuator.attribute("name") == Some(name));
        let actuator = actuators.next().with_context(|| {
            format!("{feeder_kind} feeder {feeder_id} missing head {role} {name:?}")
        })?;
        ensure!(
            actuators.next().is_none(),
            "{feeder_kind} feeder {feeder_id} has ambiguous head {role} {name:?}"
        );
        actuator
    };
    let actuator = ReferenceActuator::parse_with_head(actuator_node, None)?;
    check_actuator_conflicts(head, name)?;
    ensure!(
        actuator.class_name.as_deref() == Some("org.openpnp.machine.reference.ReferenceActuator"),
        "{feeder_kind} feeder {feeder_id} {role} {name:?} must be a ReferenceActuator"
    );
    ensure!(
        !actuator.interlock_actuator,
        "{feeder_kind} feeder {feeder_id} {role} {name:?} uses unsupported interlock"
    );
    let id = actuator.id.clone();
    let actuator_name = actuator.name.clone().context("<actuator> requires name")?;
    let occurrences = ReferenceMachine::saved_actuators(machine)?
        .iter()
        .filter(|candidate| candidate.id == id)
        .count();
    ensure!(
        occurrences == 1,
        "{feeder_kind} feeder {feeder_id} has ambiguous actuator ID {id:?} across machine and heads"
    );
    let driver_id = actuator
        .driver_id
        .clone()
        .context("<actuator> requires driver-id")?;
    let driver_node = find_driver(machine, &driver_id)?;
    let driver_model = ReferenceDriver::parse_with_duplicate_commands(driver_node, None)?;
    let driver_class = driver_model
        .class_name
        .as_deref()
        .and_then(|class| class.rsplit('.').next());
    ensure!(
        matches!(driver_class, Some("GcodeDriver" | "GcodeAsyncDriver")),
        "{feeder_kind} feeder {feeder_id} {role} {name:?} needs a G-code driver, got {driver_id:?}"
    );
    let index = actuator.index;
    let head_offsets = actuator.head_offsets.to_pose().with_context(|| {
        format!("{feeder_kind} feeder {feeder_id} {role} {name:?} has invalid head offsets")
    })?;
    ensure!(
        [
            head_offsets.x_mm,
            head_offsets.y_mm,
            head_offsets.z_mm,
            head_offsets.rotation_deg
        ]
        .into_iter()
        .all(f64::is_finite),
        "{feeder_kind} feeder {feeder_id} {role} {name:?} has non-finite head offsets"
    );
    let value_type = actuator.value_type.as_str();
    let (off_commands, on_commands, off_value, on_value) = match value_type {
        "Boolean" => {
            let [off, on] = gcode.boolean_commands(&driver_id, &id, &actuator_name, index)?;
            (off, on, None, None)
        }
        "Double" => {
            let off_value = actuator.default_off_double;
            let on_value = actuator.default_on_double;
            ensure!(
                off_value != on_value,
                "{feeder_kind} feeder {feeder_id} {role} {name:?} needs distinct default on/off values"
            );
            let off = gcode.numeric_actuator_commands(
                &driver_id,
                &id,
                &actuator_name,
                index,
                off_value,
            )?;
            let on = gcode.numeric_actuator_commands(
                &driver_id,
                &id,
                &actuator_name,
                index,
                on_value,
            )?;
            (off, on, Some(off_value), Some(on_value))
        }
        value_type => bail!(
            "{feeder_kind} feeder {feeder_id} {role} {name:?} uses unsupported value type {value_type:?}"
        ),
    };
    let machine_axes = ReferenceMachine::saved_axes(machine)?;
    let mut axes: [Option<ActuatorAxis>; 4] = [None, None, None, None];
    for (index, channel) in ["X", "Y", "Z", "Rotation"].into_iter().enumerate() {
        let axis_id = match channel {
            "X" => actuator.axis_x_id.as_deref(),
            "Y" => actuator.axis_y_id.as_deref(),
            "Z" => actuator.axis_z_id.as_deref(),
            _ => actuator.axis_rotation_id.as_deref(),
        }
        .filter(|value| !value.trim().is_empty());
        let Some(axis_id) = axis_id else {
            continue;
        };
        let mut matching = machine_axes.iter().filter(|axis| axis.id == axis_id);
        let axis = matching.next().with_context(|| {
            format!("{feeder_kind} feeder {feeder_id} unknown {channel} axis {axis_id:?}")
        })?;
        ensure!(
            matching.next().is_none(),
            "duplicate machine axis {axis_id:?}"
        );
        ensure!(
            axis.kind == AxisKind::Controller
                && axis.class_name.as_deref()
                    == Some("org.openpnp.machine.reference.axis.ReferenceControllerAxis"),
            "{feeder_kind} feeder {feeder_id} requires a direct ReferenceControllerAxis for {role} {name:?} {channel}, got {axis_id:?}"
        );
        let expected_type = match channel {
            "X" => AxisType::X,
            "Y" => AxisType::Y,
            "Z" => AxisType::Z,
            _ => AxisType::Rotation,
        };
        ensure!(
            axis.axis_type == Some(expected_type),
            "{feeder_kind} feeder {feeder_id} actuator {name:?} {channel} axis has wrong type"
        );
        ensure!(
            axis.driver_id.as_deref() == Some(driver_id.as_str()),
            "{feeder_kind} feeder {feeder_id} actuator {name:?} {channel} axis belongs to another driver"
        );
        let letter = axis.letter.clone().context("<axis> requires letter")?;
        let (low, high) = if channel == "Rotation" {
            (None, None)
        } else {
            let bound = |enabled: bool,
                         flag: &str,
                         child: &str,
                         present: bool,
                         value: Length|
             -> Result<Option<f64>> {
                if enabled {
                    ensure!(present, "axis {axis_id} enables {flag} without {child}");
                    Ok(Some(model_length_mm(value)?))
                } else {
                    Ok(None)
                }
            };
            (
                bound(
                    axis.soft_limit_low_enabled,
                    "soft-limit-low-enabled",
                    "soft-limit-low",
                    axis.soft_limit_low_syntax.present,
                    axis.soft_limit_low,
                )?,
                bound(
                    axis.soft_limit_high_enabled,
                    "soft-limit-high-enabled",
                    "soft-limit-high",
                    axis.soft_limit_high_syntax.present,
                    axis.soft_limit_high,
                )?,
            )
        };
        ensure!(
            !low.zip(high).is_some_and(|(lo, hi)| lo > hi),
            "{feeder_kind} feeder {feeder_id} actuator {name:?} {channel} axis has reversed limits"
        );
        axes[index] = Some(ActuatorAxis {
            id: axis_id.to_owned(),
            name: axis.name.clone().unwrap_or_else(|| axis_id.to_owned()),
            axis: channel,
            letter,
            low,
            high,
        });
    }
    if needs_axes {
        ensure!(
            axes[0].is_some() && axes[1].is_some(),
            "{feeder_kind} feeder {feeder_id} actuator {name:?} needs direct X and Y controller axes"
        );
    }
    let mut letters = std::collections::HashSet::new();
    for axis in axes.iter().flatten() {
        ensure!(
            letters.insert(axis.letter.as_str()),
            "{feeder_kind} feeder {feeder_id} actuator {name:?} maps multiple channels to letter {}",
            axis.letter
        );
    }
    Ok(ResolvedActuator {
        id,
        name: actuator_name,
        driver_id,
        head_offsets,
        axes,
        off_commands,
        on_commands,
        off_value,
        on_value,
    })
}

fn find_driver<'a, 'input>(
    machine: Element<'a, 'input>,
    driver_id: &str,
) -> Result<Element<'a, 'input>> {
    let mut drivers = xml::elements(machine, "drivers")
        .filter(|driver| driver.attribute("id") == Some(driver_id));
    let driver = drivers
        .next()
        .with_context(|| format!("missing driver {driver_id:?}"))?;
    ensure!(drivers.next().is_none(), "duplicate driver {driver_id:?}");
    Ok(driver)
}

fn load_move_template(
    machine: Element<'_, '_>,
    actuator_id: &str,
    driver_id: &str,
) -> Result<MoveTemplate> {
    let driver_node = find_driver(machine, driver_id)?;
    let driver = ReferenceDriver::parse_with_duplicate_commands(driver_node, None)?;
    ensure!(
        !driver.supporting_pre_move,
        "feeder actuator moves with supporting-pre-move are unsupported in offline preview"
    );
    let mut exact = Vec::new();
    let mut defaults = Vec::new();
    for command in &driver.commands {
        if command.command_type != DriverCommandType::MoveToCommand {
            continue;
        }
        match command.head_mountable_id.as_deref() {
            Some(id) if id == actuator_id => exact.push(command),
            Some("*") | None => defaults.push(command),
            _ => {}
        }
    }
    let command = if let Some(command) = exact.first() {
        ensure!(
            exact.len() == 1,
            "ambiguous MOVE_TO_COMMAND for actuator {actuator_id}"
        );
        *command
    } else {
        ensure!(
            defaults.len() == 1,
            "missing or ambiguous MOVE_TO_COMMAND for actuator {actuator_id}"
        );
        defaults[0]
    };
    let lines = command.lines.clone();
    ensure!(
        !lines.is_empty(),
        "empty MOVE_TO_COMMAND for actuator {actuator_id}"
    );
    let unit_mm = model_length_mm(Length::new(1.0, driver.units))
        .with_context(|| format!("invalid units for driver {driver_id}"))?;
    let max_feed_rate = if driver.max_feed_rate_specified {
        driver.max_feed_rate
    } else {
        0.0
    };
    ensure!(
        max_feed_rate.is_finite() && max_feed_rate >= 0.0,
        "invalid max-feed-rate for driver {driver_id}"
    );
    let remove_comments = driver.remove_comments;
    Ok(MoveTemplate {
        driver_id: driver_id.to_owned(),
        unit_mm,
        using_letter_variables: driver.using_letter_variables,
        max_feed_rate,
        remove_comments,
        lines,
    })
}

fn render_actuator_move(
    template: &MoveTemplate,
    actuator: &ResolvedActuator,
    target_name: &str,
    target: Pose,
    channels: &[usize],
    feed_mm_per_min: f64,
) -> Result<DragFeedStep> {
    ensure!(
        feed_mm_per_min.is_finite() && feed_mm_per_min > 0.0,
        "actuator move {target_name} needs a finite positive feed rate"
    );
    let coordinates = [target.x_mm, target.y_mm, target.z_mm, target.rotation_deg];
    let offsets = [
        actuator.head_offsets.x_mm,
        actuator.head_offsets.y_mm,
        actuator.head_offsets.z_mm,
        actuator.head_offsets.rotation_deg,
    ];
    let mut axes = Vec::new();
    let mut variables = HashMap::from([
        ("Id".to_owned(), TemplateValue::Text(actuator.id.clone())),
        (
            "Name".to_owned(),
            TemplateValue::Text(actuator.name.clone()),
        ),
        ("FeedRate".to_owned(), TemplateValue::Number(0.0)),
        ("FeedRateF".to_owned(), TemplateValue::Number(0.0)),
    ]);
    let mut rate = feed_mm_per_min / template.unit_mm;
    if template.max_feed_rate > 0.0 {
        rate = rate.min(template.max_feed_rate);
    }
    variables.insert("FeedRate".to_owned(), TemplateValue::Number(rate));
    variables.insert("FeedRateF".to_owned(), TemplateValue::Number(rate));
    let mut keys = Vec::new();
    for &channel in channels {
        let Some(binding) = &actuator.axes[channel] else {
            continue;
        };
        let coordinate = coordinates[channel] - offsets[channel];
        ensure!(
            coordinate.is_finite(),
            "non-finite actuator coordinate for {}",
            binding.axis
        );
        if let Some(low) = binding.low {
            ensure!(
                coordinate >= low,
                "actuator axis {} target {coordinate} is below soft limit {low}",
                binding.axis
            );
        }
        if let Some(high) = binding.high {
            ensure!(
                coordinate <= high,
                "actuator axis {} target {coordinate} is above soft limit {high}",
                binding.axis
            );
        }
        let key = if template.using_letter_variables {
            binding.letter.clone()
        } else {
            binding.axis.to_owned()
        };
        ensure!(
            !keys.contains(&key),
            "more than one actuator axis bound to {key}"
        );
        let driver_coordinate = if binding.axis == "Rotation" {
            coordinate
        } else {
            coordinate / template.unit_mm
        };
        ensure!(
            driver_coordinate.is_finite(),
            "non-finite driver coordinate for {}",
            binding.axis
        );
        variables.insert(key.clone(), TemplateValue::Number(driver_coordinate));
        variables.insert(format!("{key}F"), TemplateValue::Number(driver_coordinate));
        variables.insert(
            format!("{key}L"),
            TemplateValue::Text(binding.letter.clone()),
        );
        keys.push(key);
        axes.push(DragAxis {
            id: binding.id.clone(),
            name: binding.name.clone(),
            axis: binding.axis.to_owned(),
            letter: binding.letter.clone(),
            coordinate,
            unit: if binding.axis == "Rotation" {
                "degrees".to_owned()
            } else {
                "mm".to_owned()
            },
        });
    }
    let mut lines = Vec::new();
    let mut used = std::collections::HashSet::new();
    for line in template.lines.iter().flat_map(|text| text.split('\n')) {
        let line = if template.remove_comments {
            line.split_once(';').map_or(line, |(code, _)| code)
        } else {
            line
        };
        let expanded = expand_drag_template(line, &variables, &mut used)?;
        let expanded = expanded.trim();
        ensure!(
            !expanded.contains(['\n', '\r', '\0', '¿', '{', '}']),
            "unresolved actuator move template"
        );
        if !expanded.is_empty() {
            lines.push(expanded.to_owned());
        }
    }
    for key in keys {
        ensure!(
            used.contains(&key) || used.contains(&format!("{key}F")),
            "move template omits the coordinate for {key}"
        );
    }
    ensure!(
        !lines.is_empty(),
        "actuator move template produced no commands"
    );
    Ok(DragFeedStep::Move {
        target: target_name.to_owned(),
        actuator_id: actuator.id.clone(),
        driver_id: template.driver_id.clone(),
        feed_mm_per_min,
        axes,
        commands: lines,
    })
}

fn actuate_step(
    actuator: &ResolvedActuator,
    role: &str,
    on: bool,
    commands: Vec<String>,
    value: Option<f64>,
) -> DragFeedStep {
    DragFeedStep::Actuate {
        role: role.to_owned(),
        actuator_id: actuator.id.clone(),
        driver_id: actuator.driver_id.clone(),
        on,
        value,
        commands,
    }
}

#[derive(Clone)]
enum TemplateValue {
    Text(String),
    Number(f64),
}

fn expand_drag_template(
    template: &str,
    variables: &HashMap<String, TemplateValue>,
    used: &mut std::collections::HashSet<String>,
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
            buffer.push_str(&format_drag_template_value(value, format)?);
            used.insert(name.to_owned());
        } else {
            ensure!(
                is_optional_drag_variable(name),
                "unsupported G-code move variable {{{name}}}"
            );
        }
        rest = tail;
    }
    buffer.push_str(rest);
    Ok(buffer)
}

fn is_optional_drag_variable(name: &str) -> bool {
    if matches!(name, "Acceleration" | "AccelerationF" | "Jerk" | "JerkF") {
        return true;
    }
    let axis = name.trim_end_matches(['F', 'L']);
    matches!(axis, "X" | "Y" | "Z" | "Rotation")
        || (axis.len() == 1 && axis.bytes().all(|c| c.is_ascii_uppercase()))
}

fn format_drag_template_value(value: &TemplateValue, format: &str) -> Result<String> {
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
        (TemplateValue::Text(text), "s", _) => text.clone(),
        (TemplateValue::Number(number), "s", _) => number.to_string(),
        (TemplateValue::Number(number), "d", _) if number.fract() == 0.0 => {
            format!("{number:.0}")
        }
        (TemplateValue::Number(number), "f", _) => format!("{number:.6}"),
        (TemplateValue::Number(number), precision, 'f') => {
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

fn rotate(x: f64, y: f64, angle_deg: f64) -> [f64; 2] {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

fn count(node: Element<'_, '_>, name: &str, default: u64) -> Result<u64> {
    node.attribute(name)
        .map(str::parse::<u64>)
        .transpose()
        .with_context(|| format!("invalid {name}"))
        .map(|value| value.unwrap_or(default))
}

fn size(node: Element<'_, '_>, name: &str) -> Result<u64> {
    let value = node
        .attribute(name)
        .unwrap_or("1")
        .parse::<i32>()
        .with_context(|| format!("invalid {name}"))?;
    Ok(value.max(1) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    fn parse(source: &str) -> Feeder {
        let doc = Document::parse(source).unwrap();
        Feeder::parse(doc.root_element(), "test").unwrap()
    }

    #[test]
    fn resolves_slot_part_and_rotates_pick_offsets() {
        let doc = roxmltree::Document::parse(
            r#"<machine>
                <properties><entry>
                    <string>ReferenceAutoFeederSlot.banks</string>
                    <object><banks><bank id="B"><feeders><feeder id="F" part-id="P">
                        <offsets units="Millimeters" x="2" y="3" z="1" rotation="15"/>
                    </feeder></feeders></bank></banks></object>
                </entry></properties>
                <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder"
                    id="S" bank-id="B" feeder-id="F" part-id="">
                    <location units="Millimeters" x="30" y="35" z="-4" rotation="90"/>
                </feeder></feeders>
            </machine>"#,
        )
        .unwrap();
        let machine = doc.root_element();
        let slot = xml::elements(machine, "feeders").next().unwrap();
        let assignment = slot_assignment(machine, slot).unwrap().unwrap();
        assert_eq!(assignment.attribute("part-id"), Some("P"));
        assert_eq!(
            slot_pick_pose(slot, assignment).unwrap(),
            Pose {
                x_mm: 27.0,
                y_mm: 37.0,
                z_mm: -3.0,
                rotation_deg: 105.0,
            }
        );
    }

    #[test]
    fn slot_bank_model_reports_missing_and_ambiguous_entries() {
        let slot_assignment_error = |source: &str| {
            let doc = Document::parse(source).unwrap();
            let machine = doc.root_element();
            let slot = xml::elements(machine, "feeders").next().unwrap();
            format!("{:#}", slot_assignment(machine, slot).unwrap_err())
        };

        let duplicate_property = r#"<machine>
            <properties>
                <entry><string>ReferenceAutoFeederSlot.banks</string><object><banks/></object></entry>
                <entry><string>ReferenceAutoFeederSlot.banks</string><object><banks/></object></entry>
            </properties>
            <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder"
                id="S" bank-id="B" feeder-id="F"/></feeders>
        </machine>"#;
        assert!(
            slot_assignment_error(duplicate_property)
                .contains("expected one ReferenceAutoFeederSlot.banks, found 2")
        );

        let missing_bank = r#"<machine>
            <properties><entry><string>ReferenceAutoFeederSlot.banks</string>
                <object><banks/></object>
            </entry></properties>
            <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder"
                id="S" bank-id="B" feeder-id="F"/></feeders>
        </machine>"#;
        assert!(slot_assignment_error(missing_bank).contains("expected one B, found 0"));

        let duplicate_feeder = r#"<machine>
            <properties><entry><string>ReferenceAutoFeederSlot.banks</string><object><banks>
                <bank id="B"><feeders>
                    <feeder id="F"/><feeder id="F"/>
                </feeders></bank>
            </banks></object></entry></properties>
            <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder"
                id="S" bank-id="B" feeder-id="F"/></feeders>
        </machine>"#;
        assert!(slot_assignment_error(duplicate_feeder).contains("expected one F, found 2"));

        let duplicate_slot = r#"<machine>
            <properties><entry><string>ReferenceAutoFeederSlot.banks</string><object><banks>
                <bank id="B"><feeders><feeder id="F"/></feeders></bank>
            </banks></object></entry></properties>
            <feeders>
                <feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder" id="S1" bank-id="B" feeder-id="F"/>
                <feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder" id="S2" bank-id="B" feeder-id="F"/>
            </feeders>
        </machine>"#;
        assert!(
            slot_assignment_error(duplicate_slot)
                .contains("feeder F in bank B is assigned to multiple slots")
        );
    }

    #[test]
    fn standard_tray_maps_pockets_by_layout_and_clamps_pick_location() {
        let x_major = parse(
            r#"<feeder class="ReferenceTrayFeeder" tray-count-x="3" tray-count-y="2">
                   <location units="Millimeters" x="30" y="35" z="-10" rotation="45"/>
                   <offsets units="Millimeters" x="2" y="3"/>
               </feeder>"#,
        );
        let Geometry::Tray(tray) = &x_major.geometry else {
            panic!("expected a tray feeder");
        };
        for (feed_count, x, y) in [
            (0, 30.0, 35.0),
            (1, 30.0, 35.0),
            (2, 30.0, 38.0),
            (4, 32.0, 38.0),
            (6, 34.0, 38.0),
            (99, 34.0, 38.0),
        ] {
            let pose = tray.pick_pose_for_count(feed_count);
            assert_eq!((pose.x_mm, pose.y_mm), (x, y), "feed count {feed_count}");
            assert_eq!(pose.z_mm, -10.0);
            assert_eq!(pose.rotation_deg, 45.0);
        }

        let mut cursor = x_major.cursor();
        let pockets: Vec<_> = std::iter::from_fn(|| x_major.feed(&mut cursor).unwrap())
            .map(|slot| slot.pocket.unwrap())
            .collect();
        assert_eq!(pockets, vec![1, 2, 3, 4, 5, 6]);

        let y_major = parse(
            r#"<feeder class="ReferenceTrayFeeder" tray-count-x="2" tray-count-y="3">
                   <location units="Millimeters" x="30" y="35" z="-10"/>
                   <offsets units="Millimeters" x="2" y="3"/>
               </feeder>"#,
        );
        let Geometry::Tray(tray) = &y_major.geometry else {
            panic!("expected a tray feeder");
        };
        assert_eq!(
            (
                tray.pick_pose_for_count(2).x_mm,
                tray.pick_pose_for_count(2).y_mm
            ),
            (32.0, 35.0)
        );
        assert_eq!(
            (
                tray.pick_pose_for_count(3).x_mm,
                tray.pick_pose_for_count(3).y_mm
            ),
            (30.0, 38.0)
        );
    }

    #[test]
    fn standard_tray_honors_skip_next_and_disable_feed_options() {
        let classic = parse(
            r#"<feeder class="ReferenceTrayFeeder" tray-count-x="3" tray-count-y="1"
                       feed-count="2" feed-options="SkipNext">
                   <location units="Millimeters" x="30" y="35" z="-10"/>
                   <offsets units="Millimeters" x="10" y="0"/>
               </feeder>"#,
        );
        let mut cursor = classic.cursor();
        let first = classic.feed(&mut cursor).unwrap().unwrap();
        assert_eq!(first.pocket, Some(2));
        assert_eq!(first.pick_pose.unwrap().x_mm, 40.0);
        let second = classic.feed(&mut cursor).unwrap().unwrap();
        assert_eq!(second.pocket, Some(3));
        assert_eq!(second.pick_pose.unwrap().x_mm, 50.0);
        assert!(classic.feed(&mut cursor).unwrap().is_none());

        // Java advances the first feed even for Disable when feedCount is zero.
        let disabled_zero = parse(
            r#"<feeder class="ReferenceTrayFeeder" tray-count-x="2" tray-count-y="1"
                       feed-count="0" feed-options="Disable">
                   <location units="Millimeters" x="30" y="35" z="-10"/>
                   <offsets units="Millimeters" x="10" y="0"/>
               </feeder>"#,
        );
        let mut cursor = disabled_zero.cursor();
        for _ in 0..3 {
            let slot = disabled_zero.feed(&mut cursor).unwrap().unwrap();
            assert_eq!(slot.pocket, Some(1));
            assert_eq!(slot.pick_pose.unwrap().x_mm, 30.0);
        }

        let skipped_zero = parse(
            r#"<feeder class="ReferenceTrayFeeder" tray-count-x="2" tray-count-y="1"
                       feed-count="0" feed-options="SkipNext">
                   <location units="Millimeters" x="30" y="35" z="-10"/>
                   <offsets units="Millimeters" x="10" y="0"/>
               </feeder>"#,
        );
        let mut cursor = skipped_zero.cursor();
        assert_eq!(
            skipped_zero.feed(&mut cursor).unwrap().unwrap().pocket,
            Some(1)
        );
        assert_eq!(
            skipped_zero.feed(&mut cursor).unwrap().unwrap().pocket,
            Some(2)
        );
        assert!(skipped_zero.feed(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn rotated_tray_maps_rows_legacy_columns_and_component_rotation() {
        let rows = parse(
            r#"<feeder class="ReferenceRotatedTrayFeeder" tray-count-cols="3" tray-count-rows="2"
                       component-rotation-in-tray="45" feed-options="Disable">
                   <location units="Millimeters" x="30" y="40" z="-10" rotation="0"/>
                   <offsets units="Millimeters" x="5" y="10"/>
               </feeder>"#,
        );
        // Java's rotated tray always advances and ignores feed-options.
        let mut cursor = rows.cursor();
        let mut pockets = Vec::new();
        while let Some(slot) = rows.feed(&mut cursor).unwrap() {
            pockets.push((slot.pocket.unwrap(), slot.pick_pose.unwrap()));
        }
        let positions: Vec<_> = pockets
            .iter()
            .map(|(pocket, pose)| (*pocket, pose.x_mm, pose.y_mm, pose.rotation_deg))
            .collect();
        assert_eq!(
            positions,
            vec![
                (1, 30.0, 40.0, 45.0),
                (2, 35.0, 40.0, 45.0),
                (3, 40.0, 40.0, 45.0),
                (4, 30.0, 30.0, 45.0),
                (5, 35.0, 30.0, 45.0),
                (6, 40.0, 30.0, 45.0),
            ]
        );

        let legacy = parse(
            r#"<feeder class="ReferenceRotatedTrayFeeder" tray-count-cols="3" tray-count-rows="2"
                       legacy-picking-in-progress="true">
                   <location units="Millimeters" x="30" y="40" z="-10"/>
                   <offsets units="Millimeters" x="5" y="10"/>
               </feeder>"#,
        );
        let Geometry::Tray(tray) = &legacy.geometry else {
            panic!("expected a tray feeder");
        };
        // Legacy horizontal trays step through every row before the next column.
        assert_eq!(
            (
                tray.pick_pose_for_count(2).x_mm,
                tray.pick_pose_for_count(2).y_mm
            ),
            (30.0, 30.0)
        );
        assert_eq!(
            (
                tray.pick_pose_for_count(4).x_mm,
                tray.pick_pose_for_count(4).y_mm
            ),
            (35.0, 30.0)
        );
    }

    #[test]
    fn rotated_tray_migrates_legacy_tray_rotation_and_cursor() {
        let feeder = parse(
            r#"<feeder class="ReferenceRotatedTrayFeeder" tray-count-cols="2" tray-count-rows="2"
                       feed-count="2" tray-rotation="10">
                   <location units="Millimeters" x="30" y="40" z="-10" rotation="25"/>
                   <offsets units="Millimeters" x="5" y="10"/>
               </feeder>"#,
        );
        let migration = feeder.legacy_tray_rotation().unwrap();
        assert_eq!(migration.tray_rotation_deg, 10.0);
        assert_eq!(migration.component_rotation_deg, 15.0);
        assert!(migration.legacy_order);
        // Java bumped feedCount from 2 to 3 during migration, so the next feed is pocket 4.
        let mut cursor = feeder.cursor();
        let slot = feeder.feed(&mut cursor).unwrap().unwrap();
        assert_eq!(slot.pocket, Some(4));
        let pose = slot.pick_pose.unwrap();
        assert_eq!(pose.rotation_deg, 25.0);
        // Legacy order with cols >= rows: index 3 -> column 1, row 1.
        let (sin, cos) = 10.0_f64.to_radians().sin_cos();
        assert!((pose.x_mm - (30.0 + 5.0 * cos - (-10.0) * sin)).abs() < 1e-8);
        assert!((pose.y_mm - (40.0 + 5.0 * sin + (-10.0) * cos)).abs() < 1e-8);
        assert!(feeder.feed(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn rotated_tray_advances_across_rows_and_stops_at_capacity() {
        let feeder = parse(
            r#"<feeder class="ReferenceRotatedTrayFeeder" tray-count-cols="2" tray-count-rows="2"
                       feed-count="1" component-rotation-in-tray="45">
                   <location units="Millimeters" x="30" y="40" z="-10" rotation="90"/>
                   <offsets units="Millimeters" x="5" y="10"/>
               </feeder>"#,
        );
        let mut cursor = feeder.cursor();
        for (pocket, x, y) in [(2, 30.0, 45.0), (3, 40.0, 40.0), (4, 40.0, 45.0)] {
            let slot = feeder.feed(&mut cursor).unwrap().unwrap();
            assert_eq!(slot.pocket, Some(pocket));
            let pose = slot.pick_pose.unwrap();
            assert!((pose.x_mm - x).abs() < 1e-8);
            assert!((pose.y_mm - y).abs() < 1e-8);
            assert_eq!(pose.rotation_deg, 135.0);
        }
        assert!(feeder.feed(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn strip_preserves_java_eia_flag_and_legacy_rotation() {
        let first_rotation = |attributes: &str| {
            let input = format!(
                r#"<feeder class="ReferenceStripFeeder" {attributes}>
                    <location units="Millimeters" rotation="25"/>
                    <reference-hole-location units="Millimeters" x="10" y="10" z="-5"/>
                    <last-hole-location units="Millimeters" x="18" y="10"/>
                </feeder>"#
            );
            let doc = Document::parse(&input).unwrap();
            let strip = Strip::parse(doc.root_element())?;
            Ok::<_, anyhow::Error>(strip.pose(1).rotation_deg)
        };
        for attributes in [
            r#"standard-eia-481="true""#,
            r#"standard-eia481="true""#,
            r#"standard-eia-481="true" standard-eia481="true""#,
        ] {
            assert_eq!(first_rotation(attributes).unwrap(), 205.0);
        }
        assert_eq!(
            first_rotation(r#"standard-eia-481="false""#).unwrap(),
            115.0
        );
        assert_eq!(first_rotation("").unwrap(), 115.0);
        let conflict =
            first_rotation(r#"standard-eia-481="true" standard-eia481="false""#).unwrap_err();
        assert!(
            conflict
                .to_string()
                .contains("conflicting standard-eia-481")
        );
    }

    #[test]
    fn live_feeder_model_validates_mutable_state_location_and_behavior() {
        let live = |source: &str| {
            let doc = Document::parse(source).unwrap();
            parse_live_feeder(doc.root_element(), "F", true)
        };
        let auto = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="F" actuator-name="A" actuator-value="1"><location units="Millimeters" x="30" y="35" z="-3"/></feeder>"#;
        let result = live(auto).unwrap();
        assert_eq!(result.pockets, None);
        assert!(!result.requires_vision);

        let disabled = auto.replace("actuator-name", r#"feed-options="Disable" actuator-name"#);
        assert_eq!(live(&disabled).unwrap().pockets, None);
        let tray = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTrayFeeder" id="F" feed-options="SkipNext" tray-count-x="2" tray-count-y="1"><location units="Millimeters" x="30" y="35" z="-3"/><offsets units="Millimeters" x="10" y="0"/></feeder>"#;
        assert_eq!(live(tray).unwrap().pockets, Some((0, 2)));
        let tube = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F" feed-options="Disable"><location units="Millimeters" x="30" y="35" z="-3"/></feeder>"#;
        assert!(
            format!("{:#}", live(tube).unwrap_err())
                .contains("needs unsupported mutable feed state")
        );

        let no_location =
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F"/>"#;
        assert!(
            format!("{:#}", live(no_location).unwrap_err())
                .contains("feeder F has no fixed pick location")
        );
        let no_z = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="F"><location units="Millimeters" x="30" y="35"/></feeder>"#;
        assert!(format!("{:#}", live(no_z).unwrap_err()).contains("<location> requires z"));
        let unsupported = r#"<feeder class="org.example.UnknownFeeder" id="F"><location units="Millimeters" x="30" y="35" z="-3"/></feeder>"#;
        assert!(
            format!("{:#}", live(unsupported).unwrap_err())
                .contains("feeder F requires unsupported live feeder behavior")
        );

        let drag = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F" actuator-name="Advance">
            <location units="Millimeters" x="30" y="35" z="-3"/>
            <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
            <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
            <vision enabled="false"/>
        </feeder>"#;
        let result = live(drag).unwrap();
        assert_eq!(result.pockets, None);
        assert!(!result.requires_vision);
        let drag_vision = drag.replace(
            r#"<vision enabled="false"/>"#,
            r#"<vision enabled="true" template-image-name="tmpl.png"><area-of-interest x="0" y="0" width="20" height="20"/></vision>"#,
        );
        assert!(live(&drag_vision).unwrap().requires_vision);
        let drag_doc = Document::parse(&drag_vision).unwrap();
        assert!(
            format!(
                "{:#}",
                parse_live_feeder(drag_doc.root_element(), "F", false).unwrap_err()
            )
            .contains("feeder F vision requires a camera device")
        );
        let drag_options = drag.replace(
            r#"actuator-name="Advance""#,
            r#"actuator-name="Advance" feed-options="SkipNext""#,
        );
        assert!(
            format!("{:#}", live(&drag_options).unwrap_err())
                .contains("feeder F needs unsupported mutable feed state")
        );

        let lever = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLeverFeeder" id="F" actuator-name="Advance">
            <location units="Millimeters" x="30" y="35" z="-3"/>
            <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
            <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
            <vision enabled="false"/>
        </feeder>"#;
        let result = live(lever).unwrap();
        assert_eq!(result.pockets, None);
        assert!(!result.requires_vision);
        let lever_vision = lever.replace(
            r#"<vision enabled="false"/>"#,
            r#"<vision enabled="true" template-image-name="tmpl.png"><area-of-interest x="0" y="0" width="20" height="20"/></vision>"#,
        );
        assert!(live(&lever_vision).unwrap().requires_vision);
        let lever_doc = Document::parse(&lever_vision).unwrap();
        assert!(
            format!(
                "{:#}",
                parse_live_feeder(lever_doc.root_element(), "F", false).unwrap_err()
            )
            .contains("feeder F vision requires a camera device")
        );
        let lever_options = lever.replace(
            r#"actuator-name="Advance""#,
            r#"actuator-name="Advance" feed-options="Disable""#,
        );
        assert!(
            format!("{:#}", live(&lever_options).unwrap_err())
                .contains("feeder F needs unsupported mutable feed state")
        );
    }

    #[test]
    fn live_camera_feeders_require_a_camera_device_and_are_marked_for_vision() {
        for (class, extra) in [
            (
                "org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder",
                "",
            ),
            (
                "org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder",
                "",
            ),
            (
                "org.openpnp.machine.reference.feeder.ReferenceHeapFeeder",
                "drop-box-id=\"D\"",
            ),
        ] {
            let source = format!(
                r#"<feeder class="{class}" id="F" {extra}><location units="Millimeters" x="30" y="35" z="-3"/></feeder>"#
            );
            let doc = Document::parse(&source).unwrap();
            let live = parse_live_feeder(doc.root_element(), "F", true).unwrap();
            assert!(live.requires_vision, "{class}");
            let error = parse_live_feeder(doc.root_element(), "F", false).unwrap_err();
            assert!(
                format!("{error:#}").contains("requires a camera device"),
                "{class}: {error:#}"
            );
        }
    }

    #[test]
    fn live_push_pull_and_blinds_vision_accept_with_camera_and_reject_ocr_only() {
        let push_pull = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="F"><location units="Millimeters" x="30" y="35" z="-3"/><hole-1-location units="Millimeters" x="0" y="0" z="0"/><hole-2-location units="Millimeters" x="0" y="4" z="0"/><feed-start-location units="Millimeters" x="10" y="20" z="-3"/><feed-end-location units="Millimeters" x="14" y="20" z="-3"/></feeder>"#;
        let doc = Document::parse(push_pull).unwrap();
        assert!(
            parse_live_feeder(doc.root_element(), "F", true)
                .unwrap()
                .requires_vision
        );
        assert!(
            format!(
                "{:#}",
                parse_live_feeder(doc.root_element(), "F", false).unwrap_err()
            )
            .contains("requires a camera device")
        );
        let disabled = push_pull.replace("id=\"F\"", "id=\"F\" calibration-trigger=\"None\"");
        let doc = Document::parse(&disabled).unwrap();
        assert!(
            !parse_live_feeder(doc.root_element(), "F", false)
                .unwrap()
                .requires_vision
        );

        let blinds = r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="F" vision-enabled="true" cover-type="BlindsCover" cover-actuation="CheckOpen" first-pocket="1" last-pocket="2"><location units="Millimeters" x="0" y="0" z="-3" rotation="0"/><fiducial-1-location units="Millimeters" x="0" y="0" z="0"/><fiducial-2-location units="Millimeters" x="10" y="0" z="0"/><fiducial-3-location units="Millimeters" x="0" y="10" z="0"/><tape-length value="10" units="Millimeters"/><pocket-pitch value="4" units="Millimeters"/></feeder>"#;
        let doc = Document::parse(blinds).unwrap();
        assert!(
            parse_live_feeder(doc.root_element(), "F", true)
                .unwrap()
                .requires_vision
        );
        let ocr = blinds.replace("id=\"F\"", "id=\"F\" ocr-action=\"ChangePart\"");
        let doc = Document::parse(&ocr).unwrap();
        assert!(
            format!(
                "{:#}",
                parse_live_feeder(doc.root_element(), "F", true).unwrap_err()
            )
            .contains("OCR action is unsupported")
        );
        let no_vision = blinds.replace("vision-enabled=\"true\"", "vision-enabled=\"false\"");
        let doc = Document::parse(&no_vision).unwrap();
        assert!(
            format!(
                "{:#}",
                parse_live_feeder(doc.root_element(), "F", true).unwrap_err()
            )
            .contains("cover checking requires vision-enabled=true")
        );
    }

    #[test]
    fn move_before_feed_requires_explicit_location_axes_from_the_model() {
        let doc =
            Document::parse(r#"<feeder><location units="Millimeters" x="1" y="2"/></feeder>"#)
                .unwrap();
        let error = require_location_axes(doc.root_element(), "move-before-feed needs a location")
            .unwrap_err();
        assert!(error.to_string().contains("<location> requires z"));
        let doc = Document::parse(r#"<feeder/>"#).unwrap();
        let error = require_location_axes(doc.root_element(), "move-before-feed needs a location")
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("move-before-feed needs a location")
        );
    }

    #[test]
    fn strip_scales_part_pitch_from_the_sprocket_holes() {
        let feeder = parse(
            r#"<feeder class="ReferenceStripFeeder" standard-eia481="true" max-feed-count="2">
                   <reference-hole-location units="Millimeters" x="10" y="10" z="-5"/>
                   <last-hole-location units="Millimeters" x="18.2" y="10" z="-5"/>
                   <part-pitch units="Millimeters" value="2"/>
               </feeder>"#,
        );
        let mut cursor = feeder.cursor();
        let first = feeder
            .feed(&mut cursor)
            .unwrap()
            .unwrap()
            .pick_pose
            .unwrap();
        let second = feeder
            .feed(&mut cursor)
            .unwrap()
            .unwrap()
            .pick_pose
            .unwrap();
        assert_eq!(first.z_mm, -5.0);
        assert!((first.x_mm - 8.0).abs() < 1e-8);
        assert!((first.y_mm - 13.5).abs() < 1e-8);
        assert!((second.x_mm - first.x_mm - 2.05).abs() < 1e-8);
        assert!(feeder.feed(&mut cursor).unwrap().is_none());
    }

    fn strip_fixture() -> Strip {
        let feeder = parse(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" standard-eia-481="true">
                   <reference-hole-location units="Millimeters" x="10" y="10" z="-5"/>
                   <last-hole-location units="Millimeters" x="18" y="10" z="-5"/>
                   <part-pitch units="Millimeters" value="4"/>
               </feeder>"#,
        );
        match feeder.geometry {
            Geometry::Strip(strip) => strip,
            _ => panic!("expected strip"),
        }
    }

    fn hole_at(x_mm: f64) -> Pose {
        Pose {
            x_mm,
            y_mm: 0.0,
            z_mm: 5.1,
            rotation_deg: 0.0,
        }
    }

    #[test]
    fn strip_auto_setup_skips_empty_pockets_and_tracks_linear_offset() {
        let strip = strip_fixture();
        let holes: Vec<_> = (0..=5)
            .map(|index| hole_at(f64::from(index) * 4.0))
            .collect();
        let mut tried = Vec::new();
        let result = strip
            .find_occupied_pocket(&holes, 5.5, 8.0, 0.0, |pick| {
                tried.push(pick.x_mm);
                assert!((pick.y_mm - 5.5).abs() < 1e-4);
                assert!((pick.z_mm - 5.1).abs() < 1e-4);
                Ok(pick.x_mm > 13.0)
            })
            .unwrap();
        assert_eq!(tried.len(), 4);
        for (actual, expected) in tried.iter().zip([2.0, 6.0, 10.0, 14.0]) {
            assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
        }
        assert_eq!(result.reference.x_mm, 16.0);
        assert_eq!(result.last.x_mm, 20.0);
        assert_eq!(result.linear_offset_mm, 2.0);
        let configured = strip.with_auto_setup(&result, 12.0, 8.0).unwrap();
        assert!((configured.pose(1).x_mm - 14.0).abs() < 1e-4);
        assert!((configured.pose(2).x_mm - 22.0).abs() < 1e-4);
    }

    #[test]
    fn strip_auto_setup_detects_pocket_alongside_hole_and_rejects_empty_tape() {
        let strip = strip_fixture();
        let holes = vec![hole_at(12.0), hole_at(8.0), hole_at(4.0), hole_at(0.0)];
        let result = strip
            .find_occupied_pocket(&holes, 3.5, 2.0, 0.0, |pick| {
                Ok((pick.x_mm - 8.0).abs() < 1e-4)
            })
            .unwrap();
        assert_eq!(result.reference.x_mm, 8.0);
        assert_eq!(result.linear_offset_mm, 0.0);
        let error = strip
            .find_occupied_pocket(&holes[..3], 5.5, 8.0, 0.0, |_| Ok(false))
            .unwrap_err();
        assert!(error.to_string().contains("No occupied pocket"));
    }

    #[test]
    fn strip_auto_setup_orients_holes_using_saved_direction_only_for_same_strip() {
        let mut holes = vec![hole_at(0.0), hole_at(4.0), hole_at(8.0)];
        let other_strip = Pose {
            x_mm: 8.0,
            y_mm: 5.5,
            z_mm: 5.1,
            rotation_deg: 0.0,
        };
        let error =
            strip_orient_setup_holes(&mut holes, hole_at(0.0), other_strip, hole_at(4.0), 5.5)
                .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Aim the camera over the pockets")
        );
        strip_orient_setup_holes(&mut holes, hole_at(0.0), hole_at(8.0), hole_at(4.0), 5.5)
            .unwrap();
        assert_eq!(holes[0].x_mm, 8.0);
    }

    #[test]
    fn strip_scales_part_pitch_from_four_sprocket_intervals() {
        let feeder = parse(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" standard-eia-481="true">
                   <reference-hole-location units="Millimeters" x="57.765" y="152.757" z="5.1"/>
                   <last-hole-location units="Millimeters" x="57.969" y="136.700" z="5.1"/>
                   <part-pitch units="Millimeters" value="8"/>
               </feeder>"#,
        );
        let Geometry::Strip(strip) = &feeder.geometry else {
            panic!("expected strip");
        };
        let first = strip.pose(1);
        let second = strip.pose(2);
        let distance = (second.x_mm - first.x_mm).hypot(second.y_mm - first.y_mm);
        assert!((distance - 8.029148).abs() < 0.000001, "{distance}");
        assert_eq!(strip.part_pitch, 8.0);
    }
}
