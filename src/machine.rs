//! Resource declarations loaded from the OpenPnP configuration directory.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::feeder::Feeder;
use crate::xml::{self, Element};

#[derive(Debug)]
pub struct MachineConfiguration {
    pub(crate) parts: HashMap<String, Part>,
    pub(crate) packages: HashMap<String, HashSet<String>>,
    pub(crate) feeders: HashMap<String, Vec<Feeder>>,
    pub(crate) nozzles: Vec<Nozzle>,
}

#[derive(Debug)]
pub(crate) struct Part {
    pub package_id: String,
    pub height_mm: Option<f64>,
}

#[derive(Debug)]
pub(crate) struct Nozzle {
    pub id: String,
    pub compatible_tips: Vec<String>,
    pub loaded_tip: Option<String>,
    pub changer_enabled: bool,
}

impl MachineConfiguration {
    /// Read the parts, packages and default head of a saved machine configuration.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self> {
        let directory = directory.as_ref();
        let parts = xml::read(&directory.join("parts.xml"), "openpnp-parts", |root| {
            let mut parts = HashMap::new();
            for entry in root.children().filter(|node| node.has_tag_name("part")) {
                let id = xml::required(entry, "id")?;
                let package_id = entry.attribute("package-id").unwrap_or_default().to_owned();
                let height = xml::number_attr(entry, "height", 0.0)?;
                let units = entry.attribute("height-units").unwrap_or("Millimeters");
                let height = height * xml::mm_per_unit(units)?;
                ensure!(height.is_finite(), "non-finite height for {id}");
                let part = Part {
                    package_id,
                    height_mm: (height > 0.0).then_some(height),
                };
                ensure!(
                    parts.insert(id.to_owned(), part).is_none(),
                    "duplicate part ID {id:?}"
                );
            }
            Ok(parts)
        })?;
        let packages = xml::read(
            &directory.join("packages.xml"),
            "openpnp-packages",
            |root| {
                let mut packages = HashMap::new();
                for entry in root.children().filter(|node| node.has_tag_name("package")) {
                    let id = xml::required(entry, "id")?;
                    let tips = compatible_tips(entry)?;
                    ensure!(
                        packages
                            .insert(id.to_owned(), tips.into_iter().collect())
                            .is_none(),
                        "duplicate package ID {id:?}"
                    );
                }
                Ok(packages)
            },
        )?;

        xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            Ok(Self {
                parts,
                packages,
                feeders: feeders(machine)?,
                nozzles: default_head_nozzles(machine)?,
            })
        })
    }
}

fn feeders(machine: Element<'_, '_>) -> Result<HashMap<String, Vec<Feeder>>> {
    let mut feeders: HashMap<String, Vec<Feeder>> = HashMap::new();
    let mut ids = HashSet::new();
    for feeder in xml::elements(machine, "feeders") {
        let id = xml::required(feeder, "id")?;
        ensure!(ids.insert(id), "duplicate feeder ID {id:?}");
        if xml::bool_attr(feeder, "enabled", false)? {
            if let Some(part) = feeder.attribute("part-id").filter(|part| !part.is_empty()) {
                let definition =
                    Feeder::parse(feeder, id).with_context(|| format!("feeder {id}"))?;
                feeders.entry(part.to_owned()).or_default().push(definition);
            }
        }
    }
    Ok(feeders)
}

fn default_head_nozzles(machine: Element<'_, '_>) -> Result<Vec<Nozzle>> {
    let mut tip_ids = HashSet::new();
    for tip in xml::elements(machine, "nozzle-tips") {
        let id = xml::required(tip, "id")?;
        ensure!(tip_ids.insert(id), "duplicate nozzle tip ID {id:?}");
    }
    let mut nozzle_ids = HashSet::new();
    let mut loaded = HashSet::new();
    let mut reserved = HashSet::new();
    let mut nozzles = Vec::new();
    // Java plans with the first head. A tip on any other head is unavailable
    // to its changer for the entire job.
    for (index, head) in xml::elements(machine, "heads").enumerate() {
        for element in xml::elements(head, "nozzles") {
            let id = xml::required(element, "id")?;
            ensure!(nozzle_ids.insert(id), "duplicate nozzle ID {id:?}");
            let loaded_tip = element
                .attribute("current-nozzle-tip-id")
                .filter(|tip| !tip.is_empty());
            if let Some(tip) = loaded_tip {
                ensure!(
                    tip_ids.contains(tip),
                    "nozzle {id} has unknown loaded tip {tip:?}"
                );
                ensure!(
                    loaded.insert(tip),
                    "tip {tip:?} is loaded on multiple nozzles"
                );
                if index != 0 {
                    reserved.insert(tip);
                }
            }
            if index == 0 {
                nozzles.push(Nozzle {
                    id: id.into(),
                    compatible_tips: compatible_tips(element)?,
                    loaded_tip: loaded_tip.map(str::to_owned),
                    changer_enabled: xml::bool_attr(element, "changer-enabled", false)?,
                });
            }
        }
    }
    for nozzle in &mut nozzles {
        nozzle
            .compatible_tips
            .retain(|tip| tip_ids.contains(tip.as_str()) && !reserved.contains(tip.as_str()));
    }
    Ok(nozzles)
}

fn compatible_tips(element: Element<'_, '_>) -> Result<Vec<String>> {
    xml::elements(element, "compatible-nozzle-tip-ids")
        .map(|tip| {
            tip.text()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .context("empty compatible nozzle tip ID")
        })
        .collect()
}
