use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write,
    fs,
    io::Write as _,
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use roxmltree::Document;

use super::{HolderKind, ID_SEPARATOR, JobDefinition, build_plan};
use crate::{
    geometry::{Pose, Side},
    xml::{self, Element},
};

#[derive(Clone, Debug)]
pub struct JobMount {
    pub id: String,
    pub source: PathBuf,
    pub kind: MountKind,
    pub side: Side,
    pub nominal_pose: Pose,
    pub enabled: bool,
    pub check_fiducials: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum MountKind {
    Board,
    Panel,
}

/// Create a modern OpenPnP job and install it atomically at a new path.
pub fn create_job(path: impl AsRef<Path>, mounts: &[JobMount]) -> Result<()> {
    let path = path.as_ref();
    ensure!(
        !mounts.is_empty(),
        "a job requires at least one board or panel"
    );
    let directory = canonical_directory(path)?;

    let mut ids = std::collections::HashSet::new();
    let mut output = String::new();
    writeln!(output, "<openpnp-job version=\"2.0\">")?;
    writeln!(output, "   <root-panel version=\"2.0\">")?;
    writeln!(
        output,
        "      <dimensions units=\"Millimeters\" x=\"0.0\" y=\"0.0\" z=\"0.0\" rotation=\"0.0\"/>"
    )?;
    writeln!(output, "      <children>")?;
    for mount in mounts {
        ensure!(
            !mount.id.trim().is_empty()
                && !mount.id.contains(ID_SEPARATOR)
                && ids.insert(&mount.id),
            "missing or ambiguous mount ID {:?}",
            mount.id
        );
        let absolute = mount
            .source
            .canonicalize()
            .with_context(|| format!("resolving {}", mount.source.display()))?;
        let class = match mount.kind {
            MountKind::Board => "BoardLocation",
            MountKind::Panel => "PanelLocation",
        };
        let reference = absolute.strip_prefix(&directory).unwrap_or(&absolute);
        let reference = reference
            .to_str()
            .context("OpenPnP XML requires a Unicode file path")?;
        let file_name = xml::attribute_value(reference)?;
        let id = xml::attribute_value(&mount.id)?;
        let side = match mount.side {
            Side::Top => "Top",
            Side::Bottom => "Bottom",
        };
        let enabled = mount.enabled;
        let check_fiducials = mount.check_fiducials;
        let Pose {
            x_mm,
            y_mm,
            z_mm,
            rotation_deg,
        } = mount.nominal_pose;
        ensure!(
            [x_mm, y_mm, z_mm, rotation_deg]
                .iter()
                .all(|coordinate| coordinate.is_finite()),
            "non-finite coordinates for {id}"
        );
        writeln!(
            output,
            "         <object class=\"org.openpnp.model.{class}\" id=\"{id}\" side=\"{side}\" file-name=\"{file_name}\" locally-enabled=\"{enabled}\" check-fiducials=\"{check_fiducials}\">",
        )?;
        writeln!(
            output,
            "            <location units=\"Millimeters\" x=\"{x_mm}\" y=\"{y_mm}\" z=\"{z_mm}\" rotation=\"{rotation_deg}\"/>"
        )?;
        writeln!(output, "         </object>")?;
    }
    writeln!(
        output,
        "      </children>\n   </root-panel>\n</openpnp-job>"
    )?;
    let doc = Document::parse(&output).context("validating job XML")?;
    build_plan(path, JobDefinition::parse(doc.root_element())?)?;
    write_new_job(path, output.as_bytes())
}

#[derive(Clone, Debug, Default)]
pub struct PlacementStateChange {
    pub board_id: String,
    pub placement_id: String,
    pub enabled: Option<bool>,
    pub placed: Option<bool>,
}

/// Update job-local state while preserving all unrelated XML. The source job
/// is left on disk as read, and the edited document can be saved beside it.
pub fn update_placement_xml(
    source: impl AsRef<Path>,
    changes: &[PlacementStateChange],
) -> Result<String> {
    let source = source.as_ref();
    let text =
        fs::read_to_string(source).with_context(|| format!("reading {}", source.display()))?;
    update_placement_snapshot(source, text, changes)
}

pub(crate) fn update_placement_snapshot(
    source: &Path,
    mut text: String,
    changes: &[PlacementStateChange],
) -> Result<String> {
    ensure!(
        !changes.is_empty(),
        "specify at least one placement state change"
    );
    let doc = Document::parse(&text).with_context(|| format!("parsing {}", source.display()))?;
    let root = doc.root_element();
    ensure!(root.has_tag_name("openpnp-job"), "expected <openpnp-job>");
    let job = JobDefinition::parse(root)?;
    let legacy_ids: HashMap<_, _> = if xml::child(root, "root-panel").is_none() {
        job.children
            .iter()
            .enumerate()
            .filter(|(_, instance)| matches!(instance.kind, HolderKind::Board))
            .map(|(index, instance)| {
                let key = if job.legacy_array.is_some() {
                    format!("Pnl1{ID_SEPARATOR}{}", instance.id)
                } else {
                    instance.id.clone()
                };
                (key, index)
            })
            .collect()
    } else {
        HashMap::new()
    };

    let plan = build_plan(source, job)?;
    let available: HashSet<_> = plan
        .placements
        .iter()
        .map(|target| (target.board_id.as_str(), target.placement_id.as_str()))
        .collect();
    let mut enabled = BTreeMap::new();
    let mut placed = BTreeMap::new();
    let mut legacy_placed = BTreeMap::<_, BTreeMap<_, _>>::new();
    for change in changes {
        ensure!(
            change.enabled.is_some() || change.placed.is_some(),
            "specify an enabled or placed state"
        );
        ensure!(
            available.contains(&(change.board_id.as_str(), change.placement_id.as_str())),
            "unknown placement {} on {}",
            change.placement_id,
            change.board_id
        );
        let key = format!("{}{ID_SEPARATOR}{}", change.board_id, change.placement_id);
        if let Some(value) = change.enabled {
            enabled.insert(key.clone(), value);
        }
        if let Some(value) = change.placed {
            placed.insert(key, value);
            if let Some(index) = legacy_ids.get(&change.board_id) {
                legacy_placed
                    .entry(*index)
                    .or_default()
                    .insert(change.placement_id.clone(), value);
            }
        }
    }

    let mut edits = Vec::new();
    map_edits(&text, root, "enabled-state-map", enabled, &mut edits)?;
    map_edits(&text, root, "placed-status-map", placed, &mut edits)?;
    for (index, board) in xml::elements(root, "board-locations").enumerate() {
        if let Some(changes) = legacy_placed.remove(&index) {
            if xml::child(board, "placed").is_some() {
                map_edits(&text, board, "placed", changes, &mut edits)?;
            }
        }
    }
    edits.sort_by_key(|edit| Reverse(edit.range.start));
    for edit in edits {
        text.replace_range(edit.range, &edit.replacement);
    }
    Ok(text)
}

pub fn write_edited_job(
    source: impl AsRef<Path>,
    output: impl AsRef<Path>,
    changes: &[PlacementStateChange],
) -> Result<()> {
    write_job_copy(source.as_ref(), output.as_ref(), changes, false)
}

const SIMULATION_MARKER: &str = "OpenPnP offline simulation. Placed entries include simulated placements. Do not use for production.";

pub(super) fn is_simulated(doc: &Document<'_>) -> bool {
    doc.root()
        .children()
        .any(|node| node.is_comment() && node.text() == Some(SIMULATION_MARKER))
}

/// Save a new job containing offline placement results alongside the original.
/// Only placement state is persisted. Feeders and nozzle state are not restored.
pub fn write_simulated_job(
    source: impl AsRef<Path>,
    output: impl AsRef<Path>,
    changes: &[PlacementStateChange],
) -> Result<()> {
    write_job_copy(source.as_ref(), output.as_ref(), changes, true)
}

fn write_job_copy(
    source: &Path,
    output: &Path,
    changes: &[PlacementStateChange],
    simulated: bool,
) -> Result<()> {
    ensure!(
        canonical_directory(source)? == canonical_directory(output)?,
        "save the edited job beside its source so relative board and panel references stay valid"
    );
    let mut xml = update_placement_xml(source, changes)?;
    if simulated {
        let doc = Document::parse(&xml).context("validating simulated job XML")?;
        if !is_simulated(&doc) {
            let start = doc.root_element().range().start;
            xml.insert_str(start, &format!("<!--{SIMULATION_MARKER}-->\n"));
        }
    }
    write_new_job(output, xml.as_bytes())
}

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    let directory = super::directory(path);
    let directory = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    directory
        .canonicalize()
        .with_context(|| format!("resolving {}", directory.display()))
}

