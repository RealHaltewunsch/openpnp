//! Resource declarations loaded from the OpenPnP configuration directory.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::feeder::Feeder;
use crate::xml::{self, Element};

pub use crate::feeder::{DragAxis, DragFeedPreview, DragFeedStep, preview_drag_feeder};
pub use crate::model::{
    AxisKind, AxisType, BacklashCompensationMethod, NozzleRotationMode, NozzleTip, Package, Part,
    ReferenceActuator, ReferenceAxis, ReferenceCamera, ReferenceDriver, ReferenceHead,
    ReferenceNozzle, ReferencePnpJobProcessor,
};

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
        crate::configuration::Configuration::load(directory)?;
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
    pub(crate) packages: HashMap<String, Package>,
    pub(crate) package_tips: HashMap<String, HashSet<String>>,
    pub(crate) feeders: HashMap<String, Vec<Feeder>>,
    pub(crate) nozzles: Vec<Nozzle>,
    pub(crate) reference_nozzles: HashMap<String, ReferenceNozzle>,
    pub(crate) reference_cameras: HashMap<String, ReferenceCamera>,
    pub(crate) reference_heads: HashMap<String, ReferenceHead>,
    pub(crate) reference_actuators: HashMap<String, ReferenceActuator>,
    pub(crate) reference_drivers: HashMap<String, ReferenceDriver>,
    pub(crate) reference_axes: HashMap<String, ReferenceAxis>,
    pub(crate) job_processor: Option<ReferencePnpJobProcessor>,
    pub(crate) nozzle_tips: HashMap<String, NozzleTip>,
    pub(crate) structure: MachineStructure,
}

#[derive(Debug)]
pub struct Nozzle {
    pub id: String,
    pub compatible_tips: Vec<String>,
    pub loaded_tip: Option<String>,
    pub changer_enabled: bool,
}

/// Read-only machine structure loaded from the saved `machine.xml`.
///
/// This mirrors the component tree exposed by Java's machine setup view. It is
/// deliberately tolerant of missing attributes and unknown legacy elements so
/// existing configuration files remain readable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineStructure {
    pub class_name: Option<String>,
    pub drivers: Vec<DriverInfo>,
    pub axes: Vec<AxisInfo>,
    pub heads: Vec<HeadInfo>,
    pub cameras: Vec<CameraInfo>,
    pub actuators: Vec<ActuatorInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub communications: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AxisInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub axis_type: Option<String>,
    pub driver_id: Option<String>,
    pub letter: Option<String>,
    pub input_axis_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub nozzles: Vec<NozzleInfo>,
    pub cameras: Vec<CameraInfo>,
    pub actuators: Vec<ActuatorInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NozzleInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub loaded_tip: Option<String>,
    pub changer_enabled: bool,
    pub compatible_tips: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub looking: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActuatorInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub class_name: Option<String>,
}

impl MachineConfiguration {
    pub fn parts(&self) -> &HashMap<String, Part> {
        &self.parts
    }

    /// Compatible nozzle tip IDs by package ID, kept for existing callers.
    pub fn packages(&self) -> &HashMap<String, HashSet<String>> {
        &self.package_tips
    }

    pub fn package(&self, id: &str) -> Option<&Package> {
        self.packages.get(id)
    }

    pub fn packages_catalog(&self) -> &HashMap<String, Package> {
        &self.packages
    }

    pub fn nozzles(&self) -> &[Nozzle] {
        &self.nozzles
    }

    pub fn reference_nozzles(&self) -> &HashMap<String, ReferenceNozzle> {
        &self.reference_nozzles
    }

    pub fn reference_nozzle(&self, id: &str) -> Option<&ReferenceNozzle> {
        self.reference_nozzles.get(id)
    }

    pub fn reference_cameras(&self) -> &HashMap<String, ReferenceCamera> {
        &self.reference_cameras
    }

    pub fn reference_camera(&self, id: &str) -> Option<&ReferenceCamera> {
        self.reference_cameras.get(id)
    }

