//! Live Photon feeder discovery, slot resolution and bus feed execution.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};

use crate::{
    controller::{ActuatorValueQuery, ConnectedController},
    feeder::{PHOTON_FEEDER, PhotonFeeder as SavedPhotonFeeder},
    geometry::Pose,
    photon::{
        feeder::{self, PhotonFeederRuntime, PhotonProperties},
        protocol::{PhotonActuator, PhotonBus},
    },
    routes::PhotonActuation,
    xml,
};

/// State for the Photon feeders used by one live job.
pub(super) struct LivePhoton {
    actuator: Option<ActuatorValueQuery>,
    properties: Option<PhotonProperties>,
    runtimes: Vec<PhotonFeederRuntime>,
    feeder_ids: Vec<String>,
    index: HashMap<String, usize>,
}

impl LivePhoton {
    /// Load the active Photon feeders from `machine.xml`. Photon feeder data is
    /// resolved only when at least one active feeder uses the protocol.
    pub(super) fn load(
        machine_xml: &Path,
        driver_id: &str,
        active_feeders: &HashSet<String>,
    ) -> Result<Self> {
        let saved = if active_feeders.is_empty() {
            Vec::new()
        } else {
            xml::read(machine_xml, "openpnp-machine", |root| {
                let machine = xml::child(root, "machine").context("missing <machine> element")?;
                let mut saved = Vec::new();
                for node in xml::elements(machine, "feeders") {
                    let id = xml::required(node, "id")?.trim();
                    if !active_feeders.contains(id)
                        || node.attribute("class") != Some(PHOTON_FEEDER)
                    {
                        continue;
                    }
                    let model = SavedPhotonFeeder::parse(node, id)
                        .with_context(|| format!("Photon feeder {id}"))?;
                    saved.push((id.to_owned(), model));
                }
                Ok(saved)
            })?
        };
        if saved.is_empty() {
            return Ok(Self {
                actuator: None,
                properties: None,
                runtimes: Vec::new(),
                feeder_ids: Vec::new(),
                index: HashMap::new(),
            });
        }
        let properties = PhotonProperties::from_machine_xml(machine_xml)?;
        ensure!(
            properties
                .slots()
                .slots()
                .any(|slot| slot.location.is_some()),
            "Photon feeders require a configured PhotonFeeder.FeederSlots slot location"
        );
        let query = ActuatorValueQuery::load_photon_data(machine_xml, driver_id)?;
        query.validate_live(driver_id)?;
        let max_retries = properties.feeder_communication_max_retry();
        let mut runtimes = Vec::with_capacity(saved.len());
        let mut feeder_ids = Vec::with_capacity(saved.len());
        let mut index = HashMap::with_capacity(saved.len());
        for (position, (id, model)) in saved.iter().enumerate() {
            ensure!(
                model
                    .hardware_id
                    .as_deref()
                    .is_some_and(|hardware| !hardware.trim().is_empty()),
                "Photon feeder {id} requires a hardware ID"
            );
            ensure!(
                model.offset.is_some(),
                "Photon feeder {id} has no configured offset"
            );
            runtimes.push(PhotonFeederRuntime::from_saved(model, max_retries));
            feeder_ids.push(id.clone());
            index.insert(id.clone(), position);
        }
        Ok(Self {
            actuator: Some(query),
            properties: Some(properties),
            runtimes,
            feeder_ids,
            index,
        })
    }

    pub(super) fn has_feeders(&self) -> bool {
        !self.runtimes.is_empty()
    }

    pub(super) fn handles(&self, feeder_id: &str) -> bool {
        self.index.contains_key(feeder_id)
    }

    /// Discover each feeder's slot address and initialize it before any job
    /// motion. Returns the resolved pick pose (slot offset with rotation) for
    /// each active Photon feeder, keyed by feeder ID.
    pub(super) fn prepare(
        &mut self,
        controller: &mut ConnectedController,
    ) -> Result<HashMap<String, Pose>> {
        if self.runtimes.is_empty() {
            return Ok(HashMap::new());
        }
        let Self {
            actuator,
            properties,
            runtimes,
            feeder_ids,
            ..
        } = self;
        let query = actuator
            .as_ref()
            .context("Photon actuator was not loaded")?;
        let properties = properties
            .as_mut()
            .context("Photon properties were not loaded")?;
        let initial_len = runtimes.len();
        let mut resolved = HashMap::with_capacity(initial_len);
        let mut bridge = ControllerPhotonActuator { controller, query };
        let mut bus = PhotonBus::new(0, &mut bridge);
        for position in 0..initial_len {
            feeder::prepare_for_job(runtimes, position, &mut bus, properties.slots_mut())
                .with_context(|| format!("preparing Photon feeder {}", feeder_ids[position]))?;
            let pose = runtimes[position]
                .pick_location(properties.slots_mut())
                .with_context(|| format!("resolving Photon feeder {}", feeder_ids[position]))?;
            resolved.insert(feeder_ids[position].clone(), pose);
        }
        Ok(resolved)
    }

    /// Execute one live Photon feed through the controller's data actuator.
    /// The caller supplies the pick-safe-Z move beforehand when
    /// `moveWhileFeeding` is enabled.
    pub(super) fn feed(
        &mut self,
        action: &PhotonActuation,
        controller: &mut ConnectedController,
    ) -> Result<()> {
        let Some(&position) = self.index.get(&action.feeder_id) else {
            bail!(
                "Photon feeder {} was not prepared for this job",
                action.feeder_id
            );
        };
        let Self {
            actuator,
            properties,
            runtimes,
            ..
        } = self;
        let query = actuator
            .as_ref()
            .context("Photon actuator was not loaded")?;
        let properties = properties
            .as_mut()
            .context("Photon properties were not loaded")?;
        ensure!(
            runtimes[position].hardware_id.as_deref() == Some(action.hardware_id.as_str()),
            "Photon feeder {} hardware ID changed after discovery",
            action.feeder_id
        );
        ensure!(
            runtimes[position].part_pitch == action.part_pitch,
            "Photon feeder {} part pitch changed after discovery",
            action.feeder_id
        );
        let mut bridge = ControllerPhotonActuator { controller, query };
        let mut bus = PhotonBus::new(0, &mut bridge);
        feeder::feed(
            runtimes,
            position,
            &mut bus,
            properties.slots_mut(),
            action.part_pitch,
            || Ok(()),
        )
        .with_context(|| format!("feeding Photon feeder {}", action.feeder_id))
    }
}

struct ControllerPhotonActuator<'a> {
    controller: &'a mut ConnectedController,
    query: &'a ActuatorValueQuery,
}

impl PhotonActuator for ControllerPhotonActuator<'_> {
    fn read(&mut self, command: &str) -> Result<String> {
        let report = self.controller.read_actuator_value(self.query, command)?;
        Ok(report.value)
    }
}
