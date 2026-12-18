//! Load OpenPnP job, board and panel files and calculate nominal machine positions.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::geometry::{Frame, Pose, Side};
use crate::xml::{self, Element};

mod files;
pub use files::{
    JobMount, MountKind, PlacementStateChange, create_job, update_placement_xml, write_edited_job,
    write_simulated_job,
};
#[cfg(feature = "controller")]
pub(crate) use files::{update_placement_snapshot, write_new_job};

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
    #[cfg(feature = "controller")]
    #[serde(skip)]
    pub(crate) source: Option<std::sync::Arc<JobSource>>,
    /// This file contains offline placement results, not verified machine state.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub simulated: bool,
    pub board_count: usize,
    pub panel_count: usize,
    pub boards: Vec<BoardInstance>,
    pub placements: Vec<PlacementTarget>,
    pub fiducials: Vec<FiducialTarget>,
}

#[cfg(feature = "controller")]
#[derive(Debug)]
pub(crate) struct JobSource {
    pub path: PathBuf,
    pub xml: String,
    pub dependencies: HashMap<PathBuf, String>,
}

#[cfg(feature = "controller")]
impl JobSource {
    pub fn ensure_dependencies_unchanged(&self) -> Result<()> {
        for (path, xml) in &self.dependencies {
            let current = std::fs::read_to_string(path)
                .with_context(|| format!("checking job dependency {}", path.display()))?;
            ensure!(
                current == *xml,
                "job dependency changed since the live plan was loaded: {}",
                path.display()
            );
        }
        Ok(())
    }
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
    #[cfg(feature = "controller")]
    let source_path = path
        .canonicalize()
        .with_context(|| format!("resolving {}", path.display()))?;
    let source =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let (job, simulated) = xml::parse_source(path, &source, "openpnp-job", |root| {
        Ok((
            JobDefinition::parse(root)?,
            files::is_simulated(root.document()),
        ))
    })?;
    #[cfg(feature = "controller")]
    let mut dependencies = HashMap::new();
    #[cfg(feature = "controller")]
    let mut plan = build_plan_tracking(path, job, Some(&mut dependencies))?;
    #[cfg(not(feature = "controller"))]
    let mut plan = build_plan(path, job)?;
    plan.simulated = simulated;
    #[cfg(feature = "controller")]
    {
        plan.source = Some(std::sync::Arc::new(JobSource {
            path: source_path,
            xml: source,
            dependencies,
        }));
    }
    Ok(plan)
}

fn build_plan(path: &Path, job: JobDefinition) -> Result<JobPlan> {
    build_plan_tracking(path, job, None)
}

fn build_plan_tracking(
    path: &Path,
    job: JobDefinition,
    dependencies: Option<&mut HashMap<PathBuf, String>>,
) -> Result<JobPlan> {
    let mut builder = PlanBuilder {
        job_directory: directory(path),
        dependencies,
        boards: HashMap::new(),
        panels_in_progress: HashSet::new(),
        targets: Targets {
            enabled: job.enabled,
            placed: job.placed,
            ..Targets::default()
        },
    };

    if let Some(array) = job.legacy_array {
        builder.walk_legacy_array(array, &job.children, path)?;
    } else {
        builder.walk(&job.children, &Scope::ROOT, path)?;
        if let Some((placements, pseudo)) = job.root_placements {
            builder
                .targets
                .add(&Scope::ROOT, &placements, HolderKind::Panel)?;
            builder.targets.add_pseudo(&Scope::ROOT, &pseudo);
        }
    }
    Ok(builder.targets.plan)
}

struct JobDefinition {
    children: Vec<Instance>,
    legacy_array: Option<LegacyArray>,
    root_placements: Option<(Placements, Vec<String>)>,
    enabled: HashMap<String, bool>,
    placed: HashMap<String, bool>,
}