    pub fn reference_heads(&self) -> &HashMap<String, ReferenceHead> {
        &self.reference_heads
    }

    pub fn reference_head(&self, id: &str) -> Option<&ReferenceHead> {
        self.reference_heads.get(id)
    }

    pub fn reference_actuators(&self) -> &HashMap<String, ReferenceActuator> {
        &self.reference_actuators
    }

    pub fn reference_actuator(&self, id: &str) -> Option<&ReferenceActuator> {
        self.reference_actuators.get(id)
    }

    pub fn reference_drivers(&self) -> &HashMap<String, ReferenceDriver> {
        &self.reference_drivers
    }

    pub fn reference_driver(&self, id: &str) -> Option<&ReferenceDriver> {
        self.reference_drivers.get(id)
    }

    pub fn reference_axes(&self) -> &HashMap<String, ReferenceAxis> {
        &self.reference_axes
    }

    pub fn reference_axis(&self, id: &str) -> Option<&ReferenceAxis> {
        self.reference_axes.get(id)
    }

    pub fn job_processor(&self) -> Option<&ReferencePnpJobProcessor> {
        self.job_processor.as_ref()
    }

    pub fn nozzle_tips(&self) -> &HashMap<String, NozzleTip> {
        &self.nozzle_tips
    }

    pub fn nozzle_tip(&self, id: &str) -> Option<&NozzleTip> {
        self.nozzle_tips.get(id)
    }

    pub fn structure(&self) -> &MachineStructure {
        &self.structure
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.get(id)
    }

    pub fn package_tips(&self, id: &str) -> Option<&HashSet<String>> {
        self.package_tips.get(id)
    }

    pub fn nozzle(&self, id: &str) -> Option<&Nozzle> {
        self.nozzles.iter().find(|nozzle| nozzle.id == id)
    }

    /// Enabled feeder IDs grouped by part ID.
    pub fn feeder_ids(&self) -> impl Iterator<Item = (&str, &str)> {
        self.feeders.iter().flat_map(|(part_id, feeders)| {
            feeders
                .iter()
                .map(move |feeder| (part_id.as_str(), feeder.id.as_str()))
        })
    }

    /// Read the parts, packages and default head of a saved machine configuration.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self> {
        let directory = directory.as_ref();
        let parts = xml::read(&directory.join("parts.xml"), "openpnp-parts", |root| {
            let mut parts = HashMap::new();
            for entry in root.children().filter(|node| node.has_tag_name("part")) {
                let part = Part::parse(entry)?;
                let id = part.id.clone();
                ensure!(
                    parts.insert(id.clone(), part).is_none(),
                    "duplicate part ID {id:?}"
                );
            }
            Ok(parts)
        })?;
        let (packages, package_tips) = xml::read(
            &directory.join("packages.xml"),
            "openpnp-packages",
            |root| {
                let mut packages = HashMap::new();
                let mut package_tips = HashMap::new();
                for entry in root.children().filter(|node| node.has_tag_name("package")) {
                    let package = Package::parse(entry)?;
                    let id = package.id.clone();
                    let tips = package.compatible_nozzle_tip_set();
                    ensure!(
                        packages.insert(id.clone(), package).is_none(),
                        "duplicate package ID {id:?}"
                    );
                    package_tips.insert(id, tips);
                }
                Ok((packages, package_tips))
            },
        )?;

