use std::{
    cmp::Reverse,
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
    change: &PlacementStateChange,
) -> Result<String> {
    let source = source.as_ref();
    ensure!(
        change.enabled.is_some() || change.placed.is_some(),
        "specify an enabled or placed state"
    );
    let mut text =
        fs::read_to_string(source).with_context(|| format!("reading {}", source.display()))?;
    let doc = Document::parse(&text).with_context(|| format!("parsing {}", source.display()))?;
    let root = doc.root_element();
    ensure!(root.has_tag_name("openpnp-job"), "expected <openpnp-job>");
    let job = JobDefinition::parse(root)?;
    let legacy_index = if change.placed.is_some() && xml::child(root, "root-panel").is_none() {
        let id = if job.legacy_array.is_some() {
            change
                .board_id
                .strip_prefix(&format!("Pnl1{ID_SEPARATOR}"))
                .context("legacy array placement has no panel ID")?
        } else {
            &change.board_id
        };
        Some(
            job.children
                .iter()
                .position(|instance| {
                    instance.id == id && matches!(instance.kind, HolderKind::Board)
                })
                .context("legacy board location could not be resolved")?,
        )
    } else {
        None
    };
    let plan = build_plan(source, job)?;
    ensure!(
        plan.placements
            .iter()
            .any(|target| target.board_id == change.board_id
                && target.placement_id == change.placement_id),
        "unknown placement {} on {}",
        change.placement_id,
        change.board_id
    );

    let key = format!("{}{ID_SEPARATOR}{}", change.board_id, change.placement_id);
    let mut edits = Vec::new();
    if let Some(value) = change.enabled {
        edits.push(map_edit(&text, root, "enabled-state-map", &key, value)?);
    }
    if let Some(value) = change.placed {
        edits.push(map_edit(&text, root, "placed-status-map", &key, value)?);
        if let Some(index) = legacy_index {
            let old_board = xml::elements(root, "board-locations")
                .nth(index)
                .context("legacy board location is missing")?;
            if xml::child(old_board, "placed").is_some() {
                edits.push(map_edit(
                    &text,
                    old_board,
                    "placed",
                    &change.placement_id,
                    value,
                )?);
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
    change: &PlacementStateChange,
) -> Result<()> {
    let source = source.as_ref();
    let output = output.as_ref();
    ensure!(
        canonical_directory(source)? == canonical_directory(output)?,
        "save the edited job beside its source so relative board and panel references stay valid"
    );
    let xml = update_placement_xml(source, change)?;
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

fn write_new_job(path: &Path, content: &[u8]) -> Result<()> {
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

fn map_edit(
    text: &str,
    parent: Element<'_, '_>,
    name: &str,
    key: &str,
    value: bool,
) -> Result<Edit> {
    let element = xml::child(parent, name);
    if let Some(map) = element {
        let existing = map
            .children()
            .filter(|node| node.has_tag_name("entry"))
            .find(|entry| xml::child(*entry, "string").and_then(|node| node.text()) == Some(key));
        if let Some(existing) = existing {
            let boolean = xml::child(existing, "boolean")
                .with_context(|| format!("missing boolean value for {key}"))?;
            return Ok(Edit {
                range: boolean.range(),
                replacement: format!("<boolean>{value}</boolean>"),
            });
        }
    }

    let key = xml::attribute_value(key)?;
    let entry = format!("<entry><string>{key}</string><boolean>{value}</boolean></entry>");
    if let Some(map) = element {
        let range = map.range();
        let markup = &text[range.clone()];
        if let Some(start) = markup.strip_suffix("/>") {
            return Ok(Edit {
                range,
                replacement: format!("{start}>{entry}</{name}>"),
            });
        }
        let offset = range.start + markup.rfind("</").context("missing map closing tag")?;
        Ok(Edit {
            range: offset..offset,
            replacement: entry,
        })
    } else {
        let range = parent.range();
        let offset = range.start + text[range].rfind("</").context("missing job closing tag")?;
        Ok(Edit {
            range: offset..offset,
            replacement: format!("   <{name}>{entry}</{name}>\n"),
        })
    }
}