impl JobDefinition {
    fn parse(root: Element<'_, '_>) -> Result<Self> {
        let mut arrays = xml::elements(root, "panels");
        let legacy_array = arrays.next().map(LegacyArray::parse).transpose()?;
        ensure!(
            arrays.next().is_none(),
            "legacy jobs support one array panel"
        );
        let first = xml::elements(root, "board-locations").next();
        let bottom = first.map(xml::side).transpose()? == Some(Side::Bottom);
        let mut placed = xml::bool_map(root, "placed-status-map")?;
        let root_panel = xml::child(root, "root-panel");
        let children = if let Some(panel) = root_panel {
            ensure!(
                first.is_none() && legacy_array.is_none(),
                "job contains both root-panel and legacy board-locations or panels"
            );
            parse_children(panel)?
        } else {
            xml::elements(root, "board-locations")
                .enumerate()
                .map(|(index, element)| {
                    let mut instance = Instance::parse(element)?;
                    instance.id = if let Some(array) = &legacy_array {
                        array.board_id(index, bottom)
                    } else {
                        format!("Brd{}", index + 1)
                    };
                    let status_holder = if legacy_array.is_some() {
                        format!("Pnl1{ID_SEPARATOR}{}", instance.id)
                    } else {
                        instance.id.clone()
                    };
                    for (id, value) in xml::bool_map(element, "placed")? {
                        placed.insert(format!("{status_holder}{ID_SEPARATOR}{id}"), value);
                    }
                    Ok(instance)
                })
                .collect::<Result<_>>()?
        };
        Ok(Self {
            children,
            legacy_array,
            root_placements: root_panel.map(parse_panel_placements).transpose()?,
            enabled: xml::bool_map(root, "enabled-state-map")?,
            placed,
        })
    }
}

fn parse_panel_placements(root: Element<'_, '_>) -> Result<(Placements, Vec<String>)> {
    let mut ids = HashSet::new();
    let pseudo = xml::elements(root, "pseudo-placement-ids")
        .map(|entry| {
            let id = entry.text().context("missing pseudo-placement ID")?;
            ensure!(
                id.contains(ID_SEPARATOR) && ids.insert(id),
                "invalid or duplicate pseudo-placement ID {id:?}"
            );
            Ok(id.to_owned())
        })
        .collect::<Result<_>>()?;
    Ok((Placements::parse_panel(root)?, pseudo))
}

struct LegacyArray {
    rows: usize,
    columns: usize,
    x_gap_mm: f64,
    y_gap_mm: f64,
    placements: Placements,
}

impl LegacyArray {
    fn parse(panel: Element<'_, '_>) -> Result<Self> {
        ensure!(
            panel.has_tag_name("panel"),
            "expected <panel> in legacy <panels>"
        );
        let dimension = |name| -> Result<usize> {
            let count = xml::child(panel, name)
                .and_then(|node| node.text())
                .unwrap_or("1")
                .trim()
                .parse::<usize>()
                .with_context(|| format!("invalid legacy panel {name}"))?;
            ensure!(count > 0, "legacy panel {name} must be positive");
            Ok(count)
        };
        Ok(Self {
            rows: dimension("rows")?,
            columns: dimension("columns")?,
            x_gap_mm: xml::length_mm(panel, "x-gap")?,
            y_gap_mm: xml::length_mm(panel, "y-gap")?,
            placements: Placements::parse_panel(panel)?,
        })
    }

