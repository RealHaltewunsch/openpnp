//! Photon feeder slot table persisted as a machine property.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use roxmltree::Node;

use crate::geometry::Pose;
use crate::xml;

const FEEDER_SLOTS_PROPERTY: &str = "PhotonFeeder.FeederSlots";

/// One Photon feeder slot with its optional configured location.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub address: u8,
    pub location: Option<Pose>,
}

impl Slot {
    /// Java `Slot.getIdentifierFromAddress`.
    pub fn identifier(&self) -> String {
        format!("PHOTON-SLOT-{}", self.address)
    }
}

/// Saved `PhotonFeederSlots` table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotonFeederSlots {
    slots: BTreeMap<u8, Slot>,
}

impl PhotonFeederSlots {
    /// Return the slot for `address`, creating an unconfigured slot on demand
    /// like Java `PhotonFeederSlots.getSlot`.
    pub fn get_slot(&mut self, address: u8) -> &mut Slot {
        self.slots.entry(address).or_insert(Slot {
            address,
            location: None,
        })
    }

    pub fn slot(&self, address: u8) -> Option<&Slot> {
        self.slots.get(&address)
    }

    pub fn slot_location(&self, address: u8) -> Option<Pose> {
        self.slots.get(&address).and_then(|slot| slot.location)
    }

    pub fn set_slot_location(&mut self, address: u8, location: Option<Pose>) {
        self.get_slot(address).location = location;
    }

    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.slots.values()
    }

    /// Load the `PhotonFeeder.FeederSlots` machine property from a `<machine>`
    /// element. A missing property yields an empty table, matching Java's lazy
    /// `PhotonProperties` creation.
    pub fn from_machine(machine: Node<'_, '_>) -> Result<Self> {
        let Some(entry) = property_entry(machine, FEEDER_SLOTS_PROPERTY)? else {
            return Ok(Self::default());
        };
        let object = xml::child(entry, "object").unwrap_or(entry);
        let mut slots = BTreeMap::new();
        for node in object
            .descendants()
            .filter(|node| node.is_element() && node.has_tag_name("slot"))
        {
            let raw = xml::required(node, "address")?;
            let address = raw
                .trim()
                .parse::<u8>()
                .with_context(|| format!("invalid Photon slot address {raw:?}"))?;
            ensure!(
                !slots.contains_key(&address),
                "duplicate Photon slot address {address}"
            );
            let location = if xml::child(node, "location").is_some() {
                let pose = xml::location(node, "location")
                    .with_context(|| format!("Photon slot {address} location"))?;
                ensure!(
                    [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg,]
                        .into_iter()
                        .all(f64::is_finite),
                    "Photon slot {address} location must be finite"
                );
                Some(pose)
            } else {
                None
            };
            slots.insert(address, Slot { address, location });
        }
        Ok(Self { slots })
    }

    /// Load the slot table from a saved `machine.xml`.
    pub fn from_machine_xml(path: &Path) -> Result<Self> {
        xml::read(path, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            Self::from_machine(machine)
        })
    }
}

/// Find the machine property entry for `key`.
pub(crate) fn property_entry<'a, 'input>(
    machine: Node<'a, 'input>,
    key: &str,
) -> Result<Option<Node<'a, 'input>>> {
    let mut matches = Vec::new();
    for entry in xml::elements(machine, "properties") {
        let entry_key = xml::child(entry, "string")
            .and_then(|node| node.text())
            .map(str::trim);
        if entry_key == Some(key) || entry.attribute("key") == Some(key) {
            matches.push(entry);
        }
    }
    ensure!(matches.len() <= 1, "duplicate machine property {key}");
    Ok(matches.pop())
}
