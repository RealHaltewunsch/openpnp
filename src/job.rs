//! Load OpenPnP job, board and panel files and calculate nominal machine positions.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::geometry::{Frame, Pose, Side};
use crate::xml::{self, Element};

pub(crate) const ID_SEPARATOR: &str = "⇒";

#[derive(Clone, Debug, Serialize)]
pub struct PlacementTarget {
    pub board_id: String,
    pub placement_id: String,
    pub part_id: Option<String>,
    pub side: Side,
    pub enabled: bool,
    pub already_placed: bool,
    pub rank: i32,
    #[serde(skip)]
    pub(crate) frame_rotation_deg: f64,
    #[serde(flatten)]
    pub pose: Pose,
}

#[derive(Clone, Debug, Serialize)]
pub struct FiducialTarget {
    pub holder_id: String,
    pub fiducial_id: String,
    pub part_id: Option<String>,
    pub side: Side,
    #[serde(skip)]
    pub(crate) frame_rotation_deg: f64,
    #[serde(flatten)]
    pub pose: Pose,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct JobPlan {
    pub board_count: usize,
    pub panel_count: usize,
    pub boards: Vec<BoardInstance>,
    pub placements: Vec<PlacementTarget>,
    pub fiducials: Vec<FiducialTarget>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardInstance {
    pub id: String,
    pub side: Side,
    pub enabled: bool,
    pub corners_mm: [[f64; 2]; 4],
}

impl JobPlan {
    pub fn pending(&self) -> impl Iterator<Item = &PlacementTarget> {
        self.placements
            .iter()
            .filter(|target| target.enabled && !target.already_placed)
    }
}

/// Read project files without modifying them. Returned poses use nominal job coordinates.
pub fn load_job(path: impl AsRef<Path>) -> Result<JobPlan> {
    let path = path.as_ref();
    let job = xml::read(path, "openpnp-job", JobDefinition::parse)?;
    let mut builder = PlanBuilder {
        job_directory: directory(path),
        enabled: job.enabled,
        placed: job.placed,
        boards: HashMap::new(),
        panels_in_progress: HashSet::new(),
        plan: JobPlan::default(),
    };

    builder.walk(&job.children, &Scope::ROOT, path)?;
    Ok(builder.plan)
}

struct JobDefinition {
    children: Vec<Instance>,
    enabled: HashMap<String, bool>,
    placed: HashMap<String, bool>,
}

impl JobDefinition {
    fn parse(root: Element<'_, '_>) -> Result<Self> {
        ensure!(
            xml::elements(root, "panels").next().is_none(),
            "legacy array panelization needs conversion to an OpenPnP 2.0 job"
        );
        let mut placed = xml::bool_map(root, "placed-status-map")?;
        let children = if let Some(panel) = xml::child(root, "root-panel") {
            ensure!(
                xml::elements(root, "board-locations").next().is_none(),
                "job contains both root-panel and legacy board-locations"
            );
            parse_children(panel)?
        } else {
            xml::elements(root, "board-locations")
                .enumerate()
                .map(|(index, element)| {
                    let mut instance = Instance::parse(element)?;
                    instance.id = format!("Brd{}", index + 1);
                    for (id, value) in xml::bool_map(element, "placed")? {
                        placed.insert(format!("{}{ID_SEPARATOR}{id}", instance.id), value);
                    }
                    Ok(instance)
                })
                .collect::<Result<_>>()?
        };
        Ok(Self {
            children,
            enabled: xml::bool_map(root, "enabled-state-map")?,
            placed,
        })
    }
}

#[derive(Clone, Copy)]
enum HolderKind {
    Board,
    Panel,
}

struct Instance {
    kind: HolderKind,
    id: String,
    file: PathBuf,
    pose: Pose,
    side: Side,
    enabled: bool,
}

impl Instance {
    fn parse(element: Element<'_, '_>) -> Result<Self> {
        let kind = match (element.tag_name().name(), element.attribute("class")) {
            ("board-location", _) | ("object", Some("org.openpnp.model.BoardLocation")) => {
                HolderKind::Board
            }
            ("panel-location", _) | ("object", Some("org.openpnp.model.PanelLocation")) => {
                HolderKind::Panel
            }
            (name, class) => bail!("unsupported child element <{name}> with class {class:?}"),
        };
        let file = element
            .attribute("board-file")
            .filter(|_| matches!(kind, HolderKind::Board))
            .or_else(|| element.attribute("file-name"))
            .filter(|file| !file.trim().is_empty())
            .context("board or panel location needs a file name")?;
        let enabled = match element.attribute("enabled") {
            Some(legacy) => xml::boolean(legacy)?,
            None => xml::bool_attr(element, "locally-enabled", true)?,
        };
        Ok(Self {
            kind,
            id: element.attribute("id").unwrap_or_default().to_owned(),
            file: file.into(),
            pose: xml::location(element, "location")?,
            side: xml::side(element)?,
            enabled,
        })
    }
}

fn parse_children(parent: Element<'_, '_>) -> Result<Vec<Instance>> {
    let children = xml::elements(parent, "children")
        .map(Instance::parse)
        .collect::<Result<Vec<_>>>()?;
    let mut ids = HashSet::new();
    for child in &children {
        ensure!(
            !child.id.is_empty() && !child.id.contains(ID_SEPARATOR) && ids.insert(&child.id),
            "missing or ambiguous child location ID {:?}",
            child.id
        );
    }
    Ok(children)
}

struct Placements {
    width_mm: f64,
    height_mm: f64,
    entries: Vec<Placement>,
}

impl Placements {
    fn parse(root: Element<'_, '_>) -> Result<Self> {
        let mut entries = Vec::new();
        let mut ids = HashSet::new();
        for element in xml::elements(root, "placements") {
            ensure!(element.has_tag_name("placement"), "expected <placement>");
            let id = xml::required(element, "id")?;
            let side = xml::side(element)?;
            ensure!(
                !id.contains(ID_SEPARATOR) && ids.insert((id, side)),
                "ambiguous placement ID {id:?} on {side:?}"
            );
            let enabled = xml::bool_attr(element, "enabled", true)?;
            let (fiducial, enabled) = match element.attribute("type") {
                Some("Fiducial") => (true, enabled),
                Some("Placement" | "Place") | None => (false, enabled),
                Some("Ignore") => (false, false),
                Some(kind) => bail!("unsupported placement type {kind:?} for {id}"),
            };
            let rank = element
                .attribute("rank")
                .unwrap_or("0")
                .parse::<i32>()
                .with_context(|| format!("invalid rank for {id}"))?;
            entries.push(Placement {
                id: id.into(),
                part_id: element
                    .attribute("part-id")
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
                pose: xml::location(element, "location")?,
                side,
                enabled,
                fiducial,
                rank,
            });
        }
        let dimensions = xml::location(root, "dimensions")?;
        Ok(Self {
            width_mm: dimensions.x_mm,
            height_mm: dimensions.y_mm,
            entries,
        })
    }
}

struct Placement {
    id: String,
    part_id: Option<String>,
    pose: Pose,
    side: Side,
    enabled: bool,
    fiducial: bool,
    rank: i32,
}

struct Scope {
    id: String,
    frame: Frame,
    enabled: bool,
}

impl Scope {
    const ROOT: Self = Self {
        id: String::new(),
        frame: Frame::IDENTITY,
        enabled: true,
    };

    fn id_for(&self, id: &str) -> String {
        if self.id.is_empty() {
            id.to_owned()
        } else {
            format!("{}{ID_SEPARATOR}{id}", self.id)
        }
    }

    fn child(&self, instance: &Instance, id: String, width_mm: f64, enabled: bool) -> Self {
        Self {
            id,
            frame: self.frame.child(instance.pose, instance.side, width_mm),
            enabled: self.enabled && enabled,
        }
    }
}

struct PlanBuilder<'a> {
    job_directory: &'a Path,
    enabled: HashMap<String, bool>,
    placed: HashMap<String, bool>,
    boards: HashMap<PathBuf, Placements>,
    panels_in_progress: HashSet<PathBuf>,
    plan: JobPlan,
}

impl PlanBuilder<'_> {
    fn walk(&mut self, children: &[Instance], parent: &Scope, source: &Path) -> Result<()> {
        for instance in children {
            let id = parent.id_for(&instance.id);
            let enabled = override_enabled(&self.enabled, &id, instance.enabled);
            let path = self
                .resolve(&instance.file, source)
                .with_context(|| format!("resolving {id} from {}", source.display()))?;
            match instance.kind {
                HolderKind::Board => {
                    let placements = match self.boards.entry(path) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let board = xml::read(entry.key(), "openpnp-board", Placements::parse)?;
                            entry.insert(board)
                        }
                    };
                    let scope = parent.child(instance, id, placements.width_mm, enabled);
                    self.plan.board_count += 1;
                    let width = placements.width_mm;
                    let height = placements.height_mm;
                    self.plan.boards.push(BoardInstance {
                        id: scope.id.clone(),
                        side: scope.frame.side,
                        enabled: scope.enabled,
                        corners_mm: [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]]
                            .map(|[x, y]| scope.frame.point(x, y)),
                    });
                    add_targets(
                        &mut self.plan,
                        &scope,
                        placements,
                        true,
                        &self.enabled,
                        &self.placed,
                    )?;
                }
                HolderKind::Panel => {
                    let canonical = path
                        .canonicalize()
                        .with_context(|| format!("resolving panel {}", path.display()))?;
                    ensure!(
                        self.panels_in_progress.insert(canonical.clone()),
                        "cyclic panel reference at {id} ({})",
                        path.display()
                    );
                    ensure!(
                        self.panels_in_progress.len() <= 128,
                        "panel nesting exceeds 128 levels at {id}"
                    );
                    let (placements, children) = xml::read(&path, "openpnp-panel", |root| {
                        Ok((Placements::parse(root)?, parse_children(root)?))
                    })?;
                    let scope = parent.child(instance, id, placements.width_mm, enabled);
                    self.plan.panel_count += 1;
                    add_targets(
                        &mut self.plan,
                        &scope,
                        &placements,
                        false,
                        &self.enabled,
                        &self.placed,
                    )?;
                    self.walk(&children, &scope, &path)?;
                    self.panels_in_progress.remove(&canonical);
                }
            }
        }
        Ok(())
    }

    fn resolve(&self, file: &Path, source: &Path) -> Result<PathBuf> {
        // Match OpenPnP's precedence: working directory, parent panel, then job directory.
        let candidates = [
            file.to_path_buf(),
            directory(source).join(file),
            self.job_directory.join(file),
        ];
        for candidate in candidates {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        bail!("referenced file {} was not found", file.display())
    }
}