    fn board_id(&self, index: usize, bottom: bool) -> String {
        let row = index / self.columns;
        let mut column = index % self.columns;
        if bottom {
            column = self.columns - 1 - column;
        }
        format!("Brd[{},{}]", row + 1, column + 1)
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
    fn parse_board(root: Element<'_, '_>) -> Result<Self> {
        Self::parse(root, &["placements"])
    }

    fn parse_panel(root: Element<'_, '_>) -> Result<Self> {
        Self::parse(root, &["placements", "fiducials"])
    }

    fn parse(root: Element<'_, '_>, lists: &[&str]) -> Result<Self> {
        let mut entries = Vec::new();
        let mut ids = HashSet::new();
        for element in lists.iter().flat_map(|list| xml::elements(root, list)) {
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
    dependencies: Option<&'a mut HashMap<PathBuf, String>>,
    boards: HashMap<PathBuf, Placements>,
    panels_in_progress: HashSet<PathBuf>,
    targets: Targets,
}

impl PlanBuilder<'_> {
    fn read_dependency<T>(
        dependencies: Option<&mut HashMap<PathBuf, String>>,
        path: &Path,
        root: &str,
        parse: impl FnOnce(Element<'_, '_>) -> Result<T>,
    ) -> Result<T> {
        let Some(dependencies) = dependencies else {
            return xml::read(path, root, parse);
        };
        let path = std::path::absolute(path)?;
        let source = match dependencies.entry(path.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let source = std::fs::read_to_string(entry.key())
                    .with_context(|| format!("reading {}", entry.key().display()))?;
                entry.insert(source)
            }
        };
        xml::parse_source(&path, source, root, parse)
    }

    fn walk(&mut self, children: &[Instance], parent: &Scope, source: &Path) -> Result<()> {
        for instance in children {
            let id = parent.id_for(&instance.id);
            let enabled = self.targets.enabled(&id, instance.enabled);
            let path = self
                .resolve(&instance.file, source)
                .with_context(|| format!("resolving {id} from {}", source.display()))?;
            match instance.kind {
                HolderKind::Board => {
                    let placements = match self.boards.entry(path) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let board = Self::read_dependency(
                                self.dependencies.as_deref_mut(),
                                entry.key(),
                                "openpnp-board",
                                Placements::parse_board,
                            )?;
                            entry.insert(board)
                        }
                    };
                    let scope = parent.child(instance, id, placements.width_mm, enabled);
                    self.targets.plan.board_count += 1;
                    let width = placements.width_mm;
                    let height = placements.height_mm;
                    self.targets.plan.boards.push(BoardInstance {
                        id: scope.id.clone(),
                        side: scope.frame.side,
                        enabled: scope.enabled,
                        corners_mm: [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]]
                            .map(|[x, y]| scope.frame.point(x, y)),
                    });
                    self.targets.add(&scope, placements, HolderKind::Board)?;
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
                    let ((placements, pseudo), children) = Self::read_dependency(
                        self.dependencies.as_deref_mut(),
                        &path,
                        "openpnp-panel",
                        |root| Ok((parse_panel_placements(root)?, parse_children(root)?)),
                    )?;
                    let scope = parent.child(instance, id, placements.width_mm, enabled);
                    self.targets.plan.panel_count += 1;
                    self.targets.add(&scope, &placements, HolderKind::Panel)?;
                    self.walk(&children, &scope, &path)?;
                    self.targets.add_pseudo(&scope, &pseudo);
                    self.panels_in_progress.remove(&canonical);
                }
            }
        }
        Ok(())
    }

    fn walk_legacy_array(
        &mut self,
        mut array: LegacyArray,
        boards: &[Instance],
        source: &Path,
    ) -> Result<()> {
        ensure!(
            array.rows.checked_mul(array.columns) == Some(boards.len()),
            "legacy panel dimensions do not match its saved board locations"
        );
        let root = &boards[0];
        let path = self.resolve(&root.file, source)?;
        let definition = Self::read_dependency(
            self.dependencies.as_deref_mut(),
            &path,
            "openpnp-board",
            Placements::parse_board,
        )?;
        let step_x = definition.width_mm + array.x_gap_mm;
        let step_y = definition.height_mm + array.y_gap_mm;
        let panel_width = step_x * array.columns as f64 - array.x_gap_mm;
        ensure!(
            [step_x, step_y, panel_width].iter().all(|n| n.is_finite()),
            "legacy panel dimensions overflow"
        );

        self.boards.insert(path, definition);
        if root.side == Side::Bottom {
            for mark in &mut array.placements.entries {
                mark.pose.x_mm = panel_width - mark.pose.x_mm;
                mark.side = Side::Bottom;
            }
        }
        let id = String::from("Pnl1");
        let enabled = self.targets.enabled(&id, true);
        let scope = Scope::ROOT.child(root, id, panel_width, enabled);
        self.targets.plan.panel_count += 1;
        self.targets
            .add(&scope, &array.placements, HolderKind::Panel)?;

        let mut children = Vec::with_capacity(boards.len());
        for (index, board) in boards.iter().enumerate() {
            let row = index / array.columns;
            let col = index % array.columns;
            let col = if root.side == Side::Bottom {
                array.columns - 1 - col
            } else {
                col
            };
            children.push(Instance {
                kind: HolderKind::Board,
                id: board.id.clone(),
                file: root.file.clone(),
                pose: Pose {
                    x_mm: col as f64 * step_x,
                    y_mm: row as f64 * step_y,
                    ..Pose::default()
                },
                side: Side::Top,
                enabled: board.enabled,
            });
        }
        if root.side == Side::Bottom {
            for row in children.chunks_exact_mut(array.columns) {
                row.reverse();
            }
        }
        self.walk(&children, &scope, source)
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

#[derive(Default)]
struct Targets {
    enabled: HashMap<String, bool>,
    placed: HashMap<String, bool>,
    fiducials_by_id: HashMap<String, FiducialTarget>,
    plan: JobPlan,
}

impl Targets {
    fn enabled(&self, id: &str, default: bool) -> bool {
        self.enabled.get(id).copied().unwrap_or(default)
    }

    fn add(&mut self, scope: &Scope, placements: &Placements, kind: HolderKind) -> Result<()> {
        for entry in &placements.entries {
            if entry.side != scope.frame.side {
                continue;
            }
            let id = scope.id_for(&entry.id);
            let enabled = scope.enabled && self.enabled(&id, entry.enabled);
            let pose = scope.frame.placement(entry.pose);
            ensure!(
                [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                    .iter()
                    .all(|value| value.is_finite()),
                "non-finite machine coordinates for {id}"
            );
            if entry.fiducial {
                let target = FiducialTarget {
                    holder_id: scope.id.clone(),
                    fiducial_id: entry.id.clone(),
                    part_id: entry.part_id.clone(),
                    side: entry.side,
                    frame_rotation_deg: scope.frame.rotation_deg(),
                    pose,
                };
                if enabled {
                    self.plan.fiducials.push(target.clone());
                }
                self.fiducials_by_id.insert(id, target);
            } else if matches!(kind, HolderKind::Board) {
                self.plan.placements.push(PlacementTarget {
                    board_id: scope.id.clone(),
                    placement_id: entry.id.clone(),
                    part_id: entry.part_id.clone(),
                    side: entry.side,
                    enabled,
                    already_placed: self.placed.get(&id).copied().unwrap_or(false),
                    rank: entry.rank,
                    frame_rotation_deg: scope.frame.rotation_deg(),
                    pose,
                });
            }
        }
        Ok(())
    }

    fn add_pseudo(&mut self, scope: &Scope, relative_ids: &[String]) {
        let parent_pose = scope.frame.placement(Pose::default());
        for relative_id in relative_ids {
            let id = scope.id_for(relative_id);
            let Some(source) = self.fiducials_by_id.get(&id) else {
                // Inactive-side fiducials and references to ordinary placements
                // have no fiducial geometry on this face.
                continue;
            };
            let mut pseudo = source.clone();
            pseudo.holder_id = scope.id.clone();
            pseudo.fiducial_id = relative_id.clone();
            pseudo.side = scope.frame.side;
            pseudo.pose.z_mm = parent_pose.z_mm;
            pseudo.frame_rotation_deg = parent_pose.rotation_deg;
            if scope.enabled {
                self.plan.fiducials.push(pseudo);
            }
        }
    }
}
