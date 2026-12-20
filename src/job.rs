//! Load OpenPnP job, board and panel files and calculate nominal machine positions.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::geometry::{Frame, Pose, Side};
use crate::model::{
    Board, ErrorHandling, HolderKind as ModelHolderKind, HolderLocation, Job, JobErrorHandling,
    LegacyJobLocation, LengthUnit, Location, Panel, Placement,
};
use crate::xml::{self, Element};

mod files;
pub use files::{
    JobMount, MountKind, PlacementStateChange, create_job, update_placement_xml, write_edited_job,
    write_simulated_job,
};
#[cfg(feature = "controller")]
pub(crate) use files::{update_placement_snapshot, write_new_job};

pub(crate) use crate::model::ID_SEPARATOR;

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
    /// Job-wide error handling from the saved job model.
    #[serde(skip)]
    pub error_handling: JobErrorHandling,
    /// Per-placement error-handling overrides keyed by the composite job ID.
    #[serde(skip)]
    placement_error_handling: HashMap<String, ErrorHandling>,
}

#[cfg(feature = "controller")]
#[derive(Debug)]
pub(crate) struct JobSource {
    pub path: PathBuf,
    pub xml: String,
    pub dependencies: HashMap<PathBuf, String>,
}

#[cfg(feature = "controller")]
pub(crate) fn check_job_dependencies(dependencies: &HashMap<PathBuf, String>) -> Result<()> {
    for (path, xml) in dependencies {
        let current = std::fs::read_to_string(path)
            .with_context(|| format!("checking job dependency {}", path.display()))?;
        ensure!(
            current == *xml,
            "job dependency changed: {}",
            path.display()
        );
    }
    Ok(())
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

    /// Resolve a placement's effective error handling like Java's
    /// `Placement.getEffectiveErrorHandling(Job)`.
    pub fn effective_error_handling(&self, board_id: &str, placement_id: &str) -> ErrorHandling {
        let key = format!("{board_id}{ID_SEPARATOR}{placement_id}");
        match self
            .placement_error_handling
            .get(&key)
            .copied()
            .unwrap_or_default()
        {
            ErrorHandling::Default => match self.error_handling {
                JobErrorHandling::Defer => ErrorHandling::Defer,
                JobErrorHandling::Alert => ErrorHandling::Alert,
            },
            override_value => override_value,
        }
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
        Ok((Job::parse_root(root)?, files::is_simulated(root.document())))
    })?;
    #[cfg(feature = "controller")]
    let mut dependencies = HashMap::new();
    #[cfg(feature = "controller")]
    let mut plan = build_plan_tracking(path, &job, Some(&mut dependencies))?;
    #[cfg(not(feature = "controller"))]
    let mut plan = build_plan(path, &job)?;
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

fn build_plan(path: &Path, job: &Job) -> Result<JobPlan> {
    build_plan_tracking(path, job, None)
}

fn build_plan_tracking(
    path: &Path,
    job: &Job,
    dependencies: Option<&mut HashMap<PathBuf, String>>,
) -> Result<JobPlan> {
    let legacy_array = job
        .legacy_panels
        .first()
        .cloned()
        .map(LegacyArray::from_panel)
        .transpose()?;
    let bottom = job
        .legacy_board_locations
        .first()
        .is_some_and(|location| location.side == Side::Bottom);
    let mut placed = job.placed_status_map.clone();
    let mut children = Vec::new();
    if let Some(panel) = &job.root_panel {
        children = panel
            .children
            .iter()
            .map(Instance::from_holder)
            .collect::<Result<Vec<_>>>()?;
    } else {
        for (index, location) in job.legacy_board_locations.iter().enumerate() {
            let id = match &legacy_array {
                Some(array) => array.board_id(index, bottom),
                None => format!("Brd{}", index + 1),
            };
            let status_holder = if legacy_array.is_some() {
                format!("Pnl1{ID_SEPARATOR}{id}")
            } else {
                id.clone()
            };
            for (placement_id, value) in &location.placed {
                placed.insert(
                    format!("{status_holder}{ID_SEPARATOR}{placement_id}"),
                    *value,
                );
            }
            children.push(Instance::from_legacy(location, id)?);
        }
    }
    let mut builder = PlanBuilder {
        job_directory: directory(path),
        dependencies,
        boards: HashMap::new(),
        panels_in_progress: HashSet::new(),
        targets: Targets {
            enabled: job.enabled_state_map.clone(),
            placed,
            ..Targets::default()
        },
    };
    builder.targets.plan.error_handling = job.error_handling;

    if let Some(array) = legacy_array {
        builder.walk_legacy_array(array, &children, path)?;
    } else {
        builder.walk(&children, &Scope::ROOT, path)?;
        if let Some(panel) = &job.root_panel {
            builder
                .targets
                .add(&Scope::ROOT, &panel.placements, HolderKind::Panel)?;
            builder
                .targets
                .add_pseudo(&Scope::ROOT, &panel.pseudo_placement_ids);
        }
    }
    Ok(builder.targets.plan)
}