        xml::read(&directory.join("machine.xml"), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let nozzle_tips = load_nozzle_tips(machine)?;
            let (nozzles, reference_nozzles) = load_nozzles(machine, &nozzle_tips)?;
            let reference_cameras = load_reference_cameras(machine)?;
            let reference_heads = load_reference_heads(machine)?;
            let reference_actuators = load_reference_actuators(machine)?;
            let reference_drivers = load_reference_drivers(machine)?;
            let reference_axes = load_reference_axes(machine)?;
            let job_processor = load_job_processor(machine)?;
            Ok(Self {
                parts,
                packages,
                package_tips,
                feeders: feeders(machine)?,
                nozzles,
                reference_nozzles,
                reference_cameras,
                reference_heads,
                reference_actuators,
                reference_drivers,
                reference_axes,
                job_processor,
                nozzle_tips,
                structure: parse_machine_structure(machine),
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

fn load_reference_cameras(machine: Element<'_, '_>) -> Result<HashMap<String, ReferenceCamera>> {
    let mut cameras = HashMap::new();
    for camera in xml::elements(machine, "cameras") {
        let id = xml::required(camera, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "camera requires an ID");
        ensure!(!cameras.contains_key(&id), "duplicate camera ID {id:?}");
        let parsed =
            ReferenceCamera::parse(camera, None).with_context(|| format!("camera {id}"))?;
        ensure!(parsed.id == id, "camera ID changed while parsing {id:?}");
        cameras.insert(id, parsed);
    }
    for head in xml::elements(machine, "heads") {
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        for camera in xml::elements(head, "cameras") {
            let id = xml::required(camera, "id")?.trim().to_owned();
            ensure!(!id.is_empty(), "camera requires an ID");
            ensure!(!cameras.contains_key(&id), "duplicate camera ID {id:?}");
            let parsed = ReferenceCamera::parse(camera, head_id.clone())
                .with_context(|| format!("camera {id}"))?;
            ensure!(parsed.id == id, "camera ID changed while parsing {id:?}");
            cameras.insert(id, parsed);
        }
    }
    Ok(cameras)
}

fn load_reference_heads(machine: Element<'_, '_>) -> Result<HashMap<String, ReferenceHead>> {
    let mut heads = HashMap::new();
    for (index, head) in xml::elements(machine, "heads").enumerate() {
        let fallback = format!("head-{index}");
        let saved_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let parsed = ReferenceHead::parse_with_fallback_id(head, Some(&fallback))
            .with_context(|| format!("head {}", saved_id.unwrap_or(&fallback)))?;
        let id = parsed.id.clone();
        ensure!(!heads.contains_key(&id), "duplicate head ID {id:?}");
        heads.insert(id, parsed);
    }
    Ok(heads)
}

fn load_reference_actuators(
    machine: Element<'_, '_>,
) -> Result<HashMap<String, ReferenceActuator>> {
    let mut actuators = HashMap::new();
    for actuator in xml::elements(machine, "actuators") {
        let id = xml::required(actuator, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "actuator requires an ID");
        ensure!(
            !actuators.contains_key(&id),
            "ambiguous actuator ID {id:?}: duplicate actuator ID"
        );
        let parsed = ReferenceActuator::parse_with_head(actuator, None)
            .with_context(|| format!("actuator {id}"))?;
        actuators.insert(id, parsed);
    }
    for head in xml::elements(machine, "heads") {
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        for actuator in xml::elements(head, "actuators") {
            let id = xml::required(actuator, "id")?.trim().to_owned();
            ensure!(!id.is_empty(), "actuator requires an ID");
            ensure!(
                !actuators.contains_key(&id),
                "ambiguous actuator ID {id:?}: duplicate actuator ID"
            );
            let parsed = ReferenceActuator::parse_with_head(actuator, head_id.clone())
                .with_context(|| format!("actuator {id}"))?;
            actuators.insert(id, parsed);
        }
    }
    Ok(actuators)
}

fn load_reference_drivers(machine: Element<'_, '_>) -> Result<HashMap<String, ReferenceDriver>> {
    let mut drivers = HashMap::new();
    for (index, driver) in group_items(machine, "drivers", "driver")
        .into_iter()
        .enumerate()
    {
        let fallback = format!("driver-{index}");
        let parsed = ReferenceDriver::parse(driver, Some(&fallback))
            .with_context(|| format!("driver {fallback}"))?;
        let id = parsed.id.clone();
        ensure!(!drivers.contains_key(&id), "duplicate driver ID {id:?}");
        drivers.insert(id, parsed);
    }
    for axis in group_items(machine, "axes", "axis") {
        let Some(driver_id) = optional_attr(axis, "driver-id") else {
            continue;
        };
        let Some(driver) = drivers.get_mut(&driver_id) else {
            continue;
        };
        let id = xml::required(axis, "id")?.trim().to_owned();
        ensure!(!id.is_empty(), "axis requires an ID");
        if !driver.bound_axis_ids.contains(&id) {
            driver.bound_axis_ids.push(id);
        }
    }
    Ok(drivers)
}

fn load_reference_axes(machine: Element<'_, '_>) -> Result<HashMap<String, ReferenceAxis>> {
    let mut axes = HashMap::new();
    for (index, axis) in group_items(machine, "axes", "axis").into_iter().enumerate() {
        let id = axis
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let parsed = ReferenceAxis::parse(axis)
            .with_context(|| format!("axis {}", id.as_deref().unwrap_or(&index.to_string())))?;
        let id = parsed.id.clone();
        ensure!(!axes.contains_key(&id), "duplicate axis ID {id:?}");
        axes.insert(id, parsed);
    }
    Ok(axes)
}

fn load_job_processor(machine: Element<'_, '_>) -> Result<Option<ReferencePnpJobProcessor>> {
    let mut entries = machine
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("pnp-job-processor"));
    let entry = entries.next();
    ensure!(
        entries.next().is_none(),
        "duplicate pnp-job-processor element"
    );
    entry
        .map(|node| ReferencePnpJobProcessor::parse(node).context("pnp job processor"))
        .transpose()
}

fn load_nozzle_tips(machine: Element<'_, '_>) -> Result<HashMap<String, NozzleTip>> {
    let mut tips = HashMap::new();
    for group in machine
        .children()
        .filter(|node| node.has_tag_name("nozzle-tips"))
    {
        for tip in group.children().filter(|node| node.is_element()) {
            let id = xml::required(tip, "id")?.trim().to_owned();
            ensure!(!tips.contains_key(&id), "duplicate nozzle tip ID {id:?}");
            let parsed = NozzleTip::parse(tip).with_context(|| format!("nozzle tip {id}"))?;
            ensure!(
                parsed.id == id,
                "nozzle tip ID changed while parsing {id:?}"
            );
            tips.insert(id, parsed);
        }
    }
    Ok(tips)
}

fn load_nozzles(
    machine: Element<'_, '_>,
    nozzle_tips: &HashMap<String, NozzleTip>,
) -> Result<(Vec<Nozzle>, HashMap<String, ReferenceNozzle>)> {
    let mut nozzle_ids = HashSet::new();
    let mut reference_nozzles = HashMap::new();
    let mut loaded = HashSet::new();
    let mut reserved = HashSet::new();
    let mut nozzles = Vec::new();
    // Java plans with the first head. A tip on any other head is unavailable
    // to its changer for the entire job.
    for (index, head) in xml::elements(machine, "heads").enumerate() {
        let head_id = head
            .attribute("id")
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        for element in xml::elements(head, "nozzles") {
            let id = xml::required(element, "id")?;
            ensure!(
                nozzle_ids.insert(id.to_owned()),
                "duplicate nozzle ID {id:?}"
            );
            let model = ReferenceNozzle::parse_for_head(element, head_id.clone())
                .with_context(|| format!("nozzle {id}"))?;
            let loaded_tip = model.current_nozzle_tip_id.clone();
            if let Some(tip) = loaded_tip.as_deref() {
                ensure!(
                    nozzle_tips.contains_key(tip),
                    "nozzle {id} has unknown loaded tip {tip:?}"
                );
                ensure!(
                    loaded.insert(tip.to_owned()),
                    "tip {tip:?} is loaded on multiple nozzles"
                );
                if index != 0 {
                    reserved.insert(tip.to_owned());
                }
            }
            if index == 0 {
                nozzles.push(Nozzle {
                    id: id.into(),
                    compatible_tips: model.compatible_nozzle_tip_ids.clone(),
                    loaded_tip,
                    changer_enabled: model.changer_enabled,
                });
            }
            ensure!(
                reference_nozzles.insert(id.to_owned(), model).is_none(),
                "duplicate nozzle ID {id:?}"
            );
        }
    }
    for nozzle in &mut nozzles {
        nozzle.compatible_tips.retain(|tip| {
            nozzle_tips.contains_key(tip.as_str()) && !reserved.contains(tip.as_str())
        });
    }
    Ok((nozzles, reference_nozzles))
}

fn parse_machine_structure(machine: Element<'_, '_>) -> MachineStructure {
    MachineStructure {
        class_name: optional_attr(machine, "class"),
        drivers: group_items(machine, "drivers", "driver")
            .into_iter()
            .map(|driver| DriverInfo {
                id: optional_attr(driver, "id"),
                name: optional_attr(driver, "name"),
                class_name: optional_attr(driver, "class"),
                communications: optional_attr(driver, "communications"),
            })
            .collect(),
        axes: group_items(machine, "axes", "axis")
            .into_iter()
            .map(|axis| AxisInfo {
                id: optional_attr(axis, "id"),
                name: optional_attr(axis, "name"),
                class_name: optional_attr(axis, "class"),
                axis_type: optional_attr(axis, "type"),
                driver_id: optional_attr(axis, "driver-id"),
                letter: optional_attr(axis, "letter"),
                input_axis_id: optional_attr(axis, "input-axis-id"),
            })
            .collect(),
        heads: group_items(machine, "heads", "head")
            .into_iter()
            .map(|head| HeadInfo {
                id: optional_attr(head, "id"),
                name: optional_attr(head, "name"),
                class_name: optional_attr(head, "class"),
                nozzles: group_items(head, "nozzles", "nozzle")
                    .into_iter()
                    .map(|nozzle| NozzleInfo {
                        id: optional_attr(nozzle, "id"),
                        name: optional_attr(nozzle, "name"),
                        class_name: optional_attr(nozzle, "class"),
                        loaded_tip: optional_attr(nozzle, "current-nozzle-tip-id"),
                        changer_enabled: xml::bool_attr(nozzle, "changer-enabled", false)
                            .unwrap_or(false),
                        compatible_tips: text_list(nozzle, "compatible-nozzle-tip-ids"),
                    })
                    .collect(),
                cameras: parse_cameras(head),
                actuators: parse_actuators(head),
            })
            .collect(),
        cameras: parse_cameras(machine),
        actuators: parse_actuators(machine),
    }
}

fn parse_cameras(parent: Element<'_, '_>) -> Vec<CameraInfo> {
    group_items(parent, "cameras", "camera")
        .into_iter()
        .map(|camera| CameraInfo {
            id: optional_attr(camera, "id"),
            name: optional_attr(camera, "name"),
            class_name: optional_attr(camera, "class"),
            looking: optional_attr(camera, "looking"),
            width: camera
                .attribute("width")
                .and_then(|value| value.trim().parse::<u32>().ok()),
            height: camera
                .attribute("height")
                .and_then(|value| value.trim().parse::<u32>().ok()),
        })
        .collect()
}

fn parse_actuators(parent: Element<'_, '_>) -> Vec<ActuatorInfo> {
    group_items(parent, "actuators", "actuator")
        .into_iter()
        .map(|actuator| ActuatorInfo {
            id: optional_attr(actuator, "id"),
            name: optional_attr(actuator, "name"),
            class_name: optional_attr(actuator, "class"),
        })
        .collect()
}

fn group_items<'a, 'input>(
    parent: Element<'a, 'input>,
    wrapper: &str,
    item: &str,
) -> Vec<Element<'a, 'input>> {
    let mut items = Vec::new();
    for group in parent.children().filter(|node| node.has_tag_name(wrapper)) {
        items.extend(
            group
                .children()
                .filter(|node| node.is_element() && node.has_tag_name(item)),
        );
    }
    items.extend(
        parent
            .children()
            .filter(|node| node.is_element() && node.has_tag_name(item)),
    );
    items
}

fn text_list(parent: Element<'_, '_>, wrapper: &str) -> Vec<String> {
    xml::elements(parent, wrapper)
        .filter_map(|item| item.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn optional_attr(node: Element<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