pub(crate) fn write_new_job(path: &Path, content: &[u8]) -> Result<()> {
    let directory = canonical_directory(path)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".openpnp-job-")
        .tempfile_in(directory)?;
    temp.write_all(content).context("writing job XML")?;
    temp.as_file().sync_all().context("syncing job XML")?;
    temp.persist_noclobber(path)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(())
}

struct Edit {
    range: Range<usize>,
    replacement: String,
}

fn map_edits(
    text: &str,
    parent: Element<'_, '_>,
    name: &str,
    mut changes: BTreeMap<String, bool>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    let element = xml::child(parent, name);
    if let Some(map) = element {
        for entry in map.children().filter(|node| node.has_tag_name("entry")) {
            let Some(key) = xml::child(entry, "string").and_then(|node| node.text()) else {
                continue;
            };
            if let Some(value) = changes.remove(key) {
                let boolean = xml::child(entry, "boolean")
                    .with_context(|| format!("missing boolean value for {key}"))?;
                edits.push(Edit {
                    range: boolean.range(),
                    replacement: format!("<boolean>{value}</boolean>"),
                });
            }
        }
    }
    if changes.is_empty() {
        return Ok(());
    }

    let mut entries = String::new();
    for (key, value) in changes {
        let key = xml::attribute_value(&key)?;
        write!(
            entries,
            "<entry><string>{key}</string><boolean>{value}</boolean></entry>"
        )?;
    }
    let edit = if let Some(map) = element {
        let range = map.range();
        let markup = &text[range.clone()];
        if let Some(start) = markup.strip_suffix("/>") {
            Edit {
                range,
                replacement: format!("{start}>{entries}</{name}>"),
            }
        } else {
            let offset = range.start + markup.rfind("</").context("missing map closing tag")?;
            Edit {
                range: offset..offset,
                replacement: entries,
            }
        }
    } else {
        let range = parent.range();
        let offset = range.start + text[range].rfind("</").context("missing job closing tag")?;
        Edit {
            range: offset..offset,
            replacement: format!("   <{name}>{entries}</{name}>\n"),
        }
    };
    edits.push(edit);
    Ok(())
}