/// Effective job IDs of legacy board locations, keyed by their XML index.
pub(crate) fn legacy_board_location_keys(job: &Job) -> Result<Vec<(usize, String)>> {
    if job.root_panel.is_some() {
        return Ok(Vec::new());
    }
    let array = job
        .legacy_panels
        .first()
        .cloned()
        .map(LegacyArray::from_panel)
        .transpose()?;
    let bottom = job
        .legacy_board_locations
        .first()
        .is_some_and(|location| location.side == Side::Bottom);
    let mut keys = Vec::new();
    for (index, location) in job.legacy_board_locations.iter().enumerate() {
        if !matches!(location.kind, ModelHolderKind::Board) {
            continue;
        }
        let id = match &array {
            Some(array) => array.board_id(index, bottom),
            None => format!("Brd{}", index + 1),
        };
        let key = if array.is_some() {
            format!("Pnl1{ID_SEPARATOR}{id}")
        } else {
            id
        };
        keys.push((index, key));
    }
    Ok(keys)
}

fn parse_board_model(root: Element<'_, '_>) -> Result<Board> {
    let board = Board::parse_root(root)?;
    validate_placement_ids(&board.placements)?;
    Ok(board)
}

fn parse_panel_model(root: Element<'_, '_>) -> Result<Panel> {
    let panel = Panel::parse_root(root)?;
    validate_placement_ids(&panel.placements)?;
    for id in &panel.pseudo_placement_ids {
        ensure!(
            id.contains(ID_SEPARATOR),
            "invalid or duplicate pseudo-placement ID {id:?}"
        );
    }
    Ok(panel)
}

fn validate_placement_ids(placements: &[Placement]) -> Result<()> {
    for placement in placements {
        ensure!(
            !placement.id.contains(ID_SEPARATOR),
            "ambiguous placement ID {:?} on {:?}",
            placement.id,
            placement.side
        );
    }
    Ok(())
}

fn dimensions_mm(dimensions: Location, kind: &str) -> Result<(f64, f64)> {
    let pose = dimensions
        .to_pose()
        .with_context(|| format!("converting {kind} dimensions to millimeters"))?;
    ensure!(
        pose.x_mm.is_finite() && pose.y_mm.is_finite(),
        "non-finite {kind} dimensions"
    );
    Ok((pose.x_mm, pose.y_mm))
}

fn length_mm(length: Option<crate::model::Length>, kind: &str) -> Result<f64> {
    let Some(length) = length else {
        return Ok(0.0);
    };
    let value = length
        .convert_to_units(LengthUnit::Millimeters)
        .with_context(|| format!("converting legacy panel {kind} to millimeters"))?
        .value();
    ensure!(value.is_finite(), "non-finite legacy panel {kind}");
    Ok(value)
}

struct LegacyArray {
    rows: usize,
    columns: usize,
    x_gap_mm: f64,
    y_gap_mm: f64,
    panel: Panel,
}

