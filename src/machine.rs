//! Resource declarations loaded from the OpenPnP configuration directory.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::feeder::Feeder;
use crate::xml::{self, Element};

const STARTER_FILES: [(&str, &[u8]); 3] = [
    (
        "machine.xml",
        include_bytes!("main/resources/config/machine.xml"),
    ),
    (
        "parts.xml",
        include_bytes!("main/resources/config/parts.xml"),
    ),
    (
        "packages.xml",
        include_bytes!("main/resources/config/packages.xml"),
    ),
];

/// Locate the configuration used by existing OpenPnP installations.
pub fn default_config_directory() -> Option<PathBuf> {
    let home_variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os("OPENPNP_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os(home_variable)
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".openpnp2"))
        })
}

/// Create a starter configuration backed by the reference offline machine.
/// A pre-existing directory is left untouched, even if it is empty.
pub fn initialize_config_directory(directory: &Path) -> Result<()> {
    fs::create_dir(directory).with_context(|| {
        format!(
            "creating new configuration directory {}",
            directory.display()
        )
    })?;
    let mut created = Vec::new();
    let result = (|| {
        for (name, contents) in STARTER_FILES {
            let path = directory.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .with_context(|| format!("creating {}", path.display()))?;
            created.push(path.clone());
            file.write_all(contents)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        MachineConfiguration::load(directory)?;
        Ok(())
    })();
    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(directory);
    }
    result
}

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
            if matches!(
                feeder.attribute("class"),
                Some(crate::feeder::SLOT_AUTO_FEEDER | crate::feeder::SLOT_SCHULTZ_FEEDER)
            ) {
                if let Some(assignment) = crate::feeder::slot_assignment(machine, feeder)
                    .with_context(|| format!("slot {id}"))?
                {
                    if let Some(part) = assignment
                        .attribute("part-id")
                        .filter(|part| !part.is_empty())
                    {
                        let definition = Feeder::parse_slot(feeder, id, assignment)
                            .with_context(|| format!("slot {id}"))?;
                        feeders.entry(part.to_owned()).or_default().push(definition);
                    }
                }
            } else if let Some(part) = feeder.attribute("part-id").filter(|part| !part.is_empty()) {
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