fn directory(path: &Path) -> &Path {
    path.parent().unwrap_or_else(|| Path::new(""))
}

fn override_enabled(states: &HashMap<String, bool>, id: &str, default: bool) -> bool {
    states.get(id).copied().unwrap_or(default)
}

fn add_targets(
    plan: &mut JobPlan,
    scope: &Scope,
    placements: &Placements,
    is_board: bool,
    enabled_overrides: &HashMap<String, bool>,
    placed_status: &HashMap<String, bool>,
) -> Result<()> {
    for entry in &placements.entries {
        if entry.side != scope.frame.side {
            continue;
        }
        let id = scope.id_for(&entry.id);
        let enabled = scope.enabled && override_enabled(enabled_overrides, &id, entry.enabled);
        let pose = scope.frame.placement(entry.pose);
        ensure!(
            [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                .iter()
                .all(|value| value.is_finite()),
            "non-finite machine coordinates for {id}"
        );
        if entry.fiducial && enabled {
            plan.fiducials.push(FiducialTarget {
                holder_id: scope.id.clone(),
                fiducial_id: entry.id.clone(),
                part_id: entry.part_id.clone(),
                side: entry.side,
                frame_rotation_deg: scope.frame.rotation_deg(),
                pose,
            });
        } else if !entry.fiducial && is_board {
            plan.placements.push(PlacementTarget {
                board_id: scope.id.clone(),
                placement_id: entry.id.clone(),
                part_id: entry.part_id.clone(),
                side: entry.side,
                enabled,
                already_placed: placed_status.get(&id).copied().unwrap_or(false),
                rank: entry.rank,
                frame_rotation_deg: scope.frame.rotation_deg(),
                pose,
            });
        }
    }
    Ok(())
}