impl LegacyArray {
    fn from_panel(panel: Panel) -> Result<Self> {
        let dimension = |value: Option<u32>, name: &str| -> Result<usize> {
            let count = value.unwrap_or(1);
            ensure!(count > 0, "legacy panel {name} must be positive");
            Ok(count as usize)
        };
        Ok(Self {
            rows: dimension(panel.legacy_rows, "rows")?,
            columns: dimension(panel.legacy_columns, "columns")?,
            x_gap_mm: length_mm(panel.x_gap, "x-gap")?,
            y_gap_mm: length_mm(panel.y_gap, "y-gap")?,
            panel,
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
    fn from_holder(child: &HolderLocation) -> Result<Self> {
        Ok(Self {
            kind: match child.kind {
                ModelHolderKind::Board => HolderKind::Board,
                ModelHolderKind::Panel => HolderKind::Panel,
            },
            id: child.id.clone(),
            file: child.file_name.clone().into(),
            pose: child
                .location
                .to_pose()
                .with_context(|| format!("invalid location for panel child {:?}", child.id))?,
            side: child.side,
            enabled: child.locally_enabled,
        })
    }

    fn from_legacy(location: &LegacyJobLocation, id: String) -> Result<Self> {
        Ok(Self {
            kind: match location.kind {
                ModelHolderKind::Board => HolderKind::Board,
                ModelHolderKind::Panel => HolderKind::Panel,
            },
            id,
            file: location.file_name.clone().into(),
            pose: location.location.to_pose().with_context(|| {
                format!(
                    "invalid location for legacy job location {:?}",
                    location.file_name
                )
            })?,
            side: location.side,
            enabled: location.locally_enabled,
        })
    }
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
    boards: HashMap<PathBuf, Board>,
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
                    let board = match self.boards.entry(path) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let board = Self::read_dependency(
                                self.dependencies.as_deref_mut(),
                                entry.key(),
                                "openpnp-board",
                                parse_board_model,
                            )?;
                            entry.insert(board)
                        }
                    };
                    let (width, height) = dimensions_mm(board.dimensions, "board")?;
                    let scope = parent.child(instance, id, width, enabled);
                    self.targets.plan.board_count += 1;
                    self.targets.plan.boards.push(BoardInstance {
                        id: scope.id.clone(),
                        side: scope.frame.side,
                        enabled: scope.enabled,
                        corners_mm: [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]]
                            .map(|[x, y]| scope.frame.point(x, y)),
                    });
                    self.targets
                        .add(&scope, &board.placements, HolderKind::Board)?;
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
                    let panel = Self::read_dependency(
                        self.dependencies.as_deref_mut(),
                        &path,
                        "openpnp-panel",
                        parse_panel_model,
                    )?;
                    let (width, _height) = dimensions_mm(panel.dimensions, "panel")?;
                    let scope = parent.child(instance, id, width, enabled);
                    self.targets.plan.panel_count += 1;
                    self.targets
                        .add(&scope, &panel.placements, HolderKind::Panel)?;
                    let children = panel
                        .children
                        .iter()
                        .map(Instance::from_holder)
                        .collect::<Result<Vec<_>>>()?;
                    self.walk(&children, &scope, &path)?;
                    self.targets.add_pseudo(&scope, &panel.pseudo_placement_ids);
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
            parse_board_model,
        )?;
        let (board_width, board_height) = dimensions_mm(definition.dimensions, "board")?;
        let step_x = board_width + array.x_gap_mm;
        let step_y = board_height + array.y_gap_mm;
        let panel_width = step_x * array.columns as f64 - array.x_gap_mm;
        ensure!(
            [step_x, step_y, panel_width].iter().all(|n| n.is_finite()),
            "legacy panel dimensions overflow"
        );

        self.boards.insert(path, definition);
        if root.side == Side::Bottom {
            for mark in &mut array.panel.placements {
                let pose = mark.location.to_pose().with_context(|| {
                    format!("invalid location for legacy panel placement {:?}", mark.id)
                })?;
                mark.location = Pose {
                    x_mm: panel_width - pose.x_mm,
                    ..pose
                }
                .into();
                mark.side = Side::Bottom;
            }
        }
        let id = String::from("Pnl1");
        let enabled = self.targets.enabled(&id, true);
        let scope = Scope::ROOT.child(root, id, panel_width, enabled);
        self.targets.plan.panel_count += 1;
        self.targets
            .add(&scope, &array.panel.placements, HolderKind::Panel)?;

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

    fn add(&mut self, scope: &Scope, placements: &[Placement], kind: HolderKind) -> Result<()> {
        for entry in placements {
            if entry.side != scope.frame.side {
                continue;
            }
            let id = scope.id_for(&entry.id);
            let enabled = scope.enabled && self.enabled(&id, entry.enabled);
            let local = entry
                .location
                .to_pose()
                .with_context(|| format!("invalid location for placement {:?}", entry.id))?;
            let pose = scope.frame.placement(local);
            ensure!(
                [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
                    .iter()
                    .all(|value| value.is_finite()),
                "non-finite machine coordinates for {id}"
            );
            if entry.is_fiducial() {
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
                self.plan
                    .placement_error_handling
                    .insert(id.clone(), entry.error_handling);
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
